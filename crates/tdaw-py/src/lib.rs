use std::collections::BTreeMap;
use std::time::Instant;

use numpy::{IntoPyArray, PyArray1, PyReadonlyArray1, PyReadonlyArray2};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use serde::Serialize;
use tdaw_core::{
    AggregationResult, ClientEvidence, ClientHistory, ClientUpdate, Fingerprint, TdawConfig,
    aggregate_weighted, compute_fingerprint, coordinate_median as core_coordinate_median,
    score_round, trimmed_mean as core_trimmed_mean,
};

#[derive(Serialize)]
struct BridgeTimings {
    input_copy_us: u128,
    input_json_deserialization_us: u128,
    fingerprint_us: u128,
    scoring_us: u128,
    aggregation_us: u128,
    output_array_conversion_us: u128,
}

#[derive(Serialize)]
struct AggregationDiagnostics {
    clipping_radius: f64,
    clipped_client_ids: Vec<String>,
    accepted_client_count: usize,
    aggregate_l2_norm: f64,
}

#[derive(Serialize)]
struct BridgePayload {
    fingerprints: BTreeMap<String, Fingerprint>,
    outcome: tdaw_core::RoundOutcome,
    aggregation: AggregationDiagnostics,
    timings: BridgeTimings,
}

/// Return the package version for doctor checks.
#[pyfunction]
fn core_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Resolve a partial TDAW JSON configuration through the authoritative Rust defaults.
#[pyfunction]
#[pyo3(signature = (config_json=None))]
fn resolve_tdaw_config(config_json: Option<String>) -> PyResult<String> {
    let config: TdawConfig = parse_json_or_default(config_json.as_deref(), "config_json")?;
    serde_json::to_string(&config).map_err(|error| {
        PyValueError::new_err(format!("failed to serialize resolved TDAW config: {error}"))
    })
}

/// Compute fingerprints, temporal decisions, clipping, and a weighted aggregate.
#[pyfunction]
#[pyo3(signature = (
    client_ids,
    updates,
    sample_counts,
    reference=None,
    previous_fingerprints_json=None,
    histories_json=None,
    validation_loss_deltas=None,
    config_json=None
))]
#[allow(clippy::too_many_arguments)]
fn decide_and_aggregate<'py>(
    py: Python<'py>,
    client_ids: Vec<String>,
    updates: PyReadonlyArray2<'py, f64>,
    sample_counts: Vec<u64>,
    reference: Option<PyReadonlyArray1<'py, f64>>,
    previous_fingerprints_json: Option<String>,
    histories_json: Option<String>,
    validation_loss_deltas: Option<Vec<Option<f64>>>,
    config_json: Option<String>,
) -> PyResult<(String, Bound<'py, PyArray1<f64>>, u128)> {
    let copy_started = Instant::now();
    let update_view = updates.as_array();
    let client_count = update_view.nrows();
    let parameter_count = update_view.ncols();
    validate_parallel_lengths(
        client_count,
        &client_ids,
        &sample_counts,
        validation_loss_deltas.as_deref(),
    )?;
    if client_count == 0 || parameter_count == 0 {
        return Err(PyValueError::new_err(
            "updates must have non-zero client and parameter dimensions",
        ));
    }

    let update_vectors: Vec<Vec<f64>> = update_view
        .outer_iter()
        .map(|row| row.iter().copied().collect())
        .collect();
    let reference_vector =
        reference.map(|array| array.as_array().iter().copied().collect::<Vec<_>>());
    if let Some(reference_vector) = &reference_vector
        && reference_vector.len() != parameter_count
    {
        return Err(PyValueError::new_err(format!(
            "reference dimension mismatch: expected {parameter_count}, got {}",
            reference_vector.len()
        )));
    }
    let input_copy_us = copy_started.elapsed().as_micros();

    let input_json_started = Instant::now();
    let previous_fingerprints: BTreeMap<String, Fingerprint> = parse_json_or_default(
        previous_fingerprints_json.as_deref(),
        "previous_fingerprints_json",
    )?;
    let histories: BTreeMap<String, ClientHistory> =
        parse_json_or_default(histories_json.as_deref(), "histories_json")?;
    let config: TdawConfig = parse_json_or_default(config_json.as_deref(), "config_json")?;
    let input_json_deserialization_us = input_json_started.elapsed().as_micros();

    let fingerprint_started = Instant::now();
    let mut fingerprints = BTreeMap::new();
    let mut evidence = Vec::with_capacity(client_count);
    let mut core_updates = Vec::with_capacity(client_count);
    for index in 0..client_count {
        let client_id = client_ids[index].clone();
        let validation_delta = validation_loss_deltas
            .as_ref()
            .and_then(|values| values[index]);
        let fingerprint = compute_fingerprint(
            &update_vectors[index],
            reference_vector.as_deref(),
            previous_fingerprints.get(&client_id),
            validation_delta,
            config.scoring.epsilon,
        )
        .map_err(to_py_value_error)?;
        fingerprints.insert(client_id.clone(), fingerprint.clone());
        evidence.push(ClientEvidence {
            client_id: client_id.clone(),
            sample_count: sample_counts[index],
            fingerprint,
        });
        core_updates.push(ClientUpdate {
            client_id,
            values: update_vectors[index].clone(),
        });
    }
    let fingerprint_us = fingerprint_started.elapsed().as_micros();

    let scoring_started = Instant::now();
    let outcome = score_round(&evidence, &histories, &config).map_err(to_py_value_error)?;
    let scoring_us = scoring_started.elapsed().as_micros();

    let aggregation_started = Instant::now();
    let aggregation = aggregate_weighted(&core_updates, &outcome.decisions, &config.aggregate)
        .map_err(to_py_value_error)?;
    let aggregation_us = aggregation_started.elapsed().as_micros();

    let aggregate_l2_norm = l2_norm(&aggregation.aggregate);
    let output_array_started = Instant::now();
    let aggregate_array = aggregation.aggregate.clone().into_pyarray(py);
    let output_array_conversion_us = output_array_started.elapsed().as_micros();
    let payload = BridgePayload {
        fingerprints,
        outcome,
        aggregation: aggregation_diagnostics(aggregation, aggregate_l2_norm),
        timings: BridgeTimings {
            input_copy_us,
            input_json_deserialization_us,
            fingerprint_us,
            scoring_us,
            aggregation_us,
            output_array_conversion_us,
        },
    };
    let output_json_started = Instant::now();
    let payload_json = serde_json::to_string(&payload).map_err(|error| {
        PyValueError::new_err(format!("failed to serialize bridge payload: {error}"))
    })?;
    let output_json_serialization_us = output_json_started.elapsed().as_micros();
    Ok((payload_json, aggregate_array, output_json_serialization_us))
}

/// Coordinate-wise median baseline.
#[pyfunction]
fn coordinate_median<'py>(
    py: Python<'py>,
    updates: PyReadonlyArray2<'py, f64>,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    let core_updates = array_to_updates(updates)?;
    let result = core_coordinate_median(&core_updates).map_err(to_py_value_error)?;
    Ok(result.into_pyarray(py))
}

/// Coordinate-wise trimmed mean baseline.
#[pyfunction]
#[pyo3(signature = (updates, trim_fraction=0.2))]
fn trimmed_mean<'py>(
    py: Python<'py>,
    updates: PyReadonlyArray2<'py, f64>,
    trim_fraction: f64,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    let core_updates = array_to_updates(updates)?;
    let result = core_trimmed_mean(&core_updates, trim_fraction).map_err(to_py_value_error)?;
    Ok(result.into_pyarray(py))
}

#[pymodule]
fn tdaw_py(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(core_version, module)?)?;
    module.add_function(wrap_pyfunction!(resolve_tdaw_config, module)?)?;
    module.add_function(wrap_pyfunction!(decide_and_aggregate, module)?)?;
    module.add_function(wrap_pyfunction!(coordinate_median, module)?)?;
    module.add_function(wrap_pyfunction!(trimmed_mean, module)?)?;
    Ok(())
}

fn validate_parallel_lengths(
    client_count: usize,
    client_ids: &[String],
    sample_counts: &[u64],
    validation_loss_deltas: Option<&[Option<f64>]>,
) -> PyResult<()> {
    if client_ids.len() != client_count {
        return Err(PyValueError::new_err(format!(
            "client_ids length mismatch: expected {client_count}, got {}",
            client_ids.len()
        )));
    }
    if sample_counts.len() != client_count {
        return Err(PyValueError::new_err(format!(
            "sample_counts length mismatch: expected {client_count}, got {}",
            sample_counts.len()
        )));
    }
    if let Some(values) = validation_loss_deltas
        && values.len() != client_count
    {
        return Err(PyValueError::new_err(format!(
            "validation_loss_deltas length mismatch: expected {client_count}, got {}",
            values.len()
        )));
    }
    Ok(())
}

fn parse_json_or_default<T>(value: Option<&str>, field_name: &str) -> PyResult<T>
where
    T: serde::de::DeserializeOwned + Default,
{
    match value {
        None | Some("") => Ok(T::default()),
        Some(value) => serde_json::from_str(value)
            .map_err(|error| PyValueError::new_err(format!("invalid {field_name}: {error}"))),
    }
}

fn array_to_updates(updates: PyReadonlyArray2<'_, f64>) -> PyResult<Vec<ClientUpdate>> {
    let view = updates.as_array();
    if view.nrows() == 0 || view.ncols() == 0 {
        return Err(PyValueError::new_err(
            "updates must have non-zero client and parameter dimensions",
        ));
    }
    Ok(view
        .outer_iter()
        .enumerate()
        .map(|(index, row)| ClientUpdate {
            client_id: format!("client-{index}"),
            values: row.iter().copied().collect(),
        })
        .collect())
}

fn aggregation_diagnostics(
    aggregation: AggregationResult,
    aggregate_l2_norm: f64,
) -> AggregationDiagnostics {
    AggregationDiagnostics {
        clipping_radius: aggregation.clipping_radius,
        clipped_client_ids: aggregation.clipped_client_ids,
        accepted_client_count: aggregation.accepted_client_count,
        aggregate_l2_norm,
    }
}

fn l2_norm(values: &[f64]) -> f64 {
    values.iter().map(|value| value * value).sum::<f64>().sqrt()
}

fn to_py_value_error(error: tdaw_core::TdawError) -> PyErr {
    PyValueError::new_err(error.to_string())
}
