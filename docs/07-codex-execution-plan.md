# Codex execution plan

Each phase should land as a small, reviewable change. Do not begin a later phase while a prior acceptance test is failing.

## Phase 0 — toolchain and repository health

Read: `README.md`, `AGENTS.md`, `docs/09-stack-and-version-notes.md`.

Tasks:

1. Run `mise install` and `mise run bootstrap`.
2. Generate and commit `Cargo.lock`, `uv.lock`, and `pnpm-lock.yaml`.
3. Run `mise run doctor`.
4. Resolve any platform-specific PyTorch/Flower/Ray issue without changing the algorithm contract.

Acceptance:

- all pinned tools resolve;
- `tdaw_py` imports in the federation virtual environment;
- `python scripts/validate_pack.py` passes;
- lockfiles are committed.

Suggested Codex prompt:

> Read AGENTS.md and docs/09-stack-and-version-notes.md. Bootstrap the repository using mise, fix only setup/build issues, generate lockfiles, and make `mise run doctor` pass. Do not implement research features yet. Report every version or platform deviation.

## Phase 1 — Rust algorithm core

Read: `docs/02-algorithm-spec.md`, `crates/tdaw-core/AGENTS.md`.

Tasks:

- finish/verify fingerprint calculations;
- robust median/MAD feature scaling;
- component scores and reason codes;
- temporal trust hysteresis;
- capped weight normalization;
- median-norm clipping and weighted aggregation;
- coordinate median and trimmed mean baselines;
- microbenchmarks if time permits.

Acceptance:

- deterministic unit tests cover honest, sign-flip, non-finite, mismatch, fallback, deterioration, and recovery;
- no unchecked indexing or silent dimension truncation;
- every public type/function has rustdoc;
- `cargo test -p tdaw-core` and `cargo clippy -p tdaw-core --all-targets -- -D warnings` pass.

Suggested Codex prompt:

> Implement the algorithm exactly from docs/02-algorithm-spec.md in crates/tdaw-core. Keep the core independent of Python, Flower, and Tokio. Add deterministic tests for every edge case listed in AGENTS.md. Do not change formulas without first adding an ADR and explaining the change.

## Phase 2 — local MNIST vertical slice

Read: `apps/federation/AGENTS.md`, `docs/04-experiment-plan.md`, `docs/05-api-and-event-contracts.md`.

Tasks:

- deterministic MNIST download/cache and calibration split;
- IID and Dirichlet partitions;
- MLP local training and vector round-trip;
- fixed malicious-client selection;
- sign-flip/scaling attack;
- FedAvg and TDAW aggregation;
- evaluation and JSONL/summary output.

Acceptance:

- `configs/smoke.toml` completes five rounds;
- identical seed/config produces the same client selection and malicious IDs;
- the run directory contains the required reproducibility files;
- events validate against `schemas/event.schema.json`;
- a deterministic test shows a sign-flip update receives less weight than comparable honest updates.

Suggested Codex prompt:

> Complete the local simulator only. Use the existing Rust bridge for TDAW and keep FedAvg as an explicit baseline. Implement deterministic data partitioning, sign-flip attack injection, event output, and a five-round smoke run. Do not integrate Flower, the API, or the web app in this phase.

## Phase 3 — baseline and ablation matrix

Tasks:

- coordinate median and trimmed mean through Rust;
- fingerprint-only and temporal-EMA variants;
- Gaussian/random and label-flip attacks;
- on-off schedule;
- TPR/FPR, malicious weight mass, honest rejection, and oracle distance;
- timing breakdown.

Acceptance:

- each method uses the same sampled clients and pre-attack honest updates for a fixed run seed;
- no detector receives malicious ground-truth labels;
- metrics are unit tested on synthetic decisions;
- small sweep command emits a consolidated CSV/JSON summary.

Suggested Codex prompt:

> Add the P1 baselines, attacks, ablations, and detector metrics from docs/04-experiment-plan.md. Preserve paired experimental conditions by deriving all randomness from named deterministic seed streams. Add tests proving ground-truth labels are used only for evaluation metrics.

## Phase 4 — Flower visible-update adapter

Read current official Flower docs before coding. Flower APIs may have changed since this pack was generated.

Tasks:

1. Generate the current official PyTorch quickstart in a temporary directory.
2. Port its `ClientApp`, `ServerApp`, `ArrayRecord`, `MetricRecord`, and strategy conventions.
3. Share model/data/train/attack functions with the local simulator.
4. Implement a custom strategy aggregation method that delegates to Rust.
5. Emit the same event schema as local mode.

Acceptance:

- a synthetic round produces the same aggregate in local and Flower-visible modes;
- a small Flower simulation completes;
- no algorithm formula is duplicated in Python;
- Flower-specific records do not leak into the core contracts.

Suggested Codex prompt:

> Consult the current official Flower quickstart and strategy documentation. Implement flower-visible mode using the repository's existing training and Rust aggregation functions. Add an equivalence test against the local simulator on synthetic updates. Do not add SecAgg+ yet.

## Phase 5 — Rust control API and persistence

Read: `schemas/openapi.yaml`, `docs/05-api-and-event-contracts.md`.

Tasks:

- add SQLx/SQLite migrations;
- persist experiments and process state;
- write resolved config files;
- spawn commands through argument arrays, never a shell string;
- capture stdout/stderr and parse JSONL incrementally;
- reconcile orphaned processes/runs on startup;
- implement metrics/client/sample endpoints.

Acceptance:

- create/start/stop/get/list works across API restarts;
- invalid configs return structured 4xx errors;
- path traversal and shell injection attempts are rejected;
- one experiment process cannot overwrite another run directory;
- API tests use a temporary SQLite database and a stub child process.

Suggested Codex prompt:

> Implement durable experiment lifecycle in crates/control-api using SQLite/SQLx and the OpenAPI draft. Use safe process spawning with explicit args and per-run directories. Add integration tests with a stub process. Do not connect the frontend until API contracts pass.

## Phase 6 — dashboard integration

Read: `apps/web/AGENTS.md`, `docs/06-ui-spec.md`.

Tasks:

- initialize coss UI and review generated files;
- replace temporary primitives;
- Zod-validate API responses;
- connect list/create/start/stop with SWR;
- detail charts and TanStack Table;
- sample digit/partition panel;
- comparison page;
- empty/error/loading states.

Acceptance:

- no TanStack dependency other than `@tanstack/react-table`;
- no duplicate server-state cache outside SWR;
- running pages poll and completed pages stop polling;
- keyboard navigation and visible status text work;
- `pnpm lint`, `pnpm typecheck`, and `pnpm build` pass.

Suggested Codex prompt:

> Replace the mock dashboard with API-backed pages according to docs/06-ui-spec.md. Use SWR for all server state, coss UI for primitives, ECharts for plots, and TanStack Table only for the client table. Do not introduce another TanStack package or global state library.

## Phase 7 — Flower SecAgg+ comparison

Tasks:

- generate the current official Flower secure-aggregation example in a temporary directory;
- add a separate `flower-secaggplus` mode/profile;
- preserve the same MNIST workload where possible;
- disable TDAW/current-round client decisions;
- measure protocol runtime and communication overhead;
- document the incompatibility clearly in UI and report.

Acceptance:

- individual updates are not exposed to server code in this mode;
- UI does not display fabricated client anomaly/weight data;
- run metadata identifies aggregate-only mode;
- comparison is framed as a privacy/observability trade-off, not a TDAW result.

Suggested Codex prompt:

> Add Flower SecAgg+ as an aggregate-only comparison using the current official example. Do not attempt to reuse server-side TDAW or trust client-reported fingerprints. Measure overhead and expose only metrics available under secure aggregation.

## Phase 8 — final experiments and report

Tasks:

- freeze configs and detector parameters;
- run at least three seeds per final condition;
- validate run completeness;
- generate analysis tables/plots from summary files;
- write results and limitations;
- archive exact environment and Git commit.

Acceptance:

- no hand-edited result numbers;
- plot generation is scripted;
- final claims match the configured threat model;
- failed runs are reported rather than silently removed;
- report distinguishes model utility, robustness, privacy, and systems cost.
