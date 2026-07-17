use std::collections::BTreeMap;

use crate::statistics::{below_threshold, clamp01, median_absolute_deviation, smooth_excess};
use crate::{
    ClientEvidence, ClientHistory, ComponentScores, Result, RoundOutcome, TdawConfig, TdawError,
    WeightDecision,
};

const HARD_REJECTION_ANOMALY_SCORE: f64 = 1.0;

/// Score all clients in a round and produce normalized, capped weights.
pub fn score_round(
    evidence: &[ClientEvidence],
    histories: &BTreeMap<String, ClientHistory>,
    config: &TdawConfig,
) -> Result<RoundOutcome> {
    validate_config(config)?;
    if evidence.is_empty() {
        return Err(TdawError::EmptyEvidence);
    }

    let hard_reasons_by_client: Vec<Vec<String>> = evidence
        .iter()
        .map(|item| hard_rejection_reasons(item, config))
        .collect();
    let log_norms: Vec<f64> = evidence
        .iter()
        .zip(&hard_reasons_by_client)
        .filter(|(_, reasons)| reasons.is_empty())
        .map(|(item, _)| item.fingerprint.log_l2_norm)
        .collect();
    if log_norms.is_empty() {
        return Err(TdawError::NoAcceptedUpdates);
    }
    let (norm_center, norm_mad) = median_absolute_deviation(&log_norms, config.scoring.epsilon)?;

    let mut decisions = Vec::with_capacity(evidence.len());
    let mut next_histories = histories.clone();

    for (item, hard_reasons) in evidence.iter().zip(hard_reasons_by_client) {
        let prior = histories
            .get(&item.client_id)
            .cloned()
            .unwrap_or(ClientHistory {
                trust: config.temporal.initial_trust,
                ..ClientHistory::default()
            });

        if !hard_reasons.is_empty() {
            decisions.push(WeightDecision {
                client_id: item.client_id.clone(),
                sample_count: item.sample_count,
                component_scores: ComponentScores::default(),
                anomaly_score: HARD_REJECTION_ANOMALY_SCORE,
                anomaly_innovation: 0.0,
                trust: prior.trust,
                accepted: false,
                reason_codes: hard_reasons,
                raw_weight: 0.0,
                normalized_weight: 0.0,
            });
            continue;
        }

        let norm_z = (item.fingerprint.log_l2_norm - norm_center) / norm_mad;
        let component_scores = ComponentScores {
            norm: smooth_excess(
                norm_z.abs(),
                config.scoring.norm_z_soft,
                config.scoring.norm_z_scale,
            ),
            direction: below_threshold(
                item.fingerprint.cosine_to_reference,
                config.scoring.min_cosine,
                config.scoring.cosine_span,
            ),
            sign: below_threshold(
                item.fingerprint.sign_agreement,
                config.scoring.min_sign_agreement,
                config.scoring.sign_span,
            ),
            temporal: item
                .fingerprint
                .temporal_distance
                .map(|distance| {
                    smooth_excess(
                        distance,
                        config.scoring.temporal_soft,
                        config.scoring.temporal_scale,
                    )
                })
                .unwrap_or(0.0),
            validation: item
                .fingerprint
                .validation_loss_delta
                .map(|delta| {
                    smooth_excess(
                        delta,
                        config.scoring.validation_loss_soft,
                        config.scoring.validation_loss_scale,
                    )
                })
                .unwrap_or(0.0),
        };

        let anomaly_score = weighted_component_score(&component_scores, config);
        let anomaly_innovation = if prior.rounds_seen == 0 {
            0.0
        } else {
            anomaly_score - prior.last_anomaly
        };

        let base_trust =
            config.temporal.rho * prior.trust + (1.0 - config.temporal.rho) * (1.0 - anomaly_score);
        let trust = clamp01(
            base_trust - config.temporal.worsening_penalty * anomaly_innovation.max(0.0)
                + config.temporal.recovery_bonus * (-anomaly_innovation).max(0.0),
        );

        let mut accepted = true;
        let mut reason_codes = Vec::new();
        if prior.rounds_seen >= config.scoring.min_rounds_before_soft_reject
            && anomaly_score >= config.scoring.reject_threshold
        {
            accepted = false;
            reason_codes.push("anomaly_threshold".to_owned());
        }

        let raw_weight = if accepted {
            let sample_term =
                config.weighting.sample_power * ((item.sample_count as f64) + 1.0).ln();
            let logit = sample_term + config.weighting.trust_weight * trust
                - config.weighting.anomaly_weight * anomaly_score;
            (logit / config.weighting.temperature)
                .clamp(-50.0, 50.0)
                .exp()
        } else {
            0.0
        };

        let anomaly_ema = if prior.rounds_seen == 0 {
            anomaly_score
        } else {
            config.temporal.rho * prior.anomaly_ema + (1.0 - config.temporal.rho) * anomaly_score
        };
        next_histories.insert(
            item.client_id.clone(),
            ClientHistory {
                trust,
                last_anomaly: anomaly_score,
                anomaly_ema,
                rounds_seen: prior.rounds_seen + 1,
            },
        );

        decisions.push(WeightDecision {
            client_id: item.client_id.clone(),
            sample_count: item.sample_count,
            component_scores,
            anomaly_score,
            anomaly_innovation,
            trust,
            accepted,
            reason_codes,
            raw_weight,
            normalized_weight: 0.0,
        });
    }

    let mut used_fallback = false;
    if decisions.iter().all(|decision| !decision.accepted) {
        if !config.weighting.fallback_keep_best {
            return Err(TdawError::NoAcceptedUpdates);
        }
        let best_index = decisions
            .iter()
            .enumerate()
            .filter(|(_, decision)| !has_hard_rejection(&decision.reason_codes))
            .min_by(|(_, left), (_, right)| left.anomaly_score.total_cmp(&right.anomaly_score))
            .map(|(index, _)| index)
            .ok_or(TdawError::NoAcceptedUpdates)?;
        let best = &mut decisions[best_index];
        best.accepted = true;
        best.raw_weight = 1.0;
        best.reason_codes.push("fallback_keep_best".to_owned());
        used_fallback = true;
    }

    let raw_weights: Vec<f64> = decisions
        .iter()
        .map(|decision| decision.raw_weight)
        .collect();
    let accepted: Vec<bool> = decisions.iter().map(|decision| decision.accepted).collect();
    let normalized = capped_normalize(&raw_weights, &accepted, config.weighting.max_weight);
    for (decision, weight) in decisions.iter_mut().zip(normalized) {
        decision.normalized_weight = weight;
    }

    Ok(RoundOutcome {
        decisions,
        next_histories,
        used_fallback,
    })
}

fn has_hard_rejection(reason_codes: &[String]) -> bool {
    reason_codes.iter().any(|reason| {
        matches!(
            reason.as_str(),
            "non_finite_update" | "absolute_norm_cap" | "zero_update"
        )
    })
}

fn hard_rejection_reasons(item: &ClientEvidence, config: &TdawConfig) -> Vec<String> {
    let mut reasons = Vec::new();
    if item.fingerprint.finite_ratio < config.scoring.min_finite_ratio {
        reasons.push("non_finite_update".to_owned());
    }
    if item.fingerprint.l2_norm > config.scoring.absolute_max_norm {
        reasons.push("absolute_norm_cap".to_owned());
    }
    if config.scoring.reject_zero_norm && item.fingerprint.l2_norm <= config.scoring.epsilon {
        reasons.push("zero_update".to_owned());
    }
    reasons
}

fn weighted_component_score(scores: &ComponentScores, config: &TdawConfig) -> f64 {
    let weighted = config.scoring.norm_weight * scores.norm
        + config.scoring.direction_weight * scores.direction
        + config.scoring.sign_weight * scores.sign
        + config.scoring.temporal_weight * scores.temporal
        + config.scoring.validation_weight * scores.validation;
    let total = config.scoring.norm_weight
        + config.scoring.direction_weight
        + config.scoring.sign_weight
        + config.scoring.temporal_weight
        + config.scoring.validation_weight;
    if total <= config.scoring.epsilon {
        0.0
    } else {
        clamp01(weighted / total)
    }
}

fn capped_normalize(raw: &[f64], accepted: &[bool], requested_cap: f64) -> Vec<f64> {
    let accepted_indices: Vec<usize> = accepted
        .iter()
        .enumerate()
        .filter_map(|(index, is_accepted)| is_accepted.then_some(index))
        .collect();
    let mut result = vec![0.0; raw.len()];
    if accepted_indices.is_empty() {
        return result;
    }

    let feasible_cap = requested_cap
        .max(1.0 / accepted_indices.len() as f64)
        .min(1.0);
    let mut active = accepted_indices;
    let mut remaining_mass = 1.0;

    loop {
        if active.is_empty() || remaining_mass <= 1.0e-15 {
            break;
        }
        let total_raw: f64 = active.iter().map(|index| raw[*index].max(0.0)).sum();
        let equal_fallback = total_raw <= 1.0e-15;
        let active_len = active.len() as f64;
        let offenders: Vec<usize> = active
            .iter()
            .copied()
            .filter(|index| {
                let proposed = if equal_fallback {
                    remaining_mass / active_len
                } else {
                    remaining_mass * raw[*index].max(0.0) / total_raw
                };
                proposed > feasible_cap + 1.0e-15
            })
            .collect();

        if offenders.is_empty() {
            for index in active {
                result[index] = if equal_fallback {
                    remaining_mass / active_len
                } else {
                    remaining_mass * raw[index].max(0.0) / total_raw
                };
            }
            break;
        }

        for index in &offenders {
            result[*index] = feasible_cap;
            remaining_mass = (remaining_mass - feasible_cap).max(0.0);
        }
        active.retain(|index| !offenders.contains(index));
    }

    result
}

fn validate_config(config: &TdawConfig) -> Result<()> {
    if !(0.0..=1.0).contains(&config.temporal.rho) {
        return Err(TdawError::InvalidConfig(
            "temporal.rho must be in [0, 1]".to_owned(),
        ));
    }
    if !config.temporal.worsening_penalty.is_finite()
        || !config.temporal.recovery_bonus.is_finite()
        || config.temporal.worsening_penalty < 0.0
        || config.temporal.recovery_bonus < 0.0
    {
        return Err(TdawError::InvalidConfig(
            "temporal penalties must be finite and non-negative".to_owned(),
        ));
    }
    let innovation_disabled =
        config.temporal.worsening_penalty == 0.0 && config.temporal.recovery_bonus == 0.0;
    if !innovation_disabled && config.temporal.worsening_penalty <= config.temporal.recovery_bonus {
        return Err(TdawError::InvalidConfig(
            "temporal.worsening_penalty must exceed temporal.recovery_bonus".to_owned(),
        ));
    }
    if !(0.0..=1.0).contains(&config.temporal.initial_trust) {
        return Err(TdawError::InvalidConfig(
            "temporal.initial_trust must be in [0, 1]".to_owned(),
        ));
    }
    if config.weighting.temperature <= 0.0 {
        return Err(TdawError::InvalidConfig(
            "weighting.temperature must be positive".to_owned(),
        ));
    }
    if !(0.0..=1.0).contains(&config.weighting.max_weight) || config.weighting.max_weight == 0.0 {
        return Err(TdawError::InvalidConfig(
            "weighting.max_weight must be in (0, 1]".to_owned(),
        ));
    }
    if config.scoring.epsilon <= 0.0 || config.aggregate.epsilon <= 0.0 {
        return Err(TdawError::InvalidConfig(
            "epsilon values must be positive".to_owned(),
        ));
    }
    Ok(())
}
