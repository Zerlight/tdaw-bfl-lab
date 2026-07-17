use std::collections::BTreeMap;

use tdaw_core::{
    ClientEvidence, ClientHistory, ClientUpdate, TdawConfig, TdawError, aggregate_weighted,
    compute_fingerprint, coordinate_median, score_round, trimmed_mean,
};

fn evidence(
    client_id: &str,
    update: &[f64],
    reference: Option<&[f64]>,
    previous: Option<&tdaw_core::Fingerprint>,
    validation_loss_delta: Option<f64>,
) -> ClientEvidence {
    ClientEvidence {
        client_id: client_id.to_owned(),
        sample_count: 100,
        fingerprint: compute_fingerprint(
            update,
            reference,
            previous,
            validation_loss_delta,
            1.0e-12,
        )
        .expect("fingerprint"),
    }
}

fn accepted_decision(client_id: &str, normalized_weight: f64) -> tdaw_core::WeightDecision {
    tdaw_core::WeightDecision {
        client_id: client_id.to_owned(),
        sample_count: 1,
        component_scores: Default::default(),
        anomaly_score: 0.0,
        anomaly_innovation: 0.0,
        trust: 1.0,
        accepted: true,
        reason_codes: vec![],
        raw_weight: normalized_weight,
        normalized_weight,
    }
}

#[test]
fn fingerprint_reports_direction_and_sign() {
    let fingerprint = compute_fingerprint(
        &[1.0, 2.0, -3.0],
        Some(&[1.0, 1.0, -1.0]),
        None,
        Some(-0.1),
        1.0e-12,
    )
    .expect("fingerprint");
    assert_eq!(fingerprint.finite_ratio, 1.0);
    assert!(fingerprint.cosine_to_reference.expect("cosine") > 0.9);
    assert_eq!(fingerprint.sign_agreement, Some(1.0));
}

#[test]
fn all_honest_updates_are_accepted_and_normalized() {
    let reference = [1.0, 1.0, 1.0];
    let items = vec![
        evidence(
            "honest-a",
            &[1.0, 1.0, 0.9],
            Some(&reference),
            None,
            Some(-0.1),
        ),
        evidence(
            "honest-b",
            &[0.9, 1.0, 1.0],
            Some(&reference),
            None,
            Some(-0.1),
        ),
        evidence(
            "honest-c",
            &[1.0, 0.9, 1.0],
            Some(&reference),
            None,
            Some(-0.1),
        ),
    ];

    let config = TdawConfig::default();
    let outcome = score_round(&items, &BTreeMap::new(), &config).expect("round");
    let repeated = score_round(&items, &BTreeMap::new(), &config).expect("repeated round");
    let total_weight: f64 = outcome
        .decisions
        .iter()
        .map(|decision| decision.normalized_weight)
        .sum();

    assert_eq!(outcome, repeated);
    assert!(!outcome.used_fallback);
    assert!(outcome.decisions.iter().all(|decision| {
        decision.accepted
            && decision.reason_codes.is_empty()
            && decision.normalized_weight > 0.0
            && decision.normalized_weight <= config.weighting.max_weight
    }));
    assert!((total_weight - 1.0).abs() < 1.0e-12);
}

#[test]
fn non_finite_values_are_exposed_for_hard_rejection() {
    let bad = compute_fingerprint(&[f64::NAN, 1.0], Some(&[1.0, 1.0]), None, None, 1.0e-12)
        .expect("fingerprint");
    assert_eq!(bad.finite_ratio, 0.5);

    let good = compute_fingerprint(&[1.0, 1.0], Some(&[1.0, 1.0]), None, None, 1.0e-12)
        .expect("fingerprint");
    let outcome = score_round(
        &[
            ClientEvidence {
                client_id: "bad".to_owned(),
                sample_count: 1,
                fingerprint: bad,
            },
            ClientEvidence {
                client_id: "good".to_owned(),
                sample_count: 1,
                fingerprint: good,
            },
        ],
        &BTreeMap::new(),
        &TdawConfig::default(),
    )
    .expect("round");
    let bad_decision = outcome
        .decisions
        .iter()
        .find(|decision| decision.client_id == "bad")
        .expect("bad decision");
    assert!(!bad_decision.accepted);
    assert!(
        bad_decision
            .reason_codes
            .contains(&"non_finite_update".to_owned())
    );
}

#[test]
fn hard_rejected_updates_do_not_affect_scoring_or_history() {
    let reference = [1.0, 1.0];
    let honest = vec![
        evidence("honest-a", &[1.0, 1.0], Some(&reference), None, None),
        evidence("honest-b", &[2.0, 2.0], Some(&reference), None, None),
    ];
    let bad_history = ClientHistory {
        trust: 0.4,
        last_anomaly: 0.3,
        anomaly_ema: 0.2,
        rounds_seen: 3,
    };
    let histories = BTreeMap::from([("bad".to_owned(), bad_history.clone())]);
    let mut config = TdawConfig::default();
    config.scoring.norm_z_soft = 0.0;
    config.scoring.direction_weight = 0.0;
    config.scoring.sign_weight = 0.0;
    config.scoring.temporal_weight = 0.0;
    config.scoring.validation_weight = 0.0;

    let honest_only = score_round(&honest, &histories, &config).expect("honest round");
    let mut with_bad = honest.clone();
    with_bad.push(evidence(
        "bad",
        &[f64::NAN, 100.0],
        Some(&reference),
        None,
        None,
    ));
    let with_rejection = score_round(&with_bad, &histories, &config).expect("mixed round");

    for client_id in ["honest-a", "honest-b"] {
        let expected = honest_only
            .decisions
            .iter()
            .find(|decision| decision.client_id == client_id)
            .expect("honest-only decision");
        let actual = with_rejection
            .decisions
            .iter()
            .find(|decision| decision.client_id == client_id)
            .expect("mixed-round decision");
        assert_eq!(actual, expected);
    }

    let rejected = with_rejection
        .decisions
        .iter()
        .find(|decision| decision.client_id == "bad")
        .expect("rejected decision");
    assert!(!rejected.accepted);
    assert_eq!(rejected.component_scores, Default::default());
    assert_eq!(rejected.anomaly_score, 1.0);
    assert_eq!(rejected.anomaly_innovation, 0.0);
    assert_eq!(rejected.trust, bad_history.trust);
    assert_eq!(rejected.raw_weight, 0.0);
    assert_eq!(rejected.normalized_weight, 0.0);
    assert_eq!(with_rejection.next_histories.get("bad"), Some(&bad_history));

    let error = score_round(&with_bad[2..], &histories, &config)
        .expect_err("hard rejection must not be revived by fallback");
    assert_eq!(error, TdawError::NoAcceptedUpdates);
}

#[test]
fn dimension_mismatches_return_typed_errors() {
    let fingerprint_error = compute_fingerprint(&[1.0, 2.0], Some(&[1.0]), None, None, 1.0e-12)
        .expect_err("reference dimension mismatch");
    assert_eq!(
        fingerprint_error,
        TdawError::DimensionMismatch {
            expected: 2,
            actual: 1,
        }
    );

    let updates = vec![
        ClientUpdate {
            client_id: "a".to_owned(),
            values: vec![1.0, 2.0],
        },
        ClientUpdate {
            client_id: "b".to_owned(),
            values: vec![1.0],
        },
    ];
    let decisions = vec![accepted_decision("a", 0.5), accepted_decision("b", 0.5)];
    let aggregate_error = aggregate_weighted(&updates, &decisions, &Default::default())
        .expect_err("update dimension mismatch");
    assert_eq!(
        aggregate_error,
        TdawError::DimensionMismatch {
            expected: 2,
            actual: 1,
        }
    );
}

#[test]
fn sign_flip_receives_less_weight_than_honest_updates() {
    let reference = [1.0, 1.0, 1.0, 1.0];
    let items = vec![
        evidence(
            "honest-a",
            &[1.0, 1.1, 0.9, 1.0],
            Some(&reference),
            None,
            Some(-0.1),
        ),
        evidence(
            "honest-b",
            &[0.9, 1.0, 1.1, 1.0],
            Some(&reference),
            None,
            Some(-0.1),
        ),
        evidence(
            "attacker",
            &[-5.0, -5.0, -5.0, -5.0],
            Some(&reference),
            None,
            Some(1.0),
        ),
    ];
    let histories = BTreeMap::from([
        (
            "honest-a".to_owned(),
            ClientHistory {
                rounds_seen: 2,
                ..ClientHistory::default()
            },
        ),
        (
            "honest-b".to_owned(),
            ClientHistory {
                rounds_seen: 2,
                ..ClientHistory::default()
            },
        ),
        (
            "attacker".to_owned(),
            ClientHistory {
                rounds_seen: 2,
                ..ClientHistory::default()
            },
        ),
    ]);
    let outcome = score_round(&items, &histories, &TdawConfig::default()).expect("round");
    let attacker = outcome
        .decisions
        .iter()
        .find(|decision| decision.client_id == "attacker")
        .expect("attacker");
    let honest = outcome
        .decisions
        .iter()
        .filter(|decision| decision.client_id.starts_with("honest"))
        .collect::<Vec<_>>();
    assert_eq!(honest.len(), 2);
    assert!(
        honest
            .iter()
            .all(|decision| decision.normalized_weight > attacker.normalized_weight)
    );
    assert!(attacker.anomaly_score > 0.5);
}

#[test]
fn temporal_penalties_require_asymmetry_unless_disabled() {
    let mut config = TdawConfig::default();
    config.temporal.worsening_penalty = config.temporal.recovery_bonus;
    let item = evidence("client", &[1.0], Some(&[1.0]), None, None);

    let error = score_round(std::slice::from_ref(&item), &BTreeMap::new(), &config)
        .expect_err("symmetric temporal penalties must be rejected");

    assert_eq!(
        error,
        TdawError::InvalidConfig(
            "temporal.worsening_penalty must exceed temporal.recovery_bonus".to_owned()
        )
    );

    config.temporal.worsening_penalty = 0.0;
    config.temporal.recovery_bonus = 0.0;
    score_round(std::slice::from_ref(&item), &BTreeMap::new(), &config)
        .expect("zero penalties explicitly disable innovation");

    config = TdawConfig::default();
    config.temporal.worsening_penalty = f64::NAN;
    let error = score_round(std::slice::from_ref(&item), &BTreeMap::new(), &config)
        .expect_err("non-finite temporal penalties must be rejected");
    assert_eq!(
        error,
        TdawError::InvalidConfig("temporal penalties must be finite and non-negative".to_owned())
    );

    config = TdawConfig::default();
    config.temporal.initial_trust = 1.1;
    let error = score_round(std::slice::from_ref(&item), &BTreeMap::new(), &config)
        .expect_err("out-of-range initial trust must be rejected");
    assert_eq!(
        error,
        TdawError::InvalidConfig("temporal.initial_trust must be in [0, 1]".to_owned())
    );
}

#[test]
fn temporal_deterioration_is_fast_and_recovery_is_gradual() {
    let reference = [1.0, 1.0, 1.0];
    let first = vec![
        evidence(
            "target",
            &[1.0, 1.0, 1.0],
            Some(&reference),
            None,
            Some(-0.05),
        ),
        evidence(
            "peer",
            &[1.1, 0.9, 1.0],
            Some(&reference),
            None,
            Some(-0.05),
        ),
    ];
    let first_outcome =
        score_round(&first, &BTreeMap::new(), &TdawConfig::default()).expect("first round");
    let target_first = first_outcome
        .decisions
        .iter()
        .find(|decision| decision.client_id == "target")
        .expect("target");

    let previous_fingerprint = &first[0].fingerprint;
    let second = vec![
        evidence(
            "target",
            &[-4.0, -4.0, -4.0],
            Some(&reference),
            Some(previous_fingerprint),
            Some(0.8),
        ),
        evidence(
            "peer",
            &[1.0, 1.0, 1.0],
            Some(&reference),
            Some(&first[1].fingerprint),
            Some(-0.05),
        ),
    ];
    let second_outcome = score_round(
        &second,
        &first_outcome.next_histories,
        &TdawConfig::default(),
    )
    .expect("second round");
    let target_second = second_outcome
        .decisions
        .iter()
        .find(|decision| decision.client_id == "target")
        .expect("target");
    assert!(target_second.anomaly_innovation > 0.0);
    assert!(target_second.trust < target_first.trust);

    let third = vec![
        evidence(
            "target",
            &[1.0, 1.0, 1.0],
            Some(&reference),
            Some(&second[0].fingerprint),
            Some(-0.05),
        ),
        evidence(
            "peer",
            &[1.0, 1.0, 1.0],
            Some(&reference),
            Some(&second[1].fingerprint),
            Some(-0.05),
        ),
    ];
    let third_outcome = score_round(
        &third,
        &second_outcome.next_histories,
        &TdawConfig::default(),
    )
    .expect("third round");
    let target_third = third_outcome
        .decisions
        .iter()
        .find(|decision| decision.client_id == "target")
        .expect("target");
    assert!(target_third.anomaly_innovation < 0.0);
    assert!(target_third.trust > target_second.trust);
    assert!(target_third.trust < target_first.trust);
}

#[test]
fn all_soft_rejections_keep_the_lowest_anomaly_client() {
    let reference = [1.0, 1.0];
    let items = vec![
        evidence(
            "higher-anomaly",
            &[-5.0, -5.0],
            Some(&reference),
            None,
            Some(1.0),
        ),
        evidence(
            "lower-anomaly",
            &[-1.0, -1.0],
            Some(&reference),
            None,
            Some(0.1),
        ),
    ];
    let histories = items
        .iter()
        .map(|item| {
            (
                item.client_id.clone(),
                ClientHistory {
                    rounds_seen: 1,
                    ..ClientHistory::default()
                },
            )
        })
        .collect();
    let mut config = TdawConfig::default();
    config.scoring.reject_threshold = 0.2;

    let outcome = score_round(&items, &histories, &config).expect("fallback round");
    let accepted = outcome
        .decisions
        .iter()
        .filter(|decision| decision.accepted)
        .collect::<Vec<_>>();
    let lower_anomaly = outcome
        .decisions
        .iter()
        .find(|decision| decision.client_id == "lower-anomaly")
        .expect("lower-anomaly decision");
    let higher_anomaly = outcome
        .decisions
        .iter()
        .find(|decision| decision.client_id == "higher-anomaly")
        .expect("higher-anomaly decision");

    assert!(outcome.used_fallback);
    assert!(lower_anomaly.anomaly_score < higher_anomaly.anomaly_score);
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0].client_id, "lower-anomaly");
    assert_eq!(accepted[0].normalized_weight, 1.0);
    assert!(
        accepted[0]
            .reason_codes
            .contains(&"fallback_keep_best".to_owned())
    );
}

#[test]
fn weighted_aggregate_clips_extreme_update() {
    let updates = vec![
        ClientUpdate {
            client_id: "a".to_owned(),
            values: vec![1.0, 1.0],
        },
        ClientUpdate {
            client_id: "b".to_owned(),
            values: vec![1.1, 0.9],
        },
        ClientUpdate {
            client_id: "c".to_owned(),
            values: vec![0.9, 1.1],
        },
        ClientUpdate {
            client_id: "extreme".to_owned(),
            values: vec![100.0, 100.0],
        },
    ];
    let decisions = ["a", "b", "c", "extreme"]
        .into_iter()
        .map(|client_id| accepted_decision(client_id, 0.25))
        .collect::<Vec<_>>();
    let result = aggregate_weighted(&updates, &decisions, &Default::default()).expect("aggregate");
    assert!(result.aggregate.iter().all(|value| *value < 2.0));
    assert_eq!(result.clipped_client_ids, vec!["extreme".to_owned()]);
    assert_eq!(result.accepted_client_count, 4);
    assert!((2.0..3.0).contains(&result.clipping_radius));
}

#[test]
fn robust_coordinate_baselines_remove_extremes() {
    let updates = vec![
        ClientUpdate {
            client_id: "a".into(),
            values: vec![1.0, 10.0],
        },
        ClientUpdate {
            client_id: "b".into(),
            values: vec![2.0, 11.0],
        },
        ClientUpdate {
            client_id: "c".into(),
            values: vec![3.0, 12.0],
        },
        ClientUpdate {
            client_id: "d".into(),
            values: vec![100.0, -100.0],
        },
        ClientUpdate {
            client_id: "e".into(),
            values: vec![4.0, 13.0],
        },
    ];
    assert_eq!(
        coordinate_median(&updates).expect("median"),
        vec![3.0, 11.0]
    );
    assert_eq!(
        trimmed_mean(&updates, 0.2).expect("trimmed"),
        vec![3.0, 11.0]
    );
}
