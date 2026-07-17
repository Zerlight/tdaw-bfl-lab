use crate::{Fingerprint, Result, TdawError};

/// Computes a compact fingerprint for one client model update.
///
/// Non-finite update coordinates are excluded from numerical summaries and
/// represented through [`Fingerprint::finite_ratio`]; the scoring stage performs
/// the hard rejection. Optional temporal components are compared only when the
/// corresponding evidence is present in both `previous` and the new fingerprint.
/// A norm above the finite `f64` range saturates at [`f64::MAX`] so the scoring
/// stage can apply its configured absolute-norm hard gate.
///
/// # Errors
///
/// Returns [`TdawError::EmptyUpdate`] for an empty `update`,
/// [`TdawError::DimensionMismatch`] when `reference` has a different length, and
/// [`TdawError::InvalidConfig`] when `epsilon` is not finite and positive or
/// when provided reference or validation evidence is non-finite.
pub fn compute_fingerprint(
    update: &[f64],
    reference: Option<&[f64]>,
    previous: Option<&Fingerprint>,
    validation_loss_delta: Option<f64>,
    epsilon: f64,
) -> Result<Fingerprint> {
    if update.is_empty() {
        return Err(TdawError::EmptyUpdate);
    }
    if !epsilon.is_finite() || epsilon <= 0.0 {
        return Err(TdawError::InvalidConfig(
            "fingerprint epsilon must be finite and positive".to_owned(),
        ));
    }
    if let Some(reference) = reference
        && reference.len() != update.len()
    {
        return Err(TdawError::DimensionMismatch {
            expected: update.len(),
            actual: reference.len(),
        });
    }
    if reference.is_some_and(|values| values.iter().any(|value| !value.is_finite())) {
        return Err(TdawError::InvalidConfig(
            "fingerprint reference must contain only finite values".to_owned(),
        ));
    }
    if validation_loss_delta.is_some_and(|value| !value.is_finite()) {
        return Err(TdawError::InvalidConfig(
            "fingerprint validation_loss_delta must be finite when present".to_owned(),
        ));
    }

    let mut finite_count = 0usize;
    let mut l2_norm = 0.0_f64;
    let mut mean_abs = 0.0_f64;
    let mut max_abs: f64 = 0.0;
    for value in update.iter().copied().filter(|value| value.is_finite()) {
        finite_count += 1;
        l2_norm = saturating_hypot(l2_norm, value);

        let absolute = value.abs();
        mean_abs += (absolute - mean_abs) / finite_count as f64;
        max_abs = max_abs.max(absolute);
    }
    let finite_ratio = finite_count as f64 / update.len() as f64;

    let (cosine_to_reference, sign_agreement) = match reference {
        None => (None, None),
        Some(reference) => direction_features(update, reference, epsilon),
    };

    let mut fingerprint = Fingerprint {
        l2_norm,
        log_l2_norm: log_sum_positive(l2_norm, epsilon),
        mean_abs,
        max_abs,
        cosine_to_reference,
        sign_agreement,
        temporal_distance: None,
        validation_loss_delta,
        finite_ratio,
    };

    fingerprint.temporal_distance =
        previous.map(|previous| temporal_distance(&fingerprint, previous, epsilon));
    Ok(fingerprint)
}

fn log_sum_positive(left: f64, right: f64) -> f64 {
    let scale = left.max(right);
    scale.ln() + (left / scale + right / scale).ln()
}

fn saturating_hypot(left: f64, right: f64) -> f64 {
    let norm = left.hypot(right);
    if norm.is_finite() { norm } else { f64::MAX }
}

fn direction_features(
    update: &[f64],
    reference: &[f64],
    epsilon: f64,
) -> (Option<f64>, Option<f64>) {
    let mut max_update_abs = 0.0_f64;
    let mut max_reference_abs = 0.0_f64;
    let mut sign_matches = 0usize;
    let mut sign_compared = 0usize;

    for (update_value, reference_value) in update.iter().copied().zip(reference.iter().copied()) {
        if !update_value.is_finite() || !reference_value.is_finite() {
            continue;
        }
        max_update_abs = max_update_abs.max(update_value.abs());
        max_reference_abs = max_reference_abs.max(reference_value.abs());

        if update_value.abs() > epsilon && reference_value.abs() > epsilon {
            sign_compared += 1;
            if update_value.is_sign_positive() == reference_value.is_sign_positive() {
                sign_matches += 1;
            }
        }
    }

    let cosine = if max_update_abs > 0.0 && max_reference_abs > 0.0 {
        let (dot, update_squared, reference_squared) = update
            .iter()
            .copied()
            .zip(reference.iter().copied())
            .filter(|(update_value, reference_value)| {
                update_value.is_finite() && reference_value.is_finite()
            })
            .fold((0.0_f64, 0.0_f64, 0.0_f64), |accumulator, values| {
                let (update_value, reference_value) = values;
                let normalized_update = update_value / max_update_abs;
                let normalized_reference = reference_value / max_reference_abs;
                (
                    accumulator.0 + normalized_update * normalized_reference,
                    accumulator.1 + normalized_update * normalized_update,
                    accumulator.2 + normalized_reference * normalized_reference,
                )
            });
        let denominator = update_squared.sqrt() * reference_squared.sqrt();
        let log_denominator = max_update_abs.ln() + max_reference_abs.ln() + denominator.ln();
        (log_denominator > epsilon.ln()).then(|| (dot / denominator).clamp(-1.0, 1.0))
    } else {
        None
    };
    let sign_agreement = if sign_compared == 0 {
        None
    } else {
        Some(sign_matches as f64 / sign_compared as f64)
    };
    (cosine, sign_agreement)
}

fn temporal_distance(current: &Fingerprint, previous: &Fingerprint, epsilon: f64) -> f64 {
    let components = [
        Some(saturating_absolute_difference(
            current.log_l2_norm,
            previous.log_l2_norm,
        )),
        Some(relative_distance(
            current.mean_abs,
            previous.mean_abs,
            epsilon,
        )),
        Some(relative_distance(
            current.max_abs,
            previous.max_abs,
            epsilon,
        )),
        paired_absolute_difference(current.cosine_to_reference, previous.cosine_to_reference),
        paired_absolute_difference(current.sign_agreement, previous.sign_agreement),
        paired_absolute_difference(
            current.validation_loss_delta,
            previous.validation_loss_delta,
        ),
    ];

    root_mean_square(&components)
}

fn paired_absolute_difference(left: Option<f64>, right: Option<f64>) -> Option<f64> {
    match (left, right) {
        (Some(left), Some(right)) => Some(saturating_absolute_difference(left, right)),
        _ => None,
    }
}

fn saturating_absolute_difference(left: f64, right: f64) -> f64 {
    if !left.is_finite() || !right.is_finite() {
        return f64::NAN;
    }
    let difference = (left - right).abs();
    if difference.is_finite() {
        difference
    } else {
        f64::MAX
    }
}

fn relative_distance(now: f64, before: f64, epsilon: f64) -> f64 {
    let numerator = saturating_absolute_difference(now, before);
    let before = before.abs();
    let scale = before.max(epsilon);
    let distance = (numerator / scale) / (before / scale + epsilon / scale);
    if distance.is_finite() {
        distance
    } else if distance.is_infinite() {
        f64::MAX
    } else {
        f64::NAN
    }
}

fn root_mean_square(values: &[Option<f64>]) -> f64 {
    if values.iter().flatten().any(|value| !value.is_finite()) {
        return f64::NAN;
    }
    let scale = values.iter().flatten().copied().fold(0.0_f64, f64::max);
    if scale == 0.0 {
        return 0.0;
    }
    let normalized_mean_square = values
        .iter()
        .flatten()
        .map(|value| (value / scale).powi(2))
        .sum::<f64>()
        / values.iter().flatten().count() as f64;
    scale * normalized_mean_square.sqrt()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::compute_fingerprint;
    use crate::{ClientEvidence, TdawConfig, TdawError, score_round};

    #[test]
    fn norm_does_not_underflow_when_squares_would() {
        let fingerprint = compute_fingerprint(&[3.0e-200, 4.0e-200], None, None, None, 1.0e-300)
            .expect("finite update must produce a fingerprint");

        let expected = 5.0e-200;
        assert!((fingerprint.l2_norm - expected).abs() / expected < 1.0e-15);
    }

    #[test]
    fn direction_features_remain_available_at_large_magnitudes() {
        let update = [f64::MAX, f64::MAX];
        let fingerprint = compute_fingerprint(&update, Some(&update), None, None, 1.0e-12)
            .expect("finite update must produce a fingerprint");

        let cosine = fingerprint
            .cosine_to_reference
            .expect("large matching updates have a cosine similarity");
        assert!((cosine - 1.0).abs() < 1.0e-12);
        assert_eq!(fingerprint.sign_agreement, Some(1.0));
    }

    #[test]
    fn finite_extreme_update_reaches_absolute_norm_hard_gate() {
        let ordinary = compute_fingerprint(&[1.0, 1.0], Some(&[1.0, 1.0]), None, None, 1.0e-12)
            .expect("finite update must produce a fingerprint");
        let extreme = compute_fingerprint(
            &[f64::MAX, f64::MAX],
            Some(&[1.0, 1.0]),
            Some(&ordinary),
            None,
            1.0e-12,
        )
        .expect("finite update must produce a fingerprint");

        assert_eq!(extreme.finite_ratio, 1.0);
        assert_eq!(extreme.l2_norm, f64::MAX);
        assert!(extreme.log_l2_norm.is_finite());
        assert!(
            extreme
                .temporal_distance
                .is_some_and(|distance| distance.is_finite())
        );

        let outcome = score_round(
            &[
                ClientEvidence {
                    client_id: "extreme".to_owned(),
                    sample_count: 1,
                    fingerprint: extreme,
                },
                ClientEvidence {
                    client_id: "ordinary".to_owned(),
                    sample_count: 1,
                    fingerprint: ordinary,
                },
            ],
            &BTreeMap::new(),
            &TdawConfig::default(),
        )
        .expect("the extreme update should be rejected without aborting the round");
        let decision = outcome
            .decisions
            .iter()
            .find(|decision| decision.client_id == "extreme")
            .expect("extreme update decision");

        assert!(!decision.accepted);
        assert_eq!(decision.reason_codes, ["absolute_norm_cap"]);
    }

    #[test]
    fn newly_available_optional_features_do_not_create_temporal_drift() {
        let update = [1.0, -2.0];
        let previous =
            compute_fingerprint(&update, None, None, None, 1.0e-12).expect("bootstrap fingerprint");
        let current =
            compute_fingerprint(&update, Some(&update), Some(&previous), Some(0.25), 1.0e-12)
                .expect("fingerprint with newly available evidence");

        assert_eq!(current.temporal_distance, Some(0.0));
    }

    #[test]
    fn unchanged_update_has_no_temporal_drift_when_optional_features_are_present() {
        let update = [1.0, -2.0];
        let previous = compute_fingerprint(&update, Some(&update), None, Some(0.25), 1.0e-12)
            .expect("fingerprint with optional evidence");
        let current =
            compute_fingerprint(&update, Some(&update), Some(&previous), Some(0.25), 1.0e-12)
                .expect("unchanged fingerprint");

        assert_eq!(current.temporal_distance, Some(0.0));
    }

    #[test]
    fn invalid_epsilon_is_rejected() {
        for epsilon in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                compute_fingerprint(&[1.0], None, None, None, epsilon),
                Err(TdawError::InvalidConfig(
                    "fingerprint epsilon must be finite and positive".to_owned()
                ))
            );
        }
    }

    #[test]
    fn non_finite_reference_is_rejected() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                compute_fingerprint(&[1.0], Some(&[value]), None, None, 1.0e-12),
                Err(TdawError::InvalidConfig(
                    "fingerprint reference must contain only finite values".to_owned()
                ))
            );
        }
    }

    #[test]
    fn non_finite_validation_loss_delta_is_rejected() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                compute_fingerprint(&[1.0], None, None, Some(value), 1.0e-12),
                Err(TdawError::InvalidConfig(
                    "fingerprint validation_loss_delta must be finite when present".to_owned()
                ))
            );
        }
    }

    #[test]
    fn valid_epsilon_is_used_without_clamping() {
        let epsilon = 1.0e-20;
        let fingerprint = compute_fingerprint(&[0.0], None, None, None, epsilon)
            .expect("positive finite epsilon is valid");

        assert_eq!(fingerprint.log_l2_norm, epsilon.ln());
    }
}
