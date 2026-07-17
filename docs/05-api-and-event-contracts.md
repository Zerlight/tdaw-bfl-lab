# API and event contracts

## Principles

- Contracts are versioned independently from implementation language.
- Events are append-only JSON Lines.
- Full model updates are never serialized into event files or returned to the browser.
- Field names include units where ambiguity is possible.
- The Rust core returns detailed decisions; Python emits only approved derived fields.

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

The startup API implements only lifecycle scaffolding. Codex should add SQLite and process supervision before connecting the UI to real runs.

## JSONL event envelope

```json
{
  "schema_version": "1.0.0",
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
- selected malicious client IDs;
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

Ground-truth malicious fields are simulator-only evaluation labels and must never be passed into the Rust scoring function. For coordinate median and trimmed mean, `weight_is_defined` is false because those aggregators do not expose a meaningful per-client contribution weight; do not compute malicious-weight-mass or detector TPR/FPR from diagnostic placeholder values.

### `round_aggregated`

Payload:

- accepted/rejected counts;
- fallback policy used;
- weight entropy;
- malicious weight mass, simulator evaluation only;
- aggregate norm;
- oracle honest-mean distance, simulator evaluation only;
- timing breakdown;
- approximate communication bytes.

### `evaluation`

Payload:

- split (`validation` or `test`);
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

Additive optional fields are allowed within a major schema version. Removing or changing field meaning requires a major version change. Frontend parsing should use Zod and display an explicit unsupported-schema message rather than guessing.
