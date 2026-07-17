use crate::{Result, TdawError};

/// Return the median of finite values.
pub fn median(values: &[f64]) -> Result<f64> {
    let mut finite: Vec<f64> = values
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .collect();
    if finite.is_empty() {
        return Err(TdawError::NoFiniteValues);
    }
    finite.sort_by(f64::total_cmp);
    let middle = finite.len() / 2;
    if finite.len().is_multiple_of(2) {
        Ok((finite[middle - 1] + finite[middle]) / 2.0)
    } else {
        Ok(finite[middle])
    }
}

/// Return the normally scaled median absolute deviation (MAD).
pub fn median_absolute_deviation(values: &[f64], epsilon: f64) -> Result<(f64, f64)> {
    let center = median(values)?;
    let deviations: Vec<f64> = values
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .map(|value| (value - center).abs())
        .collect();
    let mad = 1.4826 * median(&deviations)? + epsilon.max(0.0);
    Ok((center, mad))
}

pub(crate) fn clamp01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

pub(crate) fn smooth_excess(value: f64, threshold: f64, scale: f64) -> f64 {
    if !value.is_finite() {
        return 1.0;
    }
    if value <= threshold {
        0.0
    } else {
        let safe_scale = scale.max(1.0e-12);
        clamp01(1.0 - (-(value - threshold) / safe_scale).exp())
    }
}

pub(crate) fn below_threshold(value: Option<f64>, threshold: f64, span: f64) -> f64 {
    match value {
        None => 0.0,
        Some(value) if !value.is_finite() => 1.0,
        Some(value) if value >= threshold => 0.0,
        Some(value) => clamp01((threshold - value) / span.max(1.0e-12)),
    }
}
