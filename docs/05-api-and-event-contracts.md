# API and event contracts

## Principles

- Contracts are versioned independently from implementation language.
- Events are append-only JSON Lines.
- Full model updates are never serialized into event files or returned to the browser.
- Field names include units where ambiguity is possible.
- The Rust core returns detailed decisions; Python emits only approved derived fields.
- JSON artifacts and events never contain `NaN` or infinity; non-finite values are rejected before serialization.

## Experiment API

The versioned OpenAPI contract is in `schemas/openapi.yaml`. The dashboard consumes this validated lifecycle and artifact contract through its generated TypeScript boundary.

The control API integration suite parses this document with the test-only `serde_yml` dependency, resolves its local component references, and validates actual success and error bodies with JSON Schema. This dependency exists only to keep the committed contract executable; it is not linked into the service boundary.

Core endpoints:

```text
GET    /healthz
GET    /api/v1/deployment-readiness
GET    /api/v1/experiments
POST   /api/v1/experiments
GET    /api/v1/experiments/{id}
GET    /api/v1/experiments/{id}/live
GET    /api/v1/experiments/{id}/updates
POST   /api/v1/experiments/{id}/start
POST   /api/v1/experiments/{id}/stop
GET    /api/v1/experiments/{id}/metrics?after_round=...&limit=...
GET    /api/v1/experiments/{id}/clients?round=...&offset=...&limit=...
GET    /api/v1/experiments/{id}/samples
GET    /api/v1/experiments/{id}/artifacts
```

PostgreSQL/SQLx owns control-plane experiment metadata and lifecycle revisions. Versioned JSONL events, resolved configs, summaries, samples, and logs remain filesystem-backed beneath one control-plane-owned data root. The standard PostgreSQL Compose service binds only to loopback and works with Docker Desktop or OrbStack.

All errors except the health probe use one envelope:

```json
{
  "error": {
    "code": "stable_machine_code",
    "message": "actionable public message",
    "details": {}
  }
}
```

`details` is optional. Invalid input returns `400`; missing experiments or required sample artifacts return `404`; conflicting lifecycle transitions return `409`; malformed artifacts return `422`; unavailable PostgreSQL, Flower, or supervised local-process boundaries return `503`. The health probe returns the same `Health` shape with `200` or `503`.

`GET /api/v1/deployment-readiness` returns one point-in-time snapshot for all execution modes. It checks the configured local runner, validates the authenticated Flower transport map and captured deployment evidence, and obtains the live SuperNode listing through Flower's CLI boundary. It never reads the Docker Engine socket. `runnable_client_capacity` is the length of the currently online authenticated fleet prefix, so a smaller Flower run may remain runnable while the full 10-node fleet is degraded. Flower start requests repeat this preflight before reserving lifecycle state; an unavailable deployment therefore leaves the experiment in `draft` and returns an actionable `503` error.

Every public `Experiment` includes nullable `failure` details. Failed experiments expose a stable code and concise message; single-experiment and lifecycle responses may additionally include at most 4,096 Unicode characters of bounded diagnostic context captured from the trusted runner/Flower boundary or the run's failed summary/log. List responses set `failure.diagnostic` to `null` so raw excerpts are fetched only for the detail view that displays them. Non-failed experiments expose `failure: null`. Immediate lifecycle errors may return the same bounded excerpt in `error.details.backend_log`; the dashboard renders it as diagnostic text rather than executable markup. Complete model updates and unbounded process logs are never returned.

Metric and client queries are bounded to `1..=500` records with a default limit of `100`. Metrics return complete rounds in ascending round order after `after_round`; clients require a one-based `round`, use `offset` plus `limit`, and are ordered by logical client ID. These are filesystem snapshots rather than cursor sessions, so consumers polling a live round should restart client pagination when new events arrive. Metrics, clients, and artifact metadata return empty arrays before their files exist. While an experiment is `queued` or `running`, only newline-terminated JSONL records are committed to an API snapshot; after the experiment becomes terminal, any remaining tail is validated and malformed data returns `422`.

`GET /api/v1/experiments/{id}/live` is the authoritative high-frequency SWR snapshot. It joins the durable lifecycle with the latest newline-committed `round_started`, `client_decision`, `round_aggregated`, and test `evaluation` events. A started round is `waiting_for_clients` until aggregation, `finalizing` after aggregation and before test evaluation, and `complete` after test evaluation. If the run becomes terminal before that final evaluation, the unfinished round is `interrupted`. `server_observed_elapsed_ms` advances from the server-observed round-start timestamp while work remains active and freezes at completion or interruption.

For `local-research` and `flower-visible`, the live activity contains only manifest-derived selected client IDs. A node is `awaiting_reply` until a decision event is committed, `reported` afterward, and `complete` once its completed round is observed. In an interrupted round, nodes that already reported remain `reported` with their bounded decision and optional client timing, while missing nodes become `interrupted`. The API never invents a detailed in-client phase before the final client response. For `flower-secaggplus`, live activity is exactly `{ "kind": "aggregate_only" }`: stale client-decision records are not decoded into the projection, and client IDs, decisions, and timings are never returned.

`GET /api/v1/experiments/{id}/updates` is a bounded Server-Sent Events invalidation channel; SWR remains the response cache and validation owner. Every `experiment-update` frame contains schema version `1.0.0`, the experiment ID, an opaque non-empty cursor, observation time, lifecycle revision, status, and one or more of `lifecycle`, `events`, and `artifacts`. The SSE `id` is exactly the payload cursor. A missing or stale `Last-Event-ID` receives an immediate full invalidation; a matching cursor waits. Changes are intentionally coalesced into the latest snapshot instead of retaining an unbounded replay log. The server checks committed artifact metadata every 500 milliseconds, sends a comment heartbeat every 15 seconds, advertises a one-second retry, and admits at most 32 simultaneous streams. Filesystem checks run outside Tokio worker threads, and a stream owns no unbounded queue. PostgreSQL reconciliation touches do not increment the lifecycle revision and therefore do not cause UI churn. SSE frames contain no configs, paths, logs, samples, fingerprints, or model values.

Samples fail with `404` when no explicitly curated `samples.json` is present; the API never improvises browser samples from training data. Version `1.0.0` sample catalogs require unique sample IDs, manifest-backed client IDs, no more than three display samples per client, dimensions at most `28 × 28`, and exactly `width × height` bounded pixel values. The current local runner does not emit this optional artifact automatically.

### Execution-mode lifecycle

- Creating an experiment validates its config against `schemas/experiment.schema.json` and leaves it in `draft`. The shared contract bounds experiments to `2..=500` logical clients; Flower modes narrow that to the authenticated fleet limit, and SecAgg+ additionally requires at least three. Starting returns only after a unique artifact path and the execution identity have been durably persisted as `running`.
- Starting a `local-research` experiment persists its resolved config, creates one UUID-named run directory, then spawns exactly one simulator subprocess through an executable plus explicit argument array. Its required boundary arguments are `--run-id`, `--artifact-path`, and `--config`; no shell command string is accepted. If the child starts but its `running` transition cannot be confirmed, the API actively terminates it and retains a `local_start_compensated` failure observation until PostgreSQL accepts the queued-or-running terminal result. Earlier start failures likewise retain their terminal write for periodic retry.
- Starting a Flower experiment submits a run to an already-running, long-lived SuperLink and persists the returned `flower_run_id` as internal reconciliation metadata distinct from the project UUID `run_id`. It is not added to the public `Experiment` schema until a UI/debugging use requires it. The API does not create SuperNodes, invoke per-round Compose operations, or receive the Docker Engine socket. The authenticated deployment has 10 explicitly provisioned nodes; a run with `N` logical clients selects the manifest prefix `0..N-1`, where visible mode permits `2..=10` and SecAgg+ permits `3..=10`.
- In JSON events and artifacts, every Flower run ID is a canonical unsigned decimal string (for example, `"9007199254740993"`), never a JSON number. This preserves exact values above JavaScript's safe-integer limit without changing the control API's internal orchestration identity.
- If Flower accepts a submission but the normal PostgreSQL transition is not confirmed, the API first reloads the row to distinguish an ambiguous successful commit. Otherwise it atomically retains the returned Flower ID with an internal `start-compensation` cancellation reason before attempting cancellation. Startup and periodic reconciliation retry that cancellation; a confirmed stop becomes `failed` with code `flower_start_compensated`, never a false user-requested `stopped` result. If PostgreSQL cannot yet retain the ID and cancellation is also unavailable, the live control API keeps an in-memory retry owner until PostgreSQL owns the ID or Flower reports a terminal run, and graceful shutdown waits for that invariant.
- Stopping a local experiment terminates its tracked simulator process with a timeout. Stopping a Flower experiment cancels the tracked Flower run; it does not tear down shared federation infrastructure. Terminal records are returned unchanged. A transient termination or cancellation failure remains durably stop-requested and can be retried through the same endpoint; a missing tracked local process is recorded as a failure rather than falsely reported as stopped. Once a local process exit is observed, the control API retains that exact terminal observation until PostgreSQL accepts it, including across graceful-shutdown draining. A process already exited when termination first inspects it keeps its natural outcome; an exit caused by the supervisor, or observed after an earlier termination attempt, is recorded as stopped. Graceful shutdown does not wait for normally running local experiments, which remain subject to restart recovery.
- Only the Rust control API receives PostgreSQL credentials. The local runner/ServerApp receives its unique run-artifact path. Training nodes receive the global model/run config and return model deltas, sample counts, and bounded metrics through Flower; they receive neither database credentials nor artifact write access.
- The local runner starts with a cleared environment and a narrow runtime/provenance allowlist. PostgreSQL credentials and Docker control variables are not forwarded. Flower receives a private run override containing only the project run ID; its server-only registration maps that ID to the container artifact path and authenticated logical-client transport map.
- Flower registration also requires the sanitized capture selected by `TDAW_FLOWER_DEPLOYMENT_EVIDENCE`, defaulting to `.data/flower/deployment-evidence.<isolation>.json`. The API does not need that file to start or to run `local-research`; it reads the file at Flower registration time and rejects a version, isolation, topology, node-count, transport-map filename, or transport-map SHA-256 mismatch. The registration embeds the complete sanitized capture and the SHA-256 of its exact file bytes, so `environment.json` binds each Flower run to service/image IDs and platforms, OCI revision/dirty labels, TLS/authentication policy, per-service CPU/memory limits, and separately measured build/startup/readiness durations. Unconfigured limits are explicit `null` values with policy `unbounded_host_default`. Compose commands, secret definitions, and absolute host credential paths are excluded.
  The control API declares `sha2` directly (it was already present transitively through SQLx) because this boundary must recompute the selected map and evidence hashes instead of trusting capture-supplied digest strings.
- On control API restart, executable, complete UUID-scoped arguments, and the persisted process birth time identify an active local runner. Recovery never sends a numeric signal to an orphan PID: it writes an exclusive `.control-stop-request` inside that runner's assigned artifact directory and waits for the matching process to exit. The controlled Python runner checks this request between bounded work units. A mismatched PID is left untouched, and unreadable, ambiguous, or uncooperative identities make the API refuse startup rather than record a false terminal state. Reconciled local runs are then marked failed because supervision cannot be reattached. Queued submissions interrupted before any runner was spawned are marked failed only when the identity scan can rule out a spawned runner. Running Flower experiments reconcile against their internal Flower run IDs and resume status polling.
- Starting `flower-secaggplus` uses the same durable Flower submission/cancellation boundary as `flower-visible`. Its registered config must select FedAvg, disable server candidate validation, and include the resolved SecAgg+ protocol parameters.
- The server maps each selected Flower source node ID through the run's authenticated deployment/partition transport manifest to a logical client ID such as `client-00`. Flower does not expose SuperNode `node-config` in the server-side node listing, so the binding is provisioned out of band. Unselected fleet nodes may stay online but are never messaged; a missing selected identity, duplicate reply, remapping, or reply from an unknown source fails the run. Client-reported IDs are not trusted for TDAW.
- TDAW history is scoped by project `run_id` plus logical client ID. Long-lived SuperNodes never carry trust state across experiments.
- Container or node loss is recorded as dropout/infrastructure failure. It must not be synthesized into a detector-positive client decision.

The long-lived federation is deployment infrastructure and is prepared independently through Docker Compose/OrbStack. Readiness is a prerequisite for accepting a Flower start request; image build and container startup do not contribute to experiment round timing.

Flower's submission boundary is not idempotent by project UUID. Therefore, a process or host crash after Flower has accepted a run but before its returned ID reaches PostgreSQL is an irreducible external-system window in this phase. Closing that window requires a Flower-supported idempotency key or lookup by project UUID; the implemented compensation protocol covers ambiguous database commits and all failures after the returned ID can be retained.

`RoundMetric` mirrors the mode-appropriate fields from `round_aggregated`. Visible-update rounds include detector and optional oracle evidence. Aggregate-only SecAgg+ rounds omit those fields and instead include secure-protocol participation, timing, and communication metadata. `ClientDecision` always includes `weight_is_defined`; consumers must not interpret the numeric `weight` placeholder as a contribution when that flag is false. The client endpoint is mode-gated to an empty array for aggregate-only runs, even if stale artifacts contain `client_decision` events.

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
- declared low-weight threshold and configured malicious client IDs for individual-update modes only;
- partition manifest hash;
- runtime versions;
- for Flower modes, `flower_run_id` as a canonical decimal string.

Aggregate-only runs instead declare `observability = "aggregate_only"` and the resolved SecAgg+ protocol/workflow configuration. They omit the TDAW low-weight threshold and malicious-client identities from the public event stream.

For reproducibility, the ServerApp still writes the deterministic attacker assignment to `malicious-clients.private.json`. That file is verified locally but is intentionally absent from the control API artifact allowlist and dashboard.

### `round_started`

Payload:

- selected client IDs for visible-update rounds, or only `selected_client_count` with `observability = "aggregate_only"` for SecAgg+;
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
  "weight_is_defined": true,
  "node_timing": {
    "source": "client_reported",
    "phases_ms": {
      "startup": 18.4,
      "training": 224.7,
      "attack_injection": 0.02,
      "serialization": 3.1,
      "total": 247.0
    }
  }
}
```

For a hard-gated update, `reason_codes` are authoritative: component scores are zero, `anomaly_score` is the hard-rejection sentinel `1`, innovation is zero, and Rust `ClientHistory` remains unchanged because soft scoring did not run.

Ground-truth malicious fields are simulator-only evaluation labels and must never be passed into the Rust scoring function. `is_malicious_ground_truth` means the configured attack is active for this client in this round. `is_configured_malicious_client` records persistent attacker assignment separately; an inactive on-off attacker is currently honest for metrics and has `attack_type_ground_truth = "none"`.

`weight_is_defined` is required. It is true for TDAW and FedAvg, and false for coordinate median and trimmed mean because those aggregators do not expose a meaningful per-client contribution weight. When it is false, `weight` is only a diagnostic placeholder.

Visible FedAvg emits the five named component scores as neutral zeros, with zero anomaly and innovation and trust `1`. These are schema-compatible bookkeeping values, not TDAW detector evidence; the defined FedAvg weight is the actual normalized contribution weight.

Flower-visible decisions may include the optional, fixed-shape `node_timing` record. Its `source` is `client_reported`; every value is diagnostic, untrusted, and excluded from fingerprinting, scoring, acceptance, and aggregation. `startup` runs from ClientApp handler entry through configuration, data, and model preparation immediately before `train_local`; it is task startup, not container or process boot. `training` is the complete `train_local` call wall, `attack_injection` is the configured simulator attack step, `serialization` covers contiguous-delta preparation and application-level Flower `ArrayRecord` encoding, and `total` runs from handler entry until that record is ready. Flower transport framing and time after the ClientApp returns are outside these client phases. Historical and non-Flower records may omit `node_timing`; consumers must not infer zeroes.

`flower-secaggplus` emits no `client_decision` events. It does not synthesize empty fingerprints, zero anomaly scores, equal client weights, or client-level attack/detector labels.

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
- `aggregation_backend`: `rust_tdaw` for TDAW, `numpy` for visible FedAvg, `rust_bridge` for a Rust robust baseline, `numpy_fallback` for its explicitly enabled fallback, or `flower_secaggplus` for the aggregate-only workflow;
- `accepted_count`, `rejected_count`, and `used_fallback`;
- `detector`, containing the metrics and support/availability fields defined above;
- `diagnostics`, containing aggregation-specific derived values such as aggregate norm, clipping radius, and clipped clients;
- `oracle_honest_mean_distance`, research-evaluation only and never an algorithm input;
- `timing_ms`;
- `approximate_communication_bytes`.

For visible-update backends, the remaining fields above are required and `observability`, when present, is `individual_updates`.

For `flower_secaggplus`, `aggregation_method` is `fedavg`, `aggregation_variant` is `null`, and `observability` is `aggregate_only`. The event omits `accepted_count`, `rejected_count`, `used_fallback`, `detector`, and `oracle_honest_mean_distance`. It includes `secure_aggregation` with the official protocol/workflow names, actual share/threshold values, sampled/contributing/dropout counts, and a communication object. That object reports server-observed Flower record payload bytes, the paired plain-model estimate, absolute overhead, and overhead ratio with `transport_framing_included = false`. The API rejects artifacts whose dropout, sent/received total, baseline, overhead, or overhead-ratio arithmetic is inconsistent.

The oracle is the sample-count-weighted mean of the submitted model deltas from selected clients that are currently honest in that round. It uses the same submitted batch as the evaluated aggregator and is `null` when there is no currently honest selected client. `oracle_honest_mean_distance` is the L2 distance between the actual aggregate and that oracle.

`approximate_communication_bytes` counts one full-model broadcast and one submitted model delta per selected client using the shared contiguous `float64` representation. It excludes Flower/JSON framing, metrics, events, and transport overhead, so it is a paired payload estimate rather than a network-byte measurement.

All `timing_ms` values are milliseconds. Every method emits `aggregation_wall`, `test_evaluation`, and `round_wall`. Visible-update methods additionally emit `model_training`, `attack_injection`, `server_validation`, and `python_array_conversion`. `model_training` sums complete per-client `train_local` call walls; `server_validation` sums complete base/candidate evaluation call walls.

Flower-visible rounds additionally emit `flower_round_through_aggregation`, `flower_client_total_max`, and `flower_transport_and_scheduling_residual`. The first is the server-observed wall from Flower round configuration through visible aggregation. The second is the maximum untrusted client-reported `node_timing.phases_ms.total` among concurrently selected clients. The residual is the server-derived estimate `max(0, flower_round_through_aggregation - flower_client_total_max - server_validation - aggregation_wall)`. Because that estimate partly depends on the untrusted client-reported total, it is diagnostic rather than authoritative server timing. It combines dispatch, queueing, SuperExec scheduling, transport, reply collection, and server reply decoding. It is useful for diagnosing orchestration delay but is not a per-node transfer measurement or pure network latency; isolating those requires transport-level tracing.

TDAW also emits `python_input_json_serialization`, `python_output_json_deserialization`, `bridge_call_wall`, `bridge_total_wall`, `rust_input_copy`, `rust_input_json_deserialization`, `rust_fingerprinting`, `rust_scoring_weighting`, `rust_aggregation`, `rust_output_array_conversion`, and `rust_output_json_serialization`. Baselines instead emit `baseline_aggregation` and `baseline_total_wall`.

SecAgg+ instead emits `secaggplus_setup`, `secaggplus_share_keys`, `secaggplus_collect_masked_vectors`, `secaggplus_unmask`, and `secaggplus_protocol`. The collect stage contains local training, secure masking, transport, and protocol waits at Flower's aggregate workflow boundary; the current system does not pretend those are separately measured encryption or transfer phases. SecAgg+ exposes no client-reported per-client work as trusted server timing.

Wall totals overlap leaf phases and must not be added or stacked with their children. In particular, `bridge_call_wall` contains the Rust phases, `bridge_total_wall` contains the bridge path, `secaggplus_protocol` contains its four protocol stages, and `aggregation_wall` contains the selected aggregation path. `round_wall` runs from client selection through mode-specific aggregate bookkeeping; final aggregate/evaluation event writes occur afterward.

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
