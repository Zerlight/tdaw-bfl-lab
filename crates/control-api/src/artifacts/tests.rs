use super::*;
use serde_json::json;
use std::io::Write;

struct TestRun {
    root: PathBuf,
    run: PathBuf,
}

impl TestRun {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("tdaw-artifacts-{}", uuid::Uuid::new_v4()));
        let run = root.join("run");
        fs::create_dir_all(&run).expect("create isolated artifact test directory");
        Self { root, run }
    }

    fn artifacts(&self) -> RunArtifacts {
        RunArtifacts::open(&self.root, &self.run).expect("open test run")
    }

    fn live_artifacts(&self) -> RunArtifacts {
        RunArtifacts::open_live(&self.root, &self.run).expect("open live test run")
    }

    fn write_events(&self, events: &[Value]) {
        let mut file = File::create(self.run.join(EVENTS_ARTIFACT)).expect("create events");
        for event in events {
            writeln!(
                file,
                "{}",
                serde_json::to_string(event).expect("serialize event")
            )
            .expect("write event");
        }
    }
}

impl Drop for TestRun {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).expect("remove isolated artifact test directory");
    }
}

fn event(event_type: &str, round: Option<u32>, payload: Value) -> Value {
    event_at(event_type, round, "2026-07-18T01:02:03Z", payload)
}

fn event_at(event_type: &str, round: Option<u32>, timestamp: &str, payload: Value) -> Value {
    json!({
        "schema_version": EVENT_SCHEMA_VERSION,
        "event_id": "52f962b4-196f-4d7f-b9ce-fccf60c46b43",
        "run_id": "b0dbfb68-7b4a-4bd8-96a3-94b4b874e036",
        "timestamp_utc": timestamp,
        "event_type": event_type,
        "round": round,
        "payload": payload,
    })
}

fn round_started(round: u32, client_ids: &[&str], timestamp: &str) -> Value {
    event_at(
        "round_started",
        Some(round),
        timestamp,
        json!({
            "selected_client_ids": client_ids,
            "global_model_checksum": "a".repeat(64),
            "learning_rate": 0.01,
            "local_epochs": 1,
        }),
    )
}

fn aggregate_only_round_started(round: u32, count: usize, timestamp: &str) -> Value {
    event_at(
        "round_started",
        Some(round),
        timestamp,
        json!({
            "observability": "aggregate_only",
            "selected_client_count": count,
            "global_model_checksum": "a".repeat(64),
            "learning_rate": 0.01,
            "local_epochs": 1,
        }),
    )
}

fn detector() -> Value {
    json!({
        "available": true,
        "reason": null,
        "low_weight_threshold": 0.01,
        "malicious_support": 1,
        "honest_support": 4,
        "honest_rejection_rate": 0.0,
        "accepted_count": 5,
        "tpr": 1.0,
        "fpr": 0.0,
        "precision": 1.0,
        "f1": 1.0,
        "malicious_weight_mass": 0.0,
        "weight_entropy": 1.2,
    })
}

fn timing() -> Value {
    json!({
        "model_training": 10.0,
        "attack_injection": 1.0,
        "server_validation": 2.0,
        "aggregation_wall": 3.0,
        "test_evaluation": 4.0,
        "round_wall": 20.0,
        "python_array_conversion": 0.1,
        "baseline_aggregation": 2.0,
        "baseline_total_wall": 3.0,
    })
}

fn aggregated(round: u32) -> Value {
    event(
        "round_aggregated",
        Some(round),
        json!({
            "aggregation_method": "fedavg",
            "aggregation_variant": null,
            "aggregation_backend": "numpy",
            "accepted_count": 5,
            "rejected_count": 0,
            "used_fallback": false,
            "detector": detector(),
            "diagnostics": {},
            "oracle_honest_mean_distance": 0.25,
            "timing_ms": timing(),
            "approximate_communication_bytes": 1000,
        }),
    )
}

fn secagg_aggregated(round: u32) -> Value {
    event(
        "round_aggregated",
        Some(round),
        json!({
            "aggregation_method": "fedavg",
            "aggregation_variant": null,
            "aggregation_backend": "flower_secaggplus",
            "observability": "aggregate_only",
            "timing_ms": {
                "aggregation_wall": 11.0,
                "test_evaluation": 4.0,
                "round_wall": 18.0,
                "secaggplus_setup": 1.0,
                "secaggplus_share_keys": 2.0,
                "secaggplus_collect_masked_vectors": 5.0,
                "secaggplus_unmask": 3.0,
                "secaggplus_protocol": 11.0
            },
            "approximate_communication_bytes": 1000,
            "secure_aggregation": {
                "protocol": "SecAgg+",
                "workflow": "SecAggPlusWorkflow",
                "num_shares": 5,
                "threshold": 3,
                "sampled_client_count": 5,
                "contributing_client_count": 4,
                "dropout_count": 1,
                "communication": {
                    "measurement": "flower_record_count_bytes",
                    "transport_framing_included": false,
                    "baseline_model_payload_bytes": 1000,
                    "protocol_payload_bytes_sent": 1600,
                    "protocol_payload_bytes_received": 2400,
                    "protocol_payload_bytes_total": 4000,
                    "payload_overhead_bytes": 3000,
                    "payload_overhead_ratio": 3.0
                }
            }
        }),
    )
}

fn test_evaluation(round: u32, accuracy: f64) -> Value {
    event(
        "evaluation",
        Some(round),
        json!({
            "split": "test",
            "loss": 0.5,
            "accuracy": accuracy,
            "examples": 100,
            "duration_ms": 4.0,
        }),
    )
}

fn client_payload_with_node_timing() -> Value {
    json!({
        "client_id": "client-00",
        "sample_count": 50,
        "is_malicious_ground_truth": false,
        "is_configured_malicious_client": false,
        "attack_type_ground_truth": "none",
        "accepted": true,
        "reason_codes": [],
        "component_scores": {
            "norm": 0.0,
            "direction": 0.0,
            "sign": 0.0,
            "temporal": 0.0,
            "validation": 0.0,
        },
        "anomaly_score": 0.0,
        "anomaly_innovation": 0.0,
        "trust": 1.0,
        "weight": 1.0,
        "weight_is_defined": true,
        "fingerprint": null,
        "node_timing": {
            "source": "client_reported",
            "phases_ms": {
                "startup": 1.0,
                "training": 5.0,
                "attack_injection": 0.5,
                "serialization": 0.5,
                "total": 7.5,
            },
        },
        "training": {"must_not_reach_api": 1.0},
    })
}

#[test]
fn joins_complete_metrics_and_applies_after_round() {
    let test_run = TestRun::new();
    test_run.write_events(&[
        aggregated(1),
        test_evaluation(1, 0.8),
        aggregated(2),
        test_evaluation(2, 0.9),
        aggregated(3),
    ]);

    let metrics = test_run.artifacts().metrics(1).expect("query metrics");

    assert_eq!(metrics.len(), 1);
    assert_eq!(metrics[0].round, 2);
    assert_eq!(metrics[0].test_accuracy, 0.9);
    assert_eq!(metrics[0].aggregation_method, AggregationMethod::Fedavg);
    assert!(
        metrics[0]
            .timing_ms
            .flower_round_through_aggregation
            .is_none()
    );
    assert!(metrics[0].timing_ms.flower_client_total_max.is_none());
    assert!(
        metrics[0]
            .timing_ms
            .flower_transport_and_scheduling_residual
            .is_none()
    );
}

#[test]
fn projects_optional_flower_round_timing_fields() {
    let test_run = TestRun::new();
    let mut aggregate = aggregated(1);
    aggregate["payload"]["timing_ms"]["flower_round_through_aggregation"] = json!(19.0);
    aggregate["payload"]["timing_ms"]["flower_client_total_max"] = json!(12.0);
    aggregate["payload"]["timing_ms"]["flower_transport_and_scheduling_residual"] = json!(4.0);
    test_run.write_events(&[aggregate, test_evaluation(1, 0.8)]);

    let metrics = test_run.artifacts().metrics(0).expect("query metrics");
    let timing = &metrics[0].timing_ms;

    assert_eq!(timing.flower_round_through_aggregation, Some(19.0));
    assert_eq!(timing.flower_client_total_max, Some(12.0));
    assert_eq!(timing.flower_transport_and_scheduling_residual, Some(4.0));
}

#[test]
fn aggregate_only_metrics_omit_client_evidence_and_expose_protocol_cost() {
    let test_run = TestRun::new();
    test_run.write_events(&[secagg_aggregated(1), test_evaluation(1, 0.8)]);

    let metrics = test_run.artifacts().metrics(0).expect("query metrics");

    assert_eq!(metrics.len(), 1);
    assert_eq!(
        metrics[0].aggregation_backend,
        AggregationBackend::FlowerSecaggplus
    );
    assert_eq!(
        metrics[0].observability,
        Some(AggregationObservability::AggregateOnly)
    );
    assert!(metrics[0].detector.is_none());
    assert!(metrics[0].oracle_honest_mean_distance.is_none());
    let secure = metrics[0]
        .secure_aggregation
        .as_ref()
        .expect("secure aggregation metrics");
    assert_eq!(secure.contributing_client_count, 4);
    assert_eq!(secure.communication.payload_overhead_bytes, 3000);
}

#[test]
fn aggregate_only_event_rejects_fabricated_detector_evidence() {
    let test_run = TestRun::new();
    let mut aggregate = secagg_aggregated(1);
    aggregate["payload"]["detector"] = detector();
    test_run.write_events(&[aggregate, test_evaluation(1, 0.8)]);

    let error = test_run
        .artifacts()
        .metrics(0)
        .expect_err("aggregate-only detector evidence must violate the event contract");

    assert!(matches!(
        error,
        ArtifactError::InvalidData {
            artifact: EVENTS_ARTIFACT,
            line: Some(1),
            context: "validating event schema",
            ..
        }
    ));
}

#[test]
fn aggregate_only_event_rejects_inconsistent_participant_counts() {
    let test_run = TestRun::new();
    let mut aggregate = secagg_aggregated(1);
    aggregate["payload"]["secure_aggregation"]["dropout_count"] = json!(2);
    test_run.write_events(&[aggregate, test_evaluation(1, 0.8)]);

    let error = test_run
        .artifacts()
        .metrics(0)
        .expect_err("dropout count must match sampled and contributing clients");

    assert!(
        error
            .to_string()
            .contains("dropout_count must equal sampled_client_count")
    );
}

#[test]
fn aggregate_only_event_rejects_inconsistent_communication_arithmetic() {
    let invalid_cases = [
        (
            "/payload/secure_aggregation/communication/protocol_payload_bytes_total",
            json!(4001),
            "protocol_payload_bytes_total must equal sent + received",
        ),
        (
            "/payload/secure_aggregation/communication/baseline_model_payload_bytes",
            json!(999),
            "baseline_model_payload_bytes must equal approximate_communication_bytes",
        ),
        (
            "/payload/secure_aggregation/communication/payload_overhead_bytes",
            json!(2999),
            "payload_overhead_bytes must equal protocol total - baseline",
        ),
        (
            "/payload/secure_aggregation/communication/payload_overhead_ratio",
            json!(2.9),
            "payload_overhead_ratio must equal payload overhead / baseline",
        ),
    ];

    for (pointer, replacement, expected_message) in invalid_cases {
        let test_run = TestRun::new();
        let mut aggregate = secagg_aggregated(1);
        *aggregate
            .pointer_mut(pointer)
            .expect("test pointer must address a communication field") = replacement;
        test_run.write_events(&[aggregate, test_evaluation(1, 0.8)]);

        let error = test_run
            .artifacts()
            .metrics(0)
            .expect_err("inconsistent communication arithmetic must be rejected");
        assert!(
            error.to_string().contains(expected_message),
            "unexpected error for {pointer}: {error}"
        );
    }
}

#[test]
fn malformed_event_reports_file_line_column_and_context() {
    let test_run = TestRun::new();
    let mut file = File::create(test_run.run.join(EVENTS_ARTIFACT)).expect("create events");
    writeln!(file, "{}", aggregated(1)).expect("write first event");
    writeln!(file, "{{\"schema_version\":").expect("write malformed event");

    let error = test_run
        .artifacts()
        .metrics(0)
        .expect_err("reject malformed event");
    let message = error.to_string();
    assert_eq!(error.kind(), ArtifactErrorKind::InvalidData);
    assert!(message.contains("events.jsonl line 2, column"));
    assert!(message.contains("decoding event envelope"));
}

#[test]
fn active_snapshot_withholds_an_incomplete_jsonl_tail() {
    let test_run = TestRun::new();
    let mut file = File::create(test_run.run.join(EVENTS_ARTIFACT)).expect("create events");
    writeln!(file, "{}", aggregated(1)).expect("write aggregation event");
    writeln!(file, "{}", test_evaluation(1, 0.8)).expect("write evaluation event");
    write!(file, "{{\"schema_version\":").expect("write incomplete event tail");
    file.flush().expect("flush incomplete event tail");

    let metrics = test_run
        .live_artifacts()
        .metrics(0)
        .expect("active snapshot should withhold the incomplete tail");
    assert_eq!(metrics.len(), 1);
    assert_eq!(metrics[0].round, 1);

    let error = test_run
        .artifacts()
        .metrics(0)
        .expect_err("a terminal snapshot must reject the same malformed tail");
    assert_eq!(error.kind(), ArtifactErrorKind::InvalidData);
    assert!(error.to_string().contains("events.jsonl line 3"));

    writeln!(file).expect("commit malformed event tail");
    file.flush().expect("flush committed malformed event tail");
    let live_error = test_run
        .live_artifacts()
        .metrics(0)
        .expect_err("a committed malformed tail must fail even while the run is active");
    assert_eq!(live_error.kind(), ArtifactErrorKind::InvalidData);
}

#[test]
fn update_revision_advances_only_for_committed_event_records() {
    let test_run = TestRun::new();
    let mut file = File::create(test_run.run.join(EVENTS_ARTIFACT)).expect("create events");
    writeln!(
        file,
        "{}",
        round_started(1, &["client-00"], "2026-07-18T01:02:03Z")
    )
    .expect("write committed event");
    file.flush().expect("flush committed event");
    let committed = test_run
        .live_artifacts()
        .revision()
        .expect("read committed revision");

    write!(file, "{}", "{".repeat(EVENT_TAIL_SCAN_CHUNK_BYTES + 17))
        .expect("write incomplete tail spanning scan chunks");
    file.flush().expect("flush incomplete tail");
    let incomplete = test_run
        .live_artifacts()
        .revision()
        .expect("read revision with incomplete tail");
    assert_eq!(committed, incomplete);

    writeln!(file).expect("commit tail");
    file.flush().expect("flush committed tail");
    let newly_committed = test_run
        .live_artifacts()
        .revision()
        .expect("read newly committed revision");
    assert_ne!(committed, newly_committed);
}

#[test]
fn live_round_projects_latest_started_round_and_reported_nodes() {
    let test_run = TestRun::new();
    let mut decision = event_at(
        "client_decision",
        Some(2),
        "2026-07-18T01:03:02Z",
        client_payload_with_node_timing(),
    );
    decision["event_id"] = json!("f9875957-b98e-449d-a78f-15d9ca60f482");
    test_run.write_events(&[
        round_started(1, &["client-00", "client-01"], "2026-07-18T01:02:03Z"),
        aggregated(1),
        test_evaluation(1, 0.8),
        round_started(2, &["client-00", "client-01"], "2026-07-18T01:03:00Z"),
        decision,
    ]);

    let round = test_run
        .live_artifacts()
        .live_round(true)
        .expect("project live round")
        .expect("latest started round");

    assert_eq!(round.round, 2);
    assert_eq!(round.selected_client_count, 2);
    assert_eq!(
        round.selected_client_ids,
        Some(vec!["client-00".to_owned(), "client-01".to_owned()])
    );
    assert_eq!(round.client_observations.len(), 1);
    assert_eq!(
        round.client_observations["client-00"].decision.node_timing,
        Some(NodeTiming {
            source: NodeTimingSource::ClientReported,
            phases_ms: NodeTimingPhases {
                startup: 1.0,
                training: 5.0,
                attack_injection: 0.5,
                serialization: 0.5,
                total: 7.5,
            },
        })
    );
    assert!(round.aggregated_at_utc.is_none());
    assert!(round.test_evaluated_at_utc.is_none());
    assert_eq!(
        round.updated_at_utc.to_rfc3339(),
        "2026-07-18T01:03:02+00:00"
    );
}

#[test]
fn live_round_keeps_aggregate_only_identity_private() {
    let test_run = TestRun::new();
    test_run.write_events(&[
        aggregate_only_round_started(3, 5, "2026-07-18T01:04:00Z"),
        event_at(
            "client_decision",
            Some(3),
            "2026-07-18T01:04:01Z",
            client_payload_with_node_timing(),
        ),
    ]);

    let round = test_run
        .live_artifacts()
        .live_round(false)
        .expect("project aggregate-only live round")
        .expect("started round");

    assert_eq!(round.round, 3);
    assert_eq!(round.selected_client_count, 5);
    assert!(round.selected_client_ids.is_none());
    assert!(round.client_observations.is_empty());
}

#[test]
fn live_round_rejects_non_logical_selected_client_ids() {
    let test_run = TestRun::new();
    test_run.write_events(&[round_started(
        1,
        &["client-00", "supernode-01"],
        "2026-07-18T01:02:03Z",
    )]);

    let error = test_run
        .live_artifacts()
        .live_round(true)
        .expect_err("live projection must reject transport identities");
    assert_eq!(error.kind(), ArtifactErrorKind::InvalidData);
    assert!(
        error
            .to_string()
            .contains("client- followed by at least two digits")
    );
}

#[test]
fn active_snapshot_withholds_a_partial_utf8_tail() {
    let test_run = TestRun::new();
    let mut file = File::create(test_run.run.join(EVENTS_ARTIFACT)).expect("create events");
    writeln!(file, "{}", aggregated(1)).expect("write aggregation event");
    writeln!(file, "{}", test_evaluation(1, 0.8)).expect("write evaluation event");
    file.write_all(b"{\"schema_version\":\"\xf0\x9f")
        .expect("write partial UTF-8 event tail");
    file.flush().expect("flush partial UTF-8 event tail");

    let metrics = test_run
        .live_artifacts()
        .metrics(0)
        .expect("active snapshot should withhold a partial UTF-8 tail");
    assert_eq!(metrics.len(), 1);

    file.write_all(b"\n").expect("commit invalid UTF-8 tail");
    file.flush().expect("flush committed invalid UTF-8 tail");
    let error = test_run
        .live_artifacts()
        .metrics(0)
        .expect_err("a committed invalid UTF-8 record must be rejected");
    assert_eq!(error.kind(), ArtifactErrorKind::InvalidData);
    assert!(error.to_string().contains("events.jsonl line 3"));
    assert!(error.to_string().contains("not valid UTF-8"));
}

#[test]
fn oversized_event_line_is_rejected_without_an_unbounded_read() {
    let test_run = TestRun::new();
    let mut file = File::create(test_run.run.join(EVENTS_ARTIFACT)).expect("create events");
    file.write_all(&vec![b'x'; MAX_EVENT_LINE_BYTES + 1])
        .expect("write oversized line");

    let error = test_run
        .artifacts()
        .metrics(0)
        .expect_err("reject oversized event line");

    assert_eq!(error.kind(), ArtifactErrorKind::InvalidData);
    assert!(error.to_string().contains("event exceeds"));
}

#[test]
fn client_projection_rejects_values_outside_openapi_ranges() {
    let test_run = TestRun::new();
    let mut payload = json!({
        "client_id": "client-00",
        "sample_count": 50,
        "is_malicious_ground_truth": false,
        "is_configured_malicious_client": false,
        "attack_type_ground_truth": "none",
        "accepted": true,
        "reason_codes": [],
        "component_scores": {
            "norm": 2.0,
            "direction": 0.0,
            "sign": 0.0,
            "temporal": 0.0,
            "validation": 0.0,
        },
        "anomaly_score": 0.0,
        "anomaly_innovation": 0.0,
        "trust": 1.0,
        "weight": 1.0,
        "weight_is_defined": true,
        "fingerprint": null,
        "training": {},
    });
    test_run.write_events(&[event("client_decision", Some(1), payload.clone())]);
    let component_error = test_run
        .artifacts()
        .clients(1)
        .expect_err("reject out-of-range component score");
    let component_message = component_error.to_string();
    assert!(component_message.contains("validating event schema"));
    assert!(component_message.contains("/payload/component_scores/norm"));

    payload["component_scores"]["norm"] = json!(0.0);
    payload["fingerprint"] = json!({"finite_ratio": 2.0});
    test_run.write_events(&[event("client_decision", Some(1), payload)]);
    let fingerprint_error = test_run
        .artifacts()
        .clients(1)
        .expect_err("reject out-of-range fingerprint");
    assert!(
        fingerprint_error
            .to_string()
            .contains("fingerprint.finite_ratio")
    );
}

#[test]
fn client_projection_cannot_return_model_updates() {
    let test_run = TestRun::new();
    test_run.write_events(&[event(
        "client_decision",
        Some(2),
        json!({
            "client_id": "client-03",
            "sample_count": 50,
            "is_malicious_ground_truth": true,
            "is_configured_malicious_client": true,
            "attack_type_ground_truth": "sign_flip",
            "accepted": false,
            "reason_codes": ["high_anomaly"],
            "component_scores": {
                "norm": 1.0,
                "direction": 0.9,
                "sign": 0.8,
                "temporal": 0.7,
                "validation": 0.6,
            },
            "anomaly_score": 0.9,
            "anomaly_innovation": 0.4,
            "trust": 0.2,
            "weight": 0.0,
            "weight_is_defined": true,
            "fingerprint": {
                "log_l2_norm": 2.0,
                "model_update": [1.0, 2.0, 3.0],
            },
            "training": {"local_loss": 2.0},
            "model_update": [1.0, 2.0, 3.0],
        }),
    )]);

    let clients = test_run.artifacts().clients(2).expect("query clients");
    let encoded = serde_json::to_value(&clients).expect("serialize response");
    let encoded = encoded.to_string();

    assert_eq!(clients.len(), 1);
    assert_eq!(clients[0].client_id, "client-03");
    assert!(!encoded.contains("model_update"));
    assert!(!encoded.contains("training"));
}

#[test]
fn baseline_client_decision_with_zero_component_scores_decodes() {
    let test_run = TestRun::new();
    test_run.write_events(&[event(
        "client_decision",
        Some(1),
        json!({
            "client_id": "client-00",
            "sample_count": 50,
            "is_malicious_ground_truth": false,
            "is_configured_malicious_client": false,
            "attack_type_ground_truth": "none",
            "accepted": true,
            "reason_codes": [],
            "component_scores": {
                "norm": 0.0,
                "direction": 0.0,
                "sign": 0.0,
                "temporal": 0.0,
                "validation": 0.0,
            },
            "anomaly_score": 0.0,
            "anomaly_innovation": 0.0,
            "trust": 1.0,
            "weight": 1.0,
            "weight_is_defined": true,
            "fingerprint": null,
            "training": {},
        }),
    )]);

    let clients = test_run.artifacts().clients(1).expect("query clients");

    assert_eq!(clients.len(), 1);
    assert_eq!(clients[0].component_scores.norm, 0.0);
    assert_eq!(clients[0].component_scores.direction, 0.0);
    assert_eq!(clients[0].component_scores.sign, 0.0);
    assert_eq!(clients[0].component_scores.temporal, 0.0);
    assert_eq!(clients[0].component_scores.validation, 0.0);
    assert!(clients[0].node_timing.is_none());
}

#[test]
fn client_projection_exposes_only_fixed_node_timing_telemetry() {
    let test_run = TestRun::new();
    test_run.write_events(&[event(
        "client_decision",
        Some(1),
        client_payload_with_node_timing(),
    )]);

    let clients = test_run.artifacts().clients(1).expect("query clients");
    let timing = clients[0]
        .node_timing
        .as_ref()
        .expect("node timing must be projected");
    assert_eq!(timing.source, NodeTimingSource::ClientReported);
    assert_eq!(timing.phases_ms.training, 5.0);
    assert_eq!(timing.phases_ms.total, 7.5);

    let encoded = serde_json::to_value(&clients[0]).expect("serialize projected client");
    assert_eq!(encoded["node_timing"]["phases_ms"]["startup"], 1.0);
    assert!(encoded.get("training").is_none());
}

#[test]
fn client_node_timing_rejects_unknown_phase_fields() {
    let test_run = TestRun::new();
    let mut payload = client_payload_with_node_timing();
    payload["node_timing"]["phases_ms"]["encryption"] = json!(1.0);
    test_run.write_events(&[event("client_decision", Some(1), payload)]);

    let error = test_run
        .artifacts()
        .clients(1)
        .expect_err("unknown timing phases must violate the event contract");

    assert!(error.to_string().contains("validating event schema"));
    assert!(error.to_string().contains("/payload/node_timing/phases_ms"));
}

#[test]
fn client_node_timing_total_must_contain_leaf_phases() {
    let test_run = TestRun::new();
    let mut payload = client_payload_with_node_timing();
    payload["node_timing"]["phases_ms"]["total"] = json!(6.5);
    test_run.write_events(&[event("client_decision", Some(1), payload)]);

    let error = test_run
        .artifacts()
        .clients(1)
        .expect_err("node total must contain all leaf phases");

    assert!(
        error
            .to_string()
            .contains("node_timing.phases_ms.total must contain the four leaf phases")
    );
}

#[test]
fn schema_errors_do_not_echo_artifact_values() {
    let test_run = TestRun::new();
    test_run.write_events(&[event(
        "client_decision",
        Some(1),
        json!({
            "client_id": "client-00",
            "sample_count": 50,
            "is_malicious_ground_truth": false,
            "is_configured_malicious_client": false,
            "attack_type_ground_truth": "none",
            "accepted": true,
            "reason_codes": [],
            "component_scores": ["sensitive-update-value"],
            "anomaly_score": 0.0,
            "anomaly_innovation": 0.0,
            "trust": 0.8,
            "weight": 1.0,
            "weight_is_defined": true,
            "fingerprint": null,
            "training": {},
        }),
    )]);

    let error = test_run
        .artifacts()
        .clients(1)
        .expect_err("reject invalid event schema");
    let message = error.to_string();

    assert!(message.contains("validating event schema"));
    assert!(!message.contains("sensitive-update-value"));
}

#[test]
fn samples_are_explicitly_unavailable_without_bounded_artifact() {
    let test_run = TestRun::new();

    let error = test_run
        .artifacts()
        .samples()
        .expect_err("sample artifact is absent");

    assert_eq!(error.kind(), ArtifactErrorKind::NotFound);
    assert_eq!(error.to_string(), "samples.json is not available");
}

#[test]
fn joins_curated_samples_with_partition_metadata() {
    let test_run = TestRun::new();
    fs::write(
        test_run.run.join(SAMPLES_ARTIFACT),
        serde_json::to_vec(&json!({
            "schema_version": SAMPLE_SCHEMA_VERSION,
            "samples": [{
                "id": "client-00-example-0",
                "client_id": "client-00",
                "label": 7,
                "width": 2,
                "height": 2,
                "pixels": [0.0, 0.5, 1.0, 0.25],
                "transformation": null,
            }],
        }))
        .expect("serialize samples"),
    )
    .expect("write samples");
    fs::write(
        test_run.run.join(PARTITION_MANIFEST_ARTIFACT),
        serde_json::to_vec(&json!({
            "clients": {
                "client-00": {
                    "sample_count": 500,
                    "label_histogram": [50, 50, 50, 50, 50, 50, 50, 50, 50, 50],
                    "indices_sha256": "not-returned",
                }
            }
        }))
        .expect("serialize manifest"),
    )
    .expect("write manifest");

    let catalog = test_run.artifacts().samples().expect("query samples");

    assert_eq!(catalog.samples.len(), 1);
    assert_eq!(catalog.clients[0].sample_count, 500);
    assert_eq!(catalog.clients[0].label_histogram, [50; 10]);

    fs::write(
        test_run.run.join(SAMPLES_ARTIFACT),
        serde_json::to_vec(&json!({
            "schema_version": SAMPLE_SCHEMA_VERSION,
            "samples": [{
                "id": "",
                "client_id": "client-00",
                "label": 7,
                "width": 1,
                "height": 1,
                "pixels": [0.0],
            }],
        }))
        .expect("serialize invalid samples"),
    )
    .expect("write invalid samples");
    let error = test_run
        .artifacts()
        .samples()
        .expect_err("reject empty sample ID");
    assert!(error.to_string().contains("sample id must not be empty"));

    fs::write(
        test_run.run.join(SAMPLES_ARTIFACT),
        serde_json::to_vec(&json!({
            "schema_version": SAMPLE_SCHEMA_VERSION,
            "samples": [{
                "id": "sample-0",
                "client_id": "",
                "label": 7,
                "width": 1,
                "height": 1,
                "pixels": [0.0],
            }],
        }))
        .expect("serialize invalid samples"),
    )
    .expect("write invalid samples");
    let error = test_run
        .artifacts()
        .samples()
        .expect_err("reject empty sample client ID");
    assert!(error.to_string().contains("client_id must not be empty"));
}

#[test]
fn artifact_listing_omits_unapproved_files_and_paths() {
    let test_run = TestRun::new();
    fs::write(test_run.run.join("summary.json"), b"{}\n").expect("write summary");
    fs::write(test_run.run.join("full-model-update.json"), b"[1, 2, 3]\n")
        .expect("write forbidden artifact");
    fs::write(
        test_run.run.join("malicious-clients.private.json"),
        b"{\"client_ids\":[\"client-01\"]}\n",
    )
    .expect("write private malicious-client artifact");

    let artifacts = test_run.artifacts().artifacts().expect("list artifacts");

    assert_eq!(artifacts.len(), 1);
    assert_eq!(artifacts[0].name, "summary.json");
}

#[test]
fn run_directory_must_resolve_below_data_root() {
    let test_run = TestRun::new();
    let outside = std::env::temp_dir().join(format!("tdaw-outside-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&outside).expect("create outside directory");

    let error = RunArtifacts::open(&test_run.root, &outside).expect_err("reject traversal");

    fs::remove_dir(&outside).expect("remove outside directory");
    assert_eq!(error.kind(), ArtifactErrorKind::UnsafePath);
}

#[test]
fn failure_diagnostic_prefers_bounded_summary_fields() {
    let test_run = TestRun::new();
    fs::write(
        test_run.run.join("summary.json"),
        serde_json::to_vec(&json!({
            "error_type": "ValueError",
            "error_message": "invalid update\u{1b}[31m",
            "traceback": "x".repeat(MAX_FAILURE_DIAGNOSTIC_CHARS + 100),
        }))
        .expect("serialize failure summary"),
    )
    .expect("write failure summary");
    fs::write(test_run.run.join(STDERR_ARTIFACT), "fallback stderr")
        .expect("write stderr fallback");

    let diagnostic = test_run
        .artifacts()
        .failure_diagnostic()
        .expect("extract failure diagnostic")
        .expect("failure diagnostic");

    assert!(diagnostic.starts_with("ValueError\ninvalid update[31m\n"));
    assert_eq!(diagnostic.chars().count(), MAX_FAILURE_DIAGNOSTIC_CHARS);
    assert!(diagnostic.ends_with('…'));
    assert!(!diagnostic.contains("fallback stderr"));
}

#[test]
fn failure_diagnostic_falls_back_to_stderr_tail() {
    let test_run = TestRun::new();
    fs::write(
        test_run.run.join(STDERR_ARTIFACT),
        format!("discarded-prefix\n{}\nfinal failure", "x".repeat(20_000)),
    )
    .expect("write stderr log");

    let diagnostic = test_run
        .artifacts()
        .failure_diagnostic()
        .expect("extract stderr diagnostic")
        .expect("stderr diagnostic");

    assert_eq!(diagnostic.chars().count(), MAX_FAILURE_DIAGNOSTIC_CHARS);
    assert!(diagnostic.starts_with('…'));
    assert!(diagnostic.ends_with("final failure"));
    assert!(!diagnostic.contains("discarded-prefix"));
}

#[test]
fn failure_diagnostic_uses_stderr_when_summary_is_malformed() {
    let test_run = TestRun::new();
    fs::write(test_run.run.join("summary.json"), b"{not-json\n").expect("write malformed summary");
    fs::write(test_run.run.join(STDERR_ARTIFACT), "runner traceback")
        .expect("write stderr fallback");

    assert_eq!(
        test_run
            .artifacts()
            .failure_diagnostic()
            .expect("extract stderr despite malformed summary")
            .as_deref(),
        Some("runner traceback")
    );
}

#[cfg(unix)]
#[test]
fn event_query_does_not_follow_artifact_symlinks() {
    use std::os::unix::fs::symlink;

    let test_run = TestRun::new();
    let outside = test_run.root.join("outside-events.jsonl");
    fs::write(&outside, "[]\n").expect("write outside event file");
    symlink(&outside, test_run.run.join(EVENTS_ARTIFACT)).expect("link outside event file");

    let error = test_run
        .artifacts()
        .metrics(0)
        .expect_err("reject event symlink");

    assert_eq!(error.kind(), ArtifactErrorKind::UnsafePath);
}
