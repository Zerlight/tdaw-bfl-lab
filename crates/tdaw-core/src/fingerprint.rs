use crate::{Fingerprint, Result, TdawError};

/// Compute a compact fingerprint for one client update.
///
/// Non-finite coordinates are excluded from numerical summaries and represented
/// through `finite_ratio`; the scoring stage performs the hard rejection.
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
    if let Some(reference) = reference {
        if reference.len() != update.len() {
            return Err(TdawError::DimensionMismatch {
                expected: update.len(),
                actual: reference.len(),
            });
        }
    }

    let safe_epsilon = epsilon.max(1.0e-15);
    let finite_count = update.iter().filter(|value| value.is_finite()).count();
    let finite_ratio = finite_count as f64 / update.len() as f64;

    let mut squared_norm = 0.0;
    let mut absolute_sum = 0.0;
    let mut max_abs: f64 = 0.0;
    for value in update.iter().copied().filter(|value| value.is_finite()) {
        squared_norm += value * value;
        absolute_sum += value.abs();
        max_abs = max_abs.max(value.abs());
    }

    let l2_norm = squared_norm.sqrt();
    let mean_abs = if finite_count == 0 {
        0.0
    } else {
        absolute_sum / finite_count as f64
    };

    let (cosine_to_reference, sign_agreement) = match reference {
        None => (None, None),
        Some(reference) => direction_features(update, reference, safe_epsilon),
    };

    let mut fingerprint = Fingerprint {
        l2_norm,
        log_l2_norm: (l2_norm + safe_epsilon).ln(),
        mean_abs,
        max_abs,
        cosine_to_reference,
        sign_agreement,
        temporal_distance: None,
        validation_loss_delta: validation_loss_delta.filter(|value| value.is_finite()),
        finite_ratio,
    };

    fingerprint.temporal_distance = previous.map(|previous| temporal_distance(&fingerprint, previous, safe_epsilon));
    Ok(fingerprint)
}

fn direction_features(update: &[f64], reference: &[f64], epsilon: f64) -> (Option<f64>, Option<f64>) {
    let mut dot = 0.0;
    let mut update_squared = 0.0;
    let mut reference_squared = 0.0;
    let mut sign_matches = 0usize;
    let mut sign_compared = 0usize;

    for (update_value, reference_value) in update.iter().copied().zip(reference.iter().copied()) {
        if !update_value.is_finite() || !reference_value.is_finite() {
            continue;
        }
        dot += update_value * reference_value;
        update_squared += update_value * update_value;
        reference_squared += reference_value * reference_value;

        if update_value.abs() > epsilon && reference_value.abs() > epsilon {
            sign_compared += 1;
            if update_value.is_sign_positive() == reference_value.is_sign_positive() {
                sign_matches += 1;
            }
        }
    }

    let denominator = update_squared.sqrt() * reference_squared.sqrt();
    let cosine = if denominator > epsilon {
        Some((dot / denominator).clamp(-1.0, 1.0))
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
    let relative = |now: f64, before: f64| (now - before).abs() / (before.abs() + epsilon);
    let components = [
        (current.log_l2_norm - previous.log_l2_norm).abs(),
        relative(current.mean_abs, previous.mean_abs),
        relative(current.max_abs, previous.max_abs),
        (current.cosine_to_reference.unwrap_or(0.0)
            - previous.cosine_to_reference.unwrap_or(0.0))
        .abs(),
        (current.sign_agreement.unwrap_or(0.0) - previous.sign_agreement.unwrap_or(0.0)).abs(),
        (current.validation_loss_delta.unwrap_or(0.0)
            - previous.validation_loss_delta.unwrap_or(0.0))
        .abs(),
    ];
    let mean_square = components.iter().map(|value| value * value).sum::<f64>()
        / components.len() as f64;
    mean_square.sqrt()
}
