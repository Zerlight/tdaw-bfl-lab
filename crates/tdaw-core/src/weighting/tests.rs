use std::collections::BTreeMap;

use super::{capped_normalize_logits, score_round};
use crate::{ClientEvidence, ClientHistory, Fingerprint, TdawConfig, TdawError};

fn validation_evidence(client_id: &str, validation_loss_delta: f64) -> ClientEvidence {
    ClientEvidence {
        client_id: client_id.to_owned(),
        sample_count: 1,
        fingerprint: Fingerprint {
            l2_norm: 1.0,
            log_l2_norm: 0.0,
            mean_abs: 1.0,
            max_abs: 1.0,
            cosine_to_reference: None,
            sign_agreement: None,
            temporal_distance: None,
            validation_loss_delta: Some(validation_loss_delta),
            finite_ratio: 1.0,
        },
    }
}

fn validation_only_config() -> TdawConfig {
    let mut config = TdawConfig::default();
    config.scoring.norm_weight = 0.0;
    config.scoring.direction_weight = 0.0;
    config.scoring.sign_weight = 0.0;
    config.scoring.temporal_weight = 0.0;
    config.scoring.validation_weight = 1.0;
    config.scoring.validation_loss_soft = 0.0;
    config.scoring.validation_loss_scale = 1.0;
    config
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1.0e-12,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn capped_water_filling_redistributes_skewed_weight_mass() {
    let normalized = capped_normalize_logits(&[100.0_f64.ln(), 0.0, 0.0], &[true; 3], 0.4)
        .expect("finite logits for raw weights [100, 1, 1]");

    assert_eq!(normalized.len(), 3);
    for (actual, expected) in normalized.iter().zip([0.4, 0.3, 0.3]) {
        assert!((*actual - expected).abs() < 1.0e-12);
    }
    assert!((normalized.iter().sum::<f64>() - 1.0).abs() < 1.0e-12);
}

#[test]
fn capped_normalization_is_stable_for_extreme_finite_logits() {
    let normalized = capped_normalize_logits(
        &[f64::MAX, f64::MIN, 0.0, f64::MAX],
        &[true, true, true, false],
        0.4,
    )
    .expect("finite logits remain normalizable after stable shifting");

    for (actual, expected) in normalized.iter().zip([0.4, 0.2, 0.4, 0.0]) {
        assert_close(*actual, expected);
        assert!(actual.is_finite());
    }
    assert_close(normalized.iter().sum(), 1.0);
    assert!(normalized[..3].iter().all(|weight| *weight <= 0.4));
}

#[test]
fn infeasible_cap_relaxes_only_to_the_smallest_normalizing_cap() {
    let normalized = capped_normalize_logits(&[0.0, 0.0, 10.0], &[true, true, false], 0.1)
        .expect("two accepted clients require a cap of at least one half");

    assert_eq!(normalized, vec![0.5, 0.5, 0.0]);
}

#[test]
fn hard_gates_run_before_soft_evidence_validation() {
    let config = validation_only_config();
    let mut non_finite_update = validation_evidence("non-finite", 0.0);
    non_finite_update.fingerprint.finite_ratio = 0.5;
    non_finite_update.fingerprint.l2_norm = f64::NAN;
    non_finite_update.fingerprint.log_l2_norm = f64::NAN;
    non_finite_update.fingerprint.temporal_distance = Some(f64::INFINITY);
    let mut oversized_update = validation_evidence("oversized", 0.0);
    oversized_update.fingerprint.l2_norm = f64::MAX;
    oversized_update.fingerprint.log_l2_norm = f64::INFINITY;
    oversized_update.fingerprint.mean_abs = f64::INFINITY;
    let evidence = [
        non_finite_update,
        oversized_update,
        validation_evidence("accepted", 0.0),
    ];
    let prior = ClientHistory {
        trust: 0.6,
        last_anomaly: 0.2,
        anomaly_ema: 0.2,
        rounds_seen: 1,
    };
    let histories = BTreeMap::from([
        ("non-finite".to_owned(), prior.clone()),
        ("oversized".to_owned(), prior.clone()),
    ]);

    let outcome = score_round(&evidence, &histories, &config)
        .expect("hard-rejected soft fields must not fail the round");

    for (client_id, reason) in [
        ("non-finite", "non_finite_update"),
        ("oversized", "absolute_norm_cap"),
    ] {
        let decision = outcome
            .decisions
            .iter()
            .find(|decision| decision.client_id == client_id)
            .expect("hard-rejected decision");
        assert!(!decision.accepted);
        assert_eq!(decision.reason_codes, vec![reason.to_owned()]);
        assert_eq!(outcome.next_histories.get(client_id), Some(&prior));
    }
    assert!(
        outcome
            .decisions
            .iter()
            .find(|decision| decision.client_id == "accepted")
            .expect("accepted decision")
            .accepted
    );
}

#[test]
fn zero_gate_does_not_reject_positive_sub_epsilon_norms() {
    let mut config = validation_only_config();
    config.scoring.reject_zero_norm = true;
    config.scoring.min_rounds_before_zero_reject = 0;
    config.weighting.max_weight = 1.0;
    let positive_norm = config.scoring.epsilon / 2.0;
    let mut positive = validation_evidence("positive", 0.0);
    positive.fingerprint.l2_norm = positive_norm;
    positive.fingerprint.log_l2_norm = (positive_norm + config.scoring.epsilon).ln();
    positive.fingerprint.mean_abs = positive_norm;
    positive.fingerprint.max_abs = positive_norm;
    let mut zero = validation_evidence("zero", 0.0);
    zero.fingerprint.l2_norm = 0.0;
    zero.fingerprint.log_l2_norm = config.scoring.epsilon.ln();
    zero.fingerprint.mean_abs = 0.0;
    zero.fingerprint.max_abs = 0.0;

    let outcome = score_round(&[positive, zero], &BTreeMap::new(), &config)
        .expect("positive sub-epsilon norm remains eligible");
    let positive_decision = &outcome.decisions[0];
    let zero_decision = &outcome.decisions[1];

    assert!(positive_decision.accepted);
    assert!(positive_decision.reason_codes.is_empty());
    assert!(!zero_decision.accepted);
    assert_eq!(zero_decision.reason_codes, vec!["zero_update".to_owned()]);
}

#[test]
fn zero_gate_waits_for_the_configured_warm_up() {
    let mut config = validation_only_config();
    config.scoring.reject_zero_norm = true;
    config.scoring.min_rounds_before_zero_reject = 1;
    config.weighting.max_weight = 1.0;
    let mut zero = validation_evidence("zero", 0.0);
    zero.fingerprint.l2_norm = 0.0;
    zero.fingerprint.log_l2_norm = config.scoring.epsilon.ln();
    zero.fingerprint.mean_abs = 0.0;
    zero.fingerprint.max_abs = 0.0;

    let first = score_round(std::slice::from_ref(&zero), &BTreeMap::new(), &config)
        .expect("first zero update remains eligible during warm-up");
    assert!(first.decisions[0].accepted);

    let second = score_round(
        &[zero, validation_evidence("peer", 0.0)],
        &first.next_histories,
        &config,
    )
    .expect("a peer keeps the post-warm-up round aggregatable");
    let zero_decision = second
        .decisions
        .iter()
        .find(|decision| decision.client_id == "zero")
        .expect("zero-update decision");

    assert!(!zero_decision.accepted);
    assert_eq!(zero_decision.reason_codes, ["zero_update"]);
    assert_eq!(
        second.next_histories.get("zero"),
        first.next_histories.get("zero")
    );
}

#[test]
fn duplicate_client_evidence_is_rejected_before_history_overwrite() {
    let item = validation_evidence("duplicate", 0.0);

    assert_eq!(
        score_round(
            &[item.clone(), item],
            &BTreeMap::new(),
            &validation_only_config()
        ),
        Err(TdawError::InvalidConfig(
            "duplicate client evidence ID: duplicate".to_owned()
        ))
    );
}

#[test]
fn deterioration_penalty_exceeds_one_step_recovery() {
    let mut config = validation_only_config();
    config.scoring.min_rounds_before_soft_reject = u64::MAX;
    config.weighting.max_weight = 1.0;

    let benign = [validation_evidence("client", 0.0)];
    let first = score_round(&benign, &BTreeMap::new(), &config).expect("benign round");
    let first_decision = &first.decisions[0];

    let deteriorated_evidence = [validation_evidence("client", std::f64::consts::LN_2)];
    let deteriorated = score_round(&deteriorated_evidence, &first.next_histories, &config)
        .expect("deteriorated round");
    let deteriorated_decision = &deteriorated.decisions[0];
    let expected_deteriorated_trust = config.temporal.rho * first_decision.trust
        + (1.0 - config.temporal.rho) * (1.0 - deteriorated_decision.anomaly_score)
        - config.temporal.worsening_penalty * deteriorated_decision.anomaly_innovation;
    assert_close(deteriorated_decision.trust, expected_deteriorated_trust);
    assert!(deteriorated_decision.anomaly_innovation > 0.0);

    let recovered =
        score_round(&benign, &deteriorated.next_histories, &config).expect("first recovery round");
    let recovered_decision = &recovered.decisions[0];
    let expected_recovered_trust = config.temporal.rho * deteriorated_decision.trust
        + (1.0 - config.temporal.rho) * (1.0 - recovered_decision.anomaly_score)
        + config.temporal.recovery_bonus * (-recovered_decision.anomaly_innovation);
    assert_close(recovered_decision.trust, expected_recovered_trust);
    assert!(recovered_decision.anomaly_innovation < 0.0);

    let deterioration = first_decision.trust - deteriorated_decision.trust;
    let one_step_recovery = recovered_decision.trust - deteriorated_decision.trust;
    assert!(deterioration > one_step_recovery);
    assert!(recovered_decision.trust < first_decision.trust);
}

#[test]
fn fallback_keeps_lowest_soft_anomaly_but_never_a_hard_rejection() {
    let mut config = validation_only_config();
    config.scoring.reject_threshold = 0.4;
    config.scoring.min_rounds_before_soft_reject = 1;
    let mut hard_rejected = validation_evidence("hard", -1.0);
    hard_rejected.fingerprint.finite_ratio = 0.5;
    let evidence = [
        hard_rejected,
        validation_evidence("lower", std::f64::consts::LN_2),
        validation_evidence("higher", 2.0 * std::f64::consts::LN_2),
    ];
    let prior = ClientHistory {
        trust: 0.6,
        last_anomaly: 0.2,
        anomaly_ema: 0.2,
        rounds_seen: 1,
    };
    let histories = evidence
        .iter()
        .map(|item| (item.client_id.clone(), prior.clone()))
        .collect::<BTreeMap<_, _>>();

    let outcome = score_round(&evidence, &histories, &config).expect("fallback round");
    let accepted = outcome
        .decisions
        .iter()
        .filter(|decision| decision.accepted)
        .collect::<Vec<_>>();

    assert!(outcome.used_fallback);
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0].client_id, "lower");
    assert_eq!(accepted[0].normalized_weight, 1.0);
    assert!(
        accepted[0]
            .reason_codes
            .iter()
            .any(|reason| reason == "fallback_keep_best")
    );
    let hard_decision = outcome
        .decisions
        .iter()
        .find(|decision| decision.client_id == "hard")
        .expect("hard-gated decision");
    assert!(!hard_decision.accepted);
    assert!(
        hard_decision
            .reason_codes
            .iter()
            .any(|reason| reason == "non_finite_update")
    );
    assert_eq!(outcome.next_histories.get("hard"), Some(&prior));

    config.weighting.fallback_keep_best = false;
    assert_eq!(
        score_round(&evidence, &histories, &config),
        Err(TdawError::NoAcceptedUpdates)
    );
}
