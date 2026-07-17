use std::collections::{BTreeMap, BTreeSet};

use crate::statistics::{below_threshold, clamp01, median_absolute_deviation, smooth_excess};
use crate::{
    ClientEvidence, ClientHistory, ComponentScores, Result, RoundOutcome, TdawConfig, TdawError,
    WeightDecision,
};

const HARD_REJECTION_ANOMALY_SCORE: f64 = 1.0;

/// Scores one round of client evidence and produces normalized, capped weights.
///
/// Hard-gated evidence is excluded from robust statistics, soft scoring, and
/// history updates. Soft rejections may use the configured lowest-anomaly
/// fallback, but hard rejections never do. The returned history advances only
/// for clients whose evidence passed the hard gates. Raw weights are shifted
/// by the largest accepted logit before exponentiation; that common factor
/// preserves their normalized and capped values without overflow.
///
/// # Errors
///
/// Returns [`TdawError::EmptyEvidence`] for an empty round,
/// [`TdawError::NoAcceptedUpdates`] when no client can be retained, and
/// [`TdawError::InvalidConfig`] when configuration, supplied evidence, or
/// history contains invalid numeric values.
pub fn score_round(
    evidence: &[ClientEvidence],
    histories: &BTreeMap<String, ClientHistory>,
    config: &TdawConfig,
) -> Result<RoundOutcome> {
    validate_config(config)?;
    if evidence.is_empty() {
        return Err(TdawError::EmptyEvidence);
    }
    let mut client_ids = BTreeSet::new();
    for item in evidence {
        if !client_ids.insert(item.client_id.as_str()) {
            return Err(TdawError::InvalidConfig(format!(
                "duplicate client evidence ID: {}",
                item.client_id
            )));
        }
    }
    for history in histories.values() {
        validate_history(history)?;
    }

    let hard_reasons_by_client: Vec<Vec<String>> = evidence
        .iter()
        .map(|item| {
            let rounds_seen = histories
                .get(&item.client_id)
                .map_or(0, |history| history.rounds_seen);
            hard_rejection_reasons(item, rounds_seen, config)
        })
        .collect::<Result<_>>()?;
    for (item, hard_reasons) in evidence.iter().zip(&hard_reasons_by_client) {
        if hard_reasons.is_empty() {
            validate_soft_evidence(item)?;
        }
    }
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
    if !norm_center.is_finite() || !norm_mad.is_finite() || norm_mad <= 0.0 {
        return Err(TdawError::InvalidConfig(
            "robust norm statistics must be finite and positive".to_owned(),
        ));
    }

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
                rounds_seen: prior.rounds_seen.checked_add(1).ok_or_else(|| {
                    TdawError::InvalidConfig("client history rounds_seen overflowed".to_owned())
                })?,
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
            raw_weight: 0.0,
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
        let best = decisions.get_mut(best_index).ok_or_else(|| {
            TdawError::InvalidConfig("fallback client index was unavailable".to_owned())
        })?;
        best.accepted = true;
        best.raw_weight = 1.0;
        best.reason_codes.push("fallback_keep_best".to_owned());
        used_fallback = true;
    }

    let logits = accepted_weight_logits(&decisions, config)?;
    assign_stable_raw_weights(&mut decisions, &logits)?;
    let accepted: Vec<bool> = decisions.iter().map(|decision| decision.accepted).collect();
    let normalized = capped_normalize_logits(&logits, &accepted, config.weighting.max_weight)?;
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

fn hard_rejection_reasons(
    item: &ClientEvidence,
    rounds_seen: u64,
    config: &TdawConfig,
) -> Result<Vec<String>> {
    let fingerprint = &item.fingerprint;
    if !fingerprint.finite_ratio.is_finite() || !(0.0..=1.0).contains(&fingerprint.finite_ratio) {
        return Err(TdawError::InvalidConfig(
            "fingerprint.finite_ratio must be finite and in [0, 1]".to_owned(),
        ));
    }
    if fingerprint.finite_ratio < 1.0 {
        return Ok(vec!["non_finite_update".to_owned()]);
    }
    if fingerprint.l2_norm.is_nan() || fingerprint.l2_norm < 0.0 {
        return Err(TdawError::InvalidConfig(
            "fingerprint.l2_norm must be non-negative and not NaN".to_owned(),
        ));
    }
    if fingerprint.l2_norm > config.scoring.absolute_max_norm {
        return Ok(vec!["absolute_norm_cap".to_owned()]);
    }
    if config.scoring.reject_zero_norm
        && rounds_seen >= config.scoring.min_rounds_before_zero_reject
        && fingerprint.l2_norm == 0.0
    {
        return Ok(vec!["zero_update".to_owned()]);
    }
    Ok(Vec::new())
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
    clamp01(weighted / total)
}

fn weight_logit(
    sample_count: u64,
    trust: f64,
    anomaly_score: f64,
    config: &TdawConfig,
) -> Result<f64> {
    let sample_term = config.weighting.sample_power * ((sample_count as f64) + 1.0).ln();
    let logit = sample_term + config.weighting.trust_weight * trust
        - config.weighting.anomaly_weight * anomaly_score;
    let scaled_logit = logit / config.weighting.temperature;
    if !scaled_logit.is_finite() {
        return Err(TdawError::InvalidConfig(
            "weighting logit must be finite for every accepted client".to_owned(),
        ));
    }

    Ok(scaled_logit)
}

fn accepted_weight_logits(decisions: &[WeightDecision], config: &TdawConfig) -> Result<Vec<f64>> {
    decisions
        .iter()
        .map(|decision| {
            if decision.accepted {
                weight_logit(
                    decision.sample_count,
                    decision.trust,
                    decision.anomaly_score,
                    config,
                )
            } else {
                Ok(0.0)
            }
        })
        .collect()
}

fn assign_stable_raw_weights(decisions: &mut [WeightDecision], logits: &[f64]) -> Result<()> {
    if decisions.len() != logits.len() {
        return Err(TdawError::DimensionMismatch {
            expected: decisions.len(),
            actual: logits.len(),
        });
    }
    let maximum_logit = decisions
        .iter()
        .zip(logits)
        .filter(|(decision, _)| decision.accepted)
        .map(|(_, logit)| *logit)
        .max_by(f64::total_cmp)
        .ok_or(TdawError::NoAcceptedUpdates)?;

    for (decision, logit) in decisions.iter_mut().zip(logits) {
        if decision.accepted {
            decision.raw_weight = (*logit - maximum_logit).exp();
        }
    }
    Ok(())
}

fn capped_normalize_logits(
    logits: &[f64],
    accepted: &[bool],
    requested_cap: f64,
) -> Result<Vec<f64>> {
    if logits.len() != accepted.len() {
        return Err(TdawError::DimensionMismatch {
            expected: logits.len(),
            actual: accepted.len(),
        });
    }
    if logits.iter().any(|logit| !logit.is_finite()) {
        return Err(TdawError::InvalidConfig(
            "weighting logits must be finite".to_owned(),
        ));
    }

    let active: Vec<(usize, f64)> = logits
        .iter()
        .copied()
        .zip(accepted)
        .enumerate()
        .filter_map(|(index, (logit, is_accepted))| is_accepted.then_some((index, logit)))
        .collect();
    capped_water_fill(
        active,
        logits.len(),
        requested_cap,
        |active, remaining_mass| {
            let maximum_logit = active
                .iter()
                .map(|(_, logit)| *logit)
                .max_by(f64::total_cmp)
                .ok_or(TdawError::NoAcceptedUpdates)?;
            let exp_sum: f64 = active
                .iter()
                .map(|(_, logit)| (*logit - maximum_logit).exp())
                .sum();

            Ok(active
                .iter()
                .map(|(index, logit)| {
                    (
                        *index,
                        remaining_mass * (*logit - maximum_logit).exp() / exp_sum,
                    )
                })
                .collect())
        },
    )
}

fn capped_water_fill<F>(
    mut active: Vec<(usize, f64)>,
    result_len: usize,
    requested_cap: f64,
    proposed_weights: F,
) -> Result<Vec<f64>>
where
    F: Fn(&[(usize, f64)], f64) -> Result<Vec<(usize, f64)>>,
{
    let mut result = vec![0.0; result_len];
    if active.is_empty() {
        return Ok(result);
    }

    let feasible_cap = requested_cap.max(1.0 / active.len() as f64).min(1.0);
    let mut remaining_mass = 1.0;

    loop {
        let proposed = proposed_weights(&active, remaining_mass)?;
        let offenders: Vec<usize> = proposed
            .iter()
            .filter_map(|(index, weight)| (*weight > feasible_cap + 1.0e-15).then_some(*index))
            .collect();

        if offenders.is_empty() {
            for (index, weight) in proposed {
                *result.get_mut(index).ok_or(TdawError::DimensionMismatch {
                    expected: result_len,
                    actual: index.saturating_add(1),
                })? = weight;
            }
            return Ok(result);
        }

        for index in &offenders {
            *result.get_mut(*index).ok_or(TdawError::DimensionMismatch {
                expected: result_len,
                actual: index.saturating_add(1),
            })? = feasible_cap;
            remaining_mass = (remaining_mass - feasible_cap).max(0.0);
        }
        active.retain(|(index, _)| !offenders.contains(index));
    }
}

fn validate_config(config: &TdawConfig) -> Result<()> {
    if !config.temporal.rho.is_finite() || !(0.0..=1.0).contains(&config.temporal.rho) {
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
    if !config.temporal.initial_trust.is_finite()
        || !(0.0..=1.0).contains(&config.temporal.initial_trust)
    {
        return Err(TdawError::InvalidConfig(
            "temporal.initial_trust must be in [0, 1]".to_owned(),
        ));
    }
    if !config.weighting.temperature.is_finite() || config.weighting.temperature <= 0.0 {
        return Err(TdawError::InvalidConfig(
            "weighting.temperature must be positive".to_owned(),
        ));
    }
    if !config.weighting.max_weight.is_finite()
        || !(0.0..=1.0).contains(&config.weighting.max_weight)
        || config.weighting.max_weight == 0.0
    {
        return Err(TdawError::InvalidConfig(
            "weighting.max_weight must be in (0, 1]".to_owned(),
        ));
    }
    if !config.scoring.epsilon.is_finite()
        || config.scoring.epsilon <= 0.0
        || !config.aggregate.epsilon.is_finite()
        || config.aggregate.epsilon <= 0.0
    {
        return Err(TdawError::InvalidConfig(
            "epsilon values must be finite and positive".to_owned(),
        ));
    }
    validate_scoring_config(config)?;
    validate_weighting_config(config)?;
    validate_aggregate_config(config)?;
    Ok(())
}

fn validate_scoring_config(config: &TdawConfig) -> Result<()> {
    let scoring = &config.scoring;
    if !scoring.min_finite_ratio.is_finite() || scoring.min_finite_ratio != 1.0 {
        return Err(TdawError::InvalidConfig(
            "scoring.min_finite_ratio must equal 1.0 to reject every non-finite update".to_owned(),
        ));
    }
    if !scoring.absolute_max_norm.is_finite() || scoring.absolute_max_norm <= 0.0 {
        return Err(TdawError::InvalidConfig(
            "scoring.absolute_max_norm must be finite and positive".to_owned(),
        ));
    }
    validate_non_negative(
        scoring.norm_z_soft,
        "scoring.norm_z_soft must be finite and non-negative",
    )?;
    validate_positive(
        scoring.norm_z_scale,
        "scoring.norm_z_scale must be finite and positive",
    )?;
    if !scoring.min_cosine.is_finite() || !(-1.0..=1.0).contains(&scoring.min_cosine) {
        return Err(TdawError::InvalidConfig(
            "scoring.min_cosine must be finite and in [-1, 1]".to_owned(),
        ));
    }
    validate_positive(
        scoring.cosine_span,
        "scoring.cosine_span must be finite and positive",
    )?;
    if !scoring.min_sign_agreement.is_finite() || !(0.0..=1.0).contains(&scoring.min_sign_agreement)
    {
        return Err(TdawError::InvalidConfig(
            "scoring.min_sign_agreement must be finite and in [0, 1]".to_owned(),
        ));
    }
    validate_positive(
        scoring.sign_span,
        "scoring.sign_span must be finite and positive",
    )?;
    validate_non_negative(
        scoring.temporal_soft,
        "scoring.temporal_soft must be finite and non-negative",
    )?;
    validate_positive(
        scoring.temporal_scale,
        "scoring.temporal_scale must be finite and positive",
    )?;
    if !scoring.validation_loss_soft.is_finite() {
        return Err(TdawError::InvalidConfig(
            "scoring.validation_loss_soft must be finite".to_owned(),
        ));
    }
    validate_positive(
        scoring.validation_loss_scale,
        "scoring.validation_loss_scale must be finite and positive",
    )?;
    for (weight, name) in [
        (scoring.norm_weight, "scoring.norm_weight"),
        (scoring.direction_weight, "scoring.direction_weight"),
        (scoring.sign_weight, "scoring.sign_weight"),
        (scoring.temporal_weight, "scoring.temporal_weight"),
        (scoring.validation_weight, "scoring.validation_weight"),
    ] {
        validate_non_negative(weight, &format!("{name} must be finite and non-negative"))?;
    }
    let total_weight = scoring.norm_weight
        + scoring.direction_weight
        + scoring.sign_weight
        + scoring.temporal_weight
        + scoring.validation_weight;
    if !total_weight.is_finite() || total_weight <= 0.0 {
        return Err(TdawError::InvalidConfig(
            "scoring component weights must have a finite positive sum".to_owned(),
        ));
    }
    if !scoring.reject_threshold.is_finite() || !(0.0..=1.0).contains(&scoring.reject_threshold) {
        return Err(TdawError::InvalidConfig(
            "scoring.reject_threshold must be finite and in [0, 1]".to_owned(),
        ));
    }
    Ok(())
}

fn validate_weighting_config(config: &TdawConfig) -> Result<()> {
    for (value, name) in [
        (config.weighting.sample_power, "weighting.sample_power"),
        (config.weighting.trust_weight, "weighting.trust_weight"),
        (config.weighting.anomaly_weight, "weighting.anomaly_weight"),
    ] {
        validate_non_negative(value, &format!("{name} must be finite and non-negative"))?;
    }
    Ok(())
}

fn validate_aggregate_config(config: &TdawConfig) -> Result<()> {
    validate_positive(
        config.aggregate.clip_factor,
        "aggregate.clip_factor must be finite and positive",
    )?;
    if !config.aggregate.trimmed_fraction.is_finite()
        || !(0.0..0.5).contains(&config.aggregate.trimmed_fraction)
    {
        return Err(TdawError::InvalidConfig(
            "aggregate.trimmed_fraction must be finite and in [0, 0.5)".to_owned(),
        ));
    }
    Ok(())
}

fn validate_soft_evidence(item: &ClientEvidence) -> Result<()> {
    let fingerprint = &item.fingerprint;
    for (value, name) in [
        (fingerprint.log_l2_norm, "fingerprint.log_l2_norm"),
        (fingerprint.mean_abs, "fingerprint.mean_abs"),
        (fingerprint.max_abs, "fingerprint.max_abs"),
    ] {
        if !value.is_finite() {
            return Err(TdawError::InvalidConfig(format!("{name} must be finite")));
        }
    }
    for (value, name) in [
        (fingerprint.mean_abs, "fingerprint.mean_abs"),
        (fingerprint.max_abs, "fingerprint.max_abs"),
    ] {
        if value < 0.0 {
            return Err(TdawError::InvalidConfig(format!(
                "{name} must be non-negative"
            )));
        }
    }
    validate_optional_range(
        fingerprint.cosine_to_reference,
        -1.0,
        1.0,
        "fingerprint.cosine_to_reference",
    )?;
    validate_optional_range(
        fingerprint.sign_agreement,
        0.0,
        1.0,
        "fingerprint.sign_agreement",
    )?;
    if let Some(distance) = fingerprint.temporal_distance
        && (!distance.is_finite() || distance < 0.0)
    {
        return Err(TdawError::InvalidConfig(
            "fingerprint.temporal_distance must be finite and non-negative".to_owned(),
        ));
    }
    if let Some(delta) = fingerprint.validation_loss_delta
        && !delta.is_finite()
    {
        return Err(TdawError::InvalidConfig(
            "fingerprint.validation_loss_delta must be finite when present".to_owned(),
        ));
    }
    Ok(())
}

fn validate_history(history: &ClientHistory) -> Result<()> {
    for (value, name) in [
        (history.trust, "client history trust"),
        (history.last_anomaly, "client history last_anomaly"),
        (history.anomaly_ema, "client history anomaly_ema"),
    ] {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(TdawError::InvalidConfig(format!(
                "{name} must be finite and in [0, 1]"
            )));
        }
    }
    Ok(())
}

fn validate_optional_range(
    value: Option<f64>,
    minimum: f64,
    maximum: f64,
    name: &str,
) -> Result<()> {
    if let Some(value) = value
        && (!value.is_finite() || !(minimum..=maximum).contains(&value))
    {
        return Err(TdawError::InvalidConfig(format!(
            "{name} must be finite and in [{minimum}, {maximum}] when present"
        )));
    }
    Ok(())
}

fn validate_non_negative(value: f64, message: &str) -> Result<()> {
    if !value.is_finite() || value < 0.0 {
        return Err(TdawError::InvalidConfig(message.to_owned()));
    }
    Ok(())
}

fn validate_positive(value: f64, message: &str) -> Result<()> {
    if !value.is_finite() || value <= 0.0 {
        return Err(TdawError::InvalidConfig(message.to_owned()));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
