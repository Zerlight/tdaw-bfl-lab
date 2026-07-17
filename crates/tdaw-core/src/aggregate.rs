use std::collections::{BTreeMap, BTreeSet};

use crate::statistics::median;
use crate::{AggregateConfig, AggregationResult, ClientUpdate, Result, TdawError, WeightDecision};

/// Clip positive-weight accepted updates by a multiple of their median norm and
/// return their normalized weighted mean.
///
/// The clipping scale is `min(1, radius / (norm + epsilon))`, matching the
/// algorithm specification. Hard-rejected and zero-weight updates do not affect
/// the clipping radius or aggregate.
///
/// # Errors
///
/// Returns an error when the aggregation configuration is invalid, a supplied
/// update has no matching decision, update or decision IDs are duplicated, no
/// positive-weight update is accepted, or selected updates are empty,
/// non-finite, or dimensionally inconsistent.
pub fn aggregate_weighted(
    updates: &[ClientUpdate],
    decisions: &[WeightDecision],
    config: &AggregateConfig,
) -> Result<AggregationResult> {
    if updates.is_empty() {
        return Err(TdawError::NoAcceptedUpdates);
    }
    if !config.clip_factor.is_finite() || config.clip_factor <= 0.0 {
        return Err(TdawError::InvalidConfig(
            "aggregate.clip_factor must be finite and positive".to_owned(),
        ));
    }
    if !config.epsilon.is_finite() || config.epsilon <= 0.0 {
        return Err(TdawError::InvalidConfig(
            "aggregate.epsilon must be finite and positive".to_owned(),
        ));
    }

    let mut decision_map = BTreeMap::new();
    for decision in decisions {
        if decision_map
            .insert(decision.client_id.as_str(), decision)
            .is_some()
        {
            return Err(TdawError::InvalidConfig(format!(
                "duplicate weight decision ID: {}",
                decision.client_id
            )));
        }
    }

    validate_unique_client_ids(updates.iter())?;

    let mut selected: Vec<(&ClientUpdate, &WeightDecision)> = Vec::new();
    for update in updates {
        let decision = decision_map
            .get(update.client_id.as_str())
            .copied()
            .ok_or_else(|| TdawError::MissingDecision(update.client_id.clone()))?;
        if !decision.accepted {
            continue;
        }
        if !decision.normalized_weight.is_finite()
            || !(0.0..=1.0).contains(&decision.normalized_weight)
        {
            return Err(TdawError::InvalidConfig(format!(
                "normalized weight for client {} must be finite and in [0, 1]",
                update.client_id
            )));
        }
        if decision.normalized_weight == 0.0 {
            continue;
        }
        selected.push((update, decision));
    }

    let expected_dimension = validate_update_matrix(selected.iter().map(|(update, _)| *update))?;
    let total_weight = selected
        .iter()
        .map(|(_, decision)| decision.normalized_weight)
        .sum::<f64>();
    if (total_weight - 1.0).abs() > 1.0e-12 {
        return Err(TdawError::InvalidConfig(
            "positive accepted normalized weights must sum to 1".to_owned(),
        ));
    }
    let selected: Vec<(&ClientUpdate, &WeightDecision, f64)> = selected
        .into_iter()
        .map(|(update, decision)| {
            let norm = l2_norm(&update.values);
            if !norm.is_finite() {
                return Err(TdawError::NonFiniteAcceptedUpdate);
            }
            Ok((update, decision, norm))
        })
        .collect::<Result<_>>()?;

    let norms: Vec<f64> = selected.iter().map(|(_, _, norm)| *norm).collect();
    let clipping_radius = config.clip_factor * median(&norms)?;
    if !clipping_radius.is_finite() {
        return Err(TdawError::InvalidConfig(
            "aggregate clipping radius must be finite".to_owned(),
        ));
    }
    let mut aggregate = vec![0.0; expected_dimension];
    let mut clipped_client_ids = Vec::new();

    for (update, decision, norm) in &selected {
        let scale = (clipping_radius / (*norm + config.epsilon)).min(1.0);
        if scale < 1.0 && *norm > 0.0 {
            clipped_client_ids.push(update.client_id.clone());
        }
        for (coordinate, target) in aggregate.iter_mut().enumerate() {
            let value = update
                .values
                .get(coordinate)
                .ok_or(TdawError::DimensionMismatch {
                    expected: expected_dimension,
                    actual: update.values.len(),
                })?;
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

/// Return the coordinate-wise median across all supplied update vectors.
///
/// # Errors
///
/// Returns an error when no update is supplied or vectors are empty,
/// non-finite, dimensionally inconsistent, or identified by duplicate client
/// IDs.
pub fn coordinate_median(updates: &[ClientUpdate]) -> Result<Vec<f64>> {
    validate_unique_client_ids(updates.iter())?;
    let dimension = validate_update_matrix(updates.iter())?;
    let mut result = Vec::with_capacity(dimension);
    for coordinate in 0..dimension {
        let values = updates
            .iter()
            .map(|update| {
                update
                    .values
                    .get(coordinate)
                    .copied()
                    .ok_or(TdawError::DimensionMismatch {
                        expected: dimension,
                        actual: update.values.len(),
                    })
            })
            .collect::<Result<Vec<_>>>()?;
        result.push(median(&values)?);
    }
    Ok(result)
}

/// Return the coordinate-wise trimmed mean across all supplied update vectors.
///
/// For each coordinate, `floor(client_count * trim_fraction)` values are
/// removed from both tails before taking the arithmetic mean.
///
/// # Errors
///
/// Returns an error when the trim fraction is outside `[0, 0.5)`, no update is
/// supplied, or vectors are empty, non-finite, dimensionally inconsistent, or
/// identified by duplicate client IDs.
pub fn trimmed_mean(updates: &[ClientUpdate], trim_fraction: f64) -> Result<Vec<f64>> {
    if !(0.0..0.5).contains(&trim_fraction) {
        return Err(TdawError::InvalidTrimFraction(trim_fraction));
    }
    validate_unique_client_ids(updates.iter())?;
    let dimension = validate_update_matrix(updates.iter())?;
    let trim_count = ((updates.len() as f64) * trim_fraction).floor() as usize;
    let removed_count = trim_count
        .checked_mul(2)
        .ok_or(TdawError::InvalidTrimFraction(trim_fraction))?;
    let kept_count = updates
        .len()
        .checked_sub(removed_count)
        .filter(|count| *count > 0)
        .ok_or(TdawError::InvalidTrimFraction(trim_fraction))?;

    let mut result = Vec::with_capacity(dimension);
    for coordinate in 0..dimension {
        let mut values = updates
            .iter()
            .map(|update| {
                update
                    .values
                    .get(coordinate)
                    .copied()
                    .ok_or(TdawError::DimensionMismatch {
                        expected: dimension,
                        actual: update.values.len(),
                    })
            })
            .collect::<Result<Vec<_>>>()?;
        values.sort_by(f64::total_cmp);
        let kept = values.iter().skip(trim_count).take(kept_count);
        result.push(arithmetic_mean(kept, kept_count));
    }
    Ok(result)
}

fn validate_update_matrix<'a>(
    mut updates: impl Iterator<Item = &'a ClientUpdate>,
) -> Result<usize> {
    let first = updates.next().ok_or(TdawError::NoAcceptedUpdates)?;
    let dimension = first.values.len();
    if dimension == 0 {
        return Err(TdawError::EmptyUpdate);
    }
    validate_update(first, dimension)?;
    for update in updates {
        validate_update(update, dimension)?;
    }
    Ok(dimension)
}

fn validate_unique_client_ids<'a>(updates: impl Iterator<Item = &'a ClientUpdate>) -> Result<()> {
    let mut client_ids = BTreeSet::new();
    for update in updates {
        if !client_ids.insert(update.client_id.as_str()) {
            return Err(TdawError::InvalidConfig(format!(
                "duplicate client update ID: {}",
                update.client_id
            )));
        }
    }
    Ok(())
}

fn validate_update(update: &ClientUpdate, dimension: usize) -> Result<()> {
    if update.values.len() != dimension {
        return Err(TdawError::DimensionMismatch {
            expected: dimension,
            actual: update.values.len(),
        });
    }
    if update.values.iter().any(|value| !value.is_finite()) {
        return Err(TdawError::NonFiniteAcceptedUpdate);
    }
    Ok(())
}

fn l2_norm(values: &[f64]) -> f64 {
    values.iter().copied().fold(0.0, f64::hypot)
}

fn arithmetic_mean<'a>(values: impl Iterator<Item = &'a f64> + Clone, count: usize) -> f64 {
    let sum = values.clone().copied().sum::<f64>();
    if sum.is_finite() {
        return sum / count as f64;
    }

    let scale = values.clone().copied().map(f64::abs).fold(0.0, f64::max);
    if scale == 0.0 {
        return 0.0;
    }
    let scaled_mean = values.map(|value| *value / scale).sum::<f64>() / count as f64;
    scale * scaled_mean.clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ComponentScores;

    fn update(client_id: &str, values: Vec<f64>) -> ClientUpdate {
        ClientUpdate {
            client_id: client_id.to_owned(),
            values,
        }
    }

    fn decision(client_id: &str, accepted: bool, normalized_weight: f64) -> WeightDecision {
        WeightDecision {
            client_id: client_id.to_owned(),
            sample_count: 1,
            component_scores: ComponentScores::default(),
            anomaly_score: 0.0,
            anomaly_innovation: 0.0,
            trust: 1.0,
            accepted,
            reason_codes: Vec::new(),
            raw_weight: normalized_weight,
            normalized_weight,
        }
    }

    #[test]
    fn clipping_uses_specified_epsilon_denominator_and_positive_weights() {
        let updates = vec![update("active", vec![2.0]), update("zero", vec![100.0])];
        let decisions = vec![decision("active", true, 1.0), decision("zero", true, 0.0)];
        let config = AggregateConfig {
            clip_factor: 1.0,
            epsilon: 1.0,
            ..AggregateConfig::default()
        };

        let result = aggregate_weighted(&updates, &decisions, &config).expect("aggregate");
        let aggregate = result.aggregate.first().copied().expect("coordinate");

        assert_eq!(result.clipping_radius, 2.0);
        assert!((aggregate - (4.0 / 3.0)).abs() < 1.0e-15);
        assert_eq!(result.clipped_client_ids, vec!["active".to_owned()]);
        assert_eq!(result.accepted_client_count, 1);
    }

    #[test]
    fn accepted_non_finite_weight_is_rejected() {
        let updates = vec![update("client", vec![1.0])];

        for weight in [f64::NAN, f64::INFINITY] {
            let error = aggregate_weighted(
                &updates,
                &[decision("client", true, weight)],
                &AggregateConfig::default(),
            )
            .expect_err("non-finite weight");

            assert!(matches!(error, TdawError::InvalidConfig(_)));
        }
    }

    #[test]
    fn accepted_non_finite_update_is_rejected() {
        let error = aggregate_weighted(
            &[update("client", vec![f64::NAN])],
            &[decision("client", true, 1.0)],
            &AggregateConfig::default(),
        )
        .expect_err("non-finite update");

        assert_eq!(error, TdawError::NonFiniteAcceptedUpdate);
    }

    #[test]
    fn accepted_weights_must_be_normalized() {
        let updates = vec![update("a", vec![1.0]), update("b", vec![2.0])];
        let decisions = vec![decision("a", true, 0.25), decision("b", true, 0.25)];

        let error = aggregate_weighted(&updates, &decisions, &AggregateConfig::default())
            .expect_err("weights do not sum to one");

        assert_eq!(
            error,
            TdawError::InvalidConfig(
                "positive accepted normalized weights must sum to 1".to_owned()
            )
        );
    }

    #[test]
    fn hard_rejected_malformed_update_does_not_affect_aggregation() {
        let updates = vec![
            update("accepted", vec![2.0]),
            update("rejected", vec![f64::NAN, 1.0]),
        ];
        let decisions = vec![
            decision("accepted", true, 1.0),
            decision("rejected", false, 0.0),
        ];

        let result = aggregate_weighted(&updates, &decisions, &AggregateConfig::default())
            .expect("rejected update is excluded");

        assert_eq!(result.aggregate, vec![2.0]);
        assert_eq!(result.accepted_client_count, 1);
    }

    #[test]
    fn finite_update_with_representable_norm_does_not_overflow() {
        let updates = vec![update("client", vec![f64::MAX])];
        let decisions = vec![decision("client", true, 1.0)];
        let config = AggregateConfig {
            clip_factor: 1.0,
            ..AggregateConfig::default()
        };

        let result = aggregate_weighted(&updates, &decisions, &config)
            .expect("finite update has a representable norm");

        assert_eq!(result.clipping_radius, f64::MAX);
        assert_eq!(result.aggregate, vec![f64::MAX]);
    }

    #[test]
    fn duplicate_update_and_decision_ids_are_rejected() {
        let duplicate_updates = vec![update("client", vec![1.0]), update("client", vec![2.0])];
        let duplicate_decisions =
            vec![decision("client", true, 0.5), decision("client", true, 0.5)];

        assert_eq!(
            aggregate_weighted(
                &duplicate_updates,
                &[decision("client", true, 1.0)],
                &AggregateConfig::default(),
            ),
            Err(TdawError::InvalidConfig(
                "duplicate client update ID: client".to_owned()
            ))
        );
        assert_eq!(
            aggregate_weighted(
                &[update("client", vec![1.0])],
                &duplicate_decisions,
                &AggregateConfig::default(),
            ),
            Err(TdawError::InvalidConfig(
                "duplicate weight decision ID: client".to_owned()
            ))
        );
    }

    #[test]
    fn coordinate_baselines_reject_duplicate_client_ids() {
        let updates = vec![update("client", vec![1.0]), update("client", vec![2.0])];
        let expected = TdawError::InvalidConfig("duplicate client update ID: client".to_owned());

        assert_eq!(coordinate_median(&updates), Err(expected));
        assert_eq!(
            trimmed_mean(&updates, 0.0),
            Err(TdawError::InvalidConfig(
                "duplicate client update ID: client".to_owned()
            ))
        );
    }

    #[test]
    fn empty_contributor_sets_return_no_accepted_updates() {
        assert_eq!(coordinate_median(&[]), Err(TdawError::NoAcceptedUpdates));
        assert_eq!(trimmed_mean(&[], 0.2), Err(TdawError::NoAcceptedUpdates));
        assert_eq!(
            aggregate_weighted(
                &[update("rejected", vec![1.0])],
                &[decision("rejected", false, 0.0)],
                &AggregateConfig::default(),
            ),
            Err(TdawError::NoAcceptedUpdates)
        );
    }

    #[test]
    fn coordinate_baselines_reject_malformed_matrices() {
        let mismatched = vec![update("a", vec![1.0, 2.0]), update("b", vec![1.0])];
        let non_finite = vec![update("a", vec![1.0]), update("b", vec![f64::NAN])];

        assert_eq!(
            coordinate_median(&mismatched).expect_err("dimension mismatch"),
            TdawError::DimensionMismatch {
                expected: 2,
                actual: 1,
            }
        );
        assert_eq!(
            trimmed_mean(&non_finite, 0.0).expect_err("non-finite update"),
            TdawError::NonFiniteAcceptedUpdate
        );
    }

    #[test]
    fn trimmed_mean_stays_finite_when_the_direct_sum_overflows() {
        let updates = vec![
            update("a", vec![f64::MAX, -f64::MAX]),
            update("b", vec![f64::MAX, -f64::MAX]),
            update("c", vec![f64::MAX, f64::MAX]),
            update("d", vec![f64::MAX, f64::MAX]),
        ];

        assert_eq!(
            trimmed_mean(&updates, 0.0).expect("overflow-safe mean"),
            vec![f64::MAX, 0.0]
        );
    }
}
