use crate::{Result, TdawError};

/// Returns the median of the finite values in `values`.
///
/// Non-finite entries are excluded from the statistic. For an even number of
/// finite entries, the result is the midpoint of the two central values.
///
/// # Errors
///
/// Returns [`TdawError::NoFiniteValues`] when `values` contains no finite
/// entries.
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
    let upper = finite
        .get(middle)
        .copied()
        .ok_or(TdawError::NoFiniteValues)?;
    if finite.len().is_multiple_of(2) {
        let lower_index = middle.checked_sub(1).ok_or(TdawError::NoFiniteValues)?;
        let lower = finite
            .get(lower_index)
            .copied()
            .ok_or(TdawError::NoFiniteValues)?;
        Ok(lower.midpoint(upper))
    } else {
        Ok(upper)
    }
}

/// Returns the median and normally scaled median absolute deviation (MAD).
///
/// The returned deviation is `1.4826 * median(|x - median(x)|) + epsilon`,
/// computed over finite entries only. Intermediate or final positive values
/// outside the finite `f64` range saturate at [`f64::MAX`].
///
/// # Errors
///
/// Returns [`TdawError::NoFiniteValues`] when `values` contains no finite
/// entries. Returns [`TdawError::InvalidConfig`] when `epsilon` is not finite
/// and positive.
pub fn median_absolute_deviation(values: &[f64], epsilon: f64) -> Result<(f64, f64)> {
    if !epsilon.is_finite() || epsilon <= 0.0 {
        return Err(TdawError::InvalidConfig(
            "MAD epsilon must be finite and positive".to_owned(),
        ));
    }

    let center = median(values)?;
    let deviations: Vec<f64> = values
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .map(|value| {
            let deviation = (value - center).abs();
            if deviation.is_finite() {
                deviation
            } else {
                f64::MAX
            }
        })
        .collect();
    let scaled = 1.4826 * median(&deviations)?;
    let scaled = if scaled.is_finite() { scaled } else { f64::MAX };
    let mad = if scaled > f64::MAX - epsilon {
        f64::MAX
    } else {
        scaled + epsilon
    };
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

#[cfg(test)]
mod tests {
    use super::{median, median_absolute_deviation};
    use crate::TdawError;

    #[test]
    fn even_median_stays_finite_at_numeric_limits() {
        assert_eq!(median(&[f64::MAX, f64::MAX]), Ok(f64::MAX));
        assert_eq!(median(&[f64::MIN, f64::MAX]), Ok(-0.0));
    }

    #[test]
    fn mad_rejects_invalid_epsilon() {
        for epsilon in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                median_absolute_deviation(&[1.0, 2.0], epsilon),
                Err(TdawError::InvalidConfig(
                    "MAD epsilon must be finite and positive".to_owned()
                ))
            );
        }
    }

    #[test]
    fn mad_uses_valid_epsilon_without_clamping() {
        let (_, mad) = median_absolute_deviation(&[1.0, 1.0], 1.0e-20)
            .expect("positive finite epsilon is valid");

        assert_eq!(mad, 1.0e-20);
    }

    #[test]
    fn mad_keeps_overflowing_deviations_in_the_order_statistic() {
        let values = [-f64::MAX, -f64::MAX, 1.0e308, 1.1e308, 1.2e308];
        let epsilon = 1.0;
        let (center, mad) =
            median_absolute_deviation(&values, epsilon).expect("finite values have a MAD");
        let expected = 1.4826 * (values[4] - values[2]) + epsilon;

        assert_eq!(center, values[2]);
        assert!((mad - expected).abs() / expected < 1.0e-15);
    }

    #[test]
    fn mad_saturates_when_the_scaled_result_exceeds_f64_range() {
        let (_, mad) = median_absolute_deviation(&[f64::MIN, f64::MAX], 1.0)
            .expect("finite values have a representable saturated MAD");

        assert_eq!(mad, f64::MAX);
    }
}
