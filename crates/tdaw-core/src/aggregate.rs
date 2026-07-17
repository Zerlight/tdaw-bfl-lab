use std::collections::BTreeMap;

use crate::statistics::median;
use crate::{
    AggregateConfig, AggregationResult, ClientUpdate, Result, TdawError, WeightDecision,
};

/// Clip accepted client updates by a multiple of their median norm and return
/// their normalized weighted mean.
pub fn aggregate_weighted(
    updates: &[ClientUpdate],
    decisions: &[WeightDecision],
    config: &AggregateConfig,
) -> Result<AggregationResult> {
    if updates.is_empty() {
        return Err(TdawError::NoAcceptedUpdates);
    }
    if config.clip_factor <= 0.0 {
        return Err(TdawError::InvalidConfig(
            "aggregate.clip_factor must be positive".to_owned(),
        ));
    }

    let expected_dimension = updates[0].values.len();
    if expected_dimension == 0 {
        return Err(TdawError::EmptyUpdate);
    }
    for update in updates {
        if update.values.len() != expected_dimension {
            return Err(TdawError::DimensionMismatch {
                expected: expected_dimension,
                actual: update.values.len(),
            });
        }
    }

    let decision_map: BTreeMap<&str, &WeightDecision> = decisions
        .iter()
        .map(|decision| (decision.client_id.as_str(), decision))
        .collect();

    let mut selected: Vec<(&ClientUpdate, &WeightDecision, f64)> = Vec::new();
    for update in updates {
        let decision = decision_map
            .get(update.client_id.as_str())
            .copied()
            .ok_or_else(|| TdawError::MissingDecision(update.client_id.clone()))?;
        if !decision.accepted || decision.normalized_weight <= 0.0 {
            continue;
        }
        if update.values.iter().any(|value| !value.is_finite()) {
            return Err(TdawError::NonFiniteAcceptedUpdate);
        }
        let norm = l2_norm(&update.values);
        selected.push((update, decision, norm));
    }

    if selected.is_empty() {
        return Err(TdawError::NoAcceptedUpdates);
    }

    let norms: Vec<f64> = selected.iter().map(|(_, _, norm)| *norm).collect();
    let clipping_radius = config.clip_factor * median(&norms)?;
    let mut aggregate = vec![0.0; expected_dimension];
    let mut clipped_client_ids = Vec::new();

    for (update, decision, norm) in &selected {
        let scale = if *norm > clipping_radius && *norm > config.epsilon {
            clipped_client_ids.push(update.client_id.clone());
            clipping_radius / *norm
        } else {
            1.0
        };
        for (target, value) in aggregate.iter_mut().zip(&update.values) {
            *target += decision.normalized_weight * scale * value;
        }
    }

    Ok(AggregationResult {
        aggregate,
        clipping_radius,
        clipped_client_ids,
        accepted_client_count: selected.len(),
    })
}

/// Coordinate-wise median across all supplied update vectors.
pub fn coordinate_median(updates: &[ClientUpdate]) -> Result<Vec<f64>> {
    let dimension = validate_update_matrix(updates)?;
    let mut result = Vec::with_capacity(dimension);
    for coordinate in 0..dimension {
        let values: Vec<f64> = updates
            .iter()
            .map(|update| update.values[coordinate])
            .collect();
        if values.iter().any(|value| !value.is_finite()) {
            return Err(TdawError::NonFiniteAcceptedUpdate);
        }
        result.push(median(&values)?);
    }
    Ok(result)
}

/// Coordinate-wise trimmed mean across all supplied update vectors.
pub fn trimmed_mean(updates: &[ClientUpdate], trim_fraction: f64) -> Result<Vec<f64>> {
    if !(0.0..0.5).contains(&trim_fraction) {
        return Err(TdawError::InvalidTrimFraction(trim_fraction));
    }
    let dimension = validate_update_matrix(updates)?;
    let trim_count = ((updates.len() as f64) * trim_fraction).floor() as usize;
    if 2 * trim_count >= updates.len() {
        return Err(TdawError::InvalidTrimFraction(trim_fraction));
    }

    let mut result = Vec::with_capacity(dimension);
    for coordinate in 0..dimension {
        let mut values: Vec<f64> = updates
            .iter()
            .map(|update| update.values[coordinate])
            .collect();
        if values.iter().any(|value| !value.is_finite()) {
            return Err(TdawError::NonFiniteAcceptedUpdate);
        }
        values.sort_by(f64::total_cmp);
        let kept = &values[trim_count..values.len() - trim_count];
        result.push(kept.iter().sum::<f64>() / kept.len() as f64);
    }
    Ok(result)
}

fn validate_update_matrix(updates: &[ClientUpdate]) -> Result<usize> {
    if updates.is_empty() {
        return Err(TdawError::NoAcceptedUpdates);
    }
    let dimension = updates[0].values.len();
    if dimension == 0 {
        return Err(TdawError::EmptyUpdate);
    }
    for update in updates {
        if update.values.len() != dimension {
            return Err(TdawError::DimensionMismatch {
                expected: dimension,
                actual: update.values.len(),
            });
        }
    }
    Ok(dimension)
}

fn l2_norm(values: &[f64]) -> f64 {
    values.iter().map(|value| value * value).sum::<f64>().sqrt()
}
