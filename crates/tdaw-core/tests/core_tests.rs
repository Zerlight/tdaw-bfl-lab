use std::collections::BTreeMap;

use tdaw_core::{
    ClientEvidence, ClientHistory, ClientUpdate, TdawConfig, aggregate_weighted,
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
    let honest_weight: f64 = outcome
        .decisions
        .iter()
        .filter(|decision| decision.client_id.starts_with("honest"))
        .map(|decision| decision.normalized_weight)
        .sum();
    let attacker = outcome
        .decisions
        .iter()
        .find(|decision| decision.client_id == "attacker")
        .expect("attacker");
    assert!(honest_weight > attacker.normalized_weight);
    assert!(attacker.anomaly_score > 0.5);
}

#[test]
fn temporal_deterioration_reduces_trust() {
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
        .map(|client_id| tdaw_core::WeightDecision {
            client_id: client_id.to_owned(),
            sample_count: 1,
            component_scores: Default::default(),
            anomaly_score: 0.0,
            anomaly_innovation: 0.0,
            trust: 1.0,
            accepted: true,
            reason_codes: vec![],
            raw_weight: 1.0,
            normalized_weight: 0.25,
        })
        .collect::<Vec<_>>();
    let result = aggregate_weighted(&updates, &decisions, &Default::default()).expect("aggregate");
    assert!(result.aggregate[0] < 100.0);
    assert!(result.clipped_client_ids.contains(&"extreme".to_owned()));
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
