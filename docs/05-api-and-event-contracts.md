# API and event contracts

## Principles

- Contracts are versioned independently from implementation language.
- Events are append-only JSON Lines.
- Full model updates are never serialized into event files or returned to the browser.
- Field names include units where ambiguity is possible.
- The Rust core returns detailed decisions; Python emits only approved derived fields.
- JSON artifacts and events never contain `NaN` or infinity; non-finite values are rejected before serialization.

## Experiment API target

The initial OpenAPI draft is in `schemas/openapi.yaml`.

Core endpoints:

```text
GET    /healthz
GET    /api/v1/experiments
POST   /api/v1/experiments
GET    /api/v1/experiments/{id}
POST   /api/v1/experiments/{id}/start
POST   /api/v1/experiments/{id}/stop
GET    /api/v1/experiments/{id}/metrics
GET    /api/v1/experiments/{id}/clients?round=...
GET    /api/v1/experiments/{id}/samples
GET    /api/v1/experiments/{id}/artifacts
```

The startup API implements only lifecycle scaffolding. Codex should add PostgreSQL/SQLx persistence through a Docker Compose service compatible with OrbStack, plus process supervision, before connecting the UI to real runs. PostgreSQL owns control-plane experiment metadata; versioned JSONL events and run artifacts remain filesystem-backed.

### Execution-mode lifecycle target

- Starting a `local-research` experiment validates and persists its resolved config, creates one unique run directory, then spawns exactly one simulator subprocess through an executable plus explicit argument array.
- Starting a Flower experiment submits a run to an already-running, long-lived SuperLink and persists the returned `flower_run_id` as internal reconciliation metadata distinct from the project UUID `run_id`. It is not added to the public `Experiment` schema until a UI/debugging use requires it. The API does not create SuperNodes, invoke per-round Compose operations, or receive the Docker Engine socket.
- Stopping a local experiment terminates its tracked simulator process with a timeout. Stopping a Flower experiment cancels the tracked Flower run; it does not tear down shared federation infrastructure.
- Only the Rust control API receives PostgreSQL credentials. The local runner/ServerApp receives its unique run-artifact path. Training nodes receive the global model/run config and return model deltas, sample counts, and bounded metrics through Flower; they receive neither database credentials nor artifact write access.
- The server maps each observed Flower source node ID through the run's authenticated deployment/partition transport manifest to a logical client ID such as `client-00`. Flower does not expose SuperNode `node-config` in the server-side node listing, so the binding is provisioned out of band; unknown, duplicate, or remapped identities fail the run, and client-reported IDs are not trusted for TDAW.
- TDAW history is scoped by project `run_id` plus logical client ID. Long-lived SuperNodes never carry trust state across experiments.
- Container or node loss is recorded as dropout/infrastructure failure. It must not be synthesized into a detector-positive client decision.

The long-lived federation is deployment infrastructure and is prepared independently through Docker Compose/OrbStack. Readiness is a prerequisite for accepting a Flower start request; image build and container startup do not contribute to experiment round timing.

`RoundMetric` mirrors the aggregation method/variant/backend, detector object, oracle distance, and named timing breakdown from `round_aggregated`. `ClientDecision` always includes `weight_is_defined`; consumers must not interpret the numeric `weight` placeholder as a contribution when that flag is false.

## JSONL event envelope

```json
{
  "schema_version": "2.0.0",
  "event_id": "uuid",
  "run_id": "uuid",
  "timestamp_utc": "2026-07-17T12:34:56.789Z",
  "event_type": "round_aggregated",
  "round": 3,
  "payload": {}
}
```

## Required event types

### `run_started`

Payload:

- configuration hash;
- seed;
- mode;
- model parameter count;
- aggregation method and nullable TDAW variant;
- declared low-weight threshold;
- configured malicious client IDs;
- partition manifest hash;
- runtime versions.

### `round_started`

Payload:

- selected client IDs;
- global model checksum;
- learning rate.

### `client_decision`

Payload fields:

```json
{
  "client_id": "client-03",
  "sample_count": 5920,
  "is_malicious_ground_truth": false,
  "is_configured_malicious_client": true,
  "attack_type_ground_truth": "none",
  "accepted": true,
  "reason_codes": [],
  "fingerprint": {
    "log_l2_norm": -2.31,
    "mean_abs": 0.0002,
    "max_abs": 0.018,
    "cosine_to_reference": 0.82,
    "sign_agreement": 0.71,
    "temporal_distance": 0.13,
    "validation_loss_delta": -0.004,
    "finite_ratio": 1.0
  },
  "component_scores": {
    "norm": 0.02,
    "direction": 0.0,
    "sign": 0.0,
    "temporal": 0.03,
    "validation": 0.0
  },
  "anomaly_score": 0.012,
  "anomaly_innovation": -0.021,
  "trust": 0.91,
  "weight": 0.11,
  "weight_is_defined": true
}
```

For a hard-gated update, `reason_codes` are authoritative: component scores are zero, `anomaly_score` is the hard-rejection sentinel `1`, innovation is zero, and Rust `ClientHistory` remains unchanged because soft scoring did not run.

Ground-truth malicious fields are simulator-only evaluation labels and must never be passed into the Rust scoring function. `is_malicious_ground_truth` means the configured attack is active for this client in this round. `is_configured_malicious_client` records persistent attacker assignment separately; an inactive on-off attacker is currently honest for metrics and has `attack_type_ground_truth = "none"`.

`weight_is_defined` is required. It is true for TDAW and FedAvg, and false for coordinate median and trimmed mean because those aggregators do not expose a meaningful per-client contribution weight. When it is false, `weight` is only a diagnostic placeholder.

### Detector semantics

The declared `aggregation.low_weight_threshold` defaults to `0.01` and is copied into every detector result. With defined weights, a detector-positive client is rejected (`accepted = false`) or has `weight <= low_weight_threshold`. TPR uses currently active malicious clients as positive support; FPR uses all currently honest selected clients as negative support. `honest_rejection_rate` is narrower than FPR: it counts only currently honest clients with `accepted = false`, not accepted clients whose weight is below the threshold.

Support and availability rules are explicit:

- `tpr` is `null` when `malicious_support = 0`;
- `fpr` and `honest_rejection_rate` are `null` when `honest_support = 0`;
- `precision` is `null` when there are no detector-positive clients, and `f1` is `null` when precision or TPR is unavailable;
- with zero malicious support, `malicious_weight_mass` is the defined empty sum `0`;
- if any contribution weight is undefined, `available = false` and TPR/FPR, precision/F1, malicious weight mass, and weight entropy are `null`; support counts, accepted count, and strict honest rejection remain defined when their support exists.

### `round_aggregated`

Payload fields:

- `aggregation_method`: `fedavg`, `coordinate_median`, `trimmed_mean`, or `tdaw`;
- `aggregation_variant`: `full`, `fingerprint_only`, or `temporal_ema` for TDAW; `null` for baselines;
- `aggregation_backend`: `rust_tdaw` for TDAW, `numpy` for FedAvg, `rust_bridge` for a Rust robust baseline, or `numpy_fallback` for its explicitly enabled fallback;
- `accepted_count`, `rejected_count`, and `used_fallback`;
- `detector`, containing the metrics and support/availability fields defined above;
- `diagnostics`, containing aggregation-specific derived values such as aggregate norm, clipping radius, and clipped clients;
- `oracle_honest_mean_distance`, research-evaluation only and never an algorithm input;
- `timing_ms`;
- `approximate_communication_bytes`.

The oracle is the sample-count-weighted mean of the submitted model deltas from selected clients that are currently honest in that round. It uses the same submitted batch as the evaluated aggregator and is `null` when there is no currently honest selected client. `oracle_honest_mean_distance` is the L2 distance between the actual aggregate and that oracle.

`approximate_communication_bytes` counts one full-model broadcast and one submitted model delta per selected client using the shared contiguous `float64` representation. It excludes Flower/JSON framing, metrics, events, and transport overhead, so it is a paired payload estimate rather than a network-byte measurement.

All `timing_ms` values are milliseconds. Every method emits `model_training`, `attack_injection`, `server_validation`, `aggregation_wall`, `test_evaluation`, `round_wall`, and `python_array_conversion`. `model_training` sums complete per-client `train_local` call walls; `server_validation` sums complete base/candidate evaluation call walls.

TDAW also emits `python_input_json_serialization`, `python_output_json_deserialization`, `bridge_call_wall`, `bridge_total_wall`, `rust_input_copy`, `rust_input_json_deserialization`, `rust_fingerprinting`, `rust_scoring_weighting`, `rust_aggregation`, `rust_output_array_conversion`, and `rust_output_json_serialization`. Baselines instead emit `baseline_aggregation` and `baseline_total_wall`.

Wall totals overlap leaf phases and must not be added or stacked with their children. In particular, `bridge_call_wall` contains the Rust phases, `bridge_total_wall` contains the bridge path, and `aggregation_wall` contains the selected aggregation path. `round_wall` runs from client selection through diagnostics and client-decision emission; final aggregate/evaluation event writes occur afterward.

### `evaluation`

Payload:

- split (`validation_before_round` or `test`);
- loss;
- accuracy;
- optional per-class accuracy.

### `run_completed` / `run_failed`

Payload:

- final status;
- final/best accuracy;
- duration;
- summary path;
- error code/message for failure.

## Compatibility

Additive optional fields are allowed within a major schema version. Removing, requiring previously optional payload fields, or changing field meaning requires a major version change. Event version `2.0.0` introduces the required aggregation, detector, and timing contracts above. `schemas/event.schema.json` still accepts legacy `1.0.0` envelopes without applying the new payload requirements so historical runs remain readable. Frontend parsing should use Zod and display an explicit unsupported-schema message rather than guessing.
