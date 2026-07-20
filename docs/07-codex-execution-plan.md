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
- `mise run validate-pack` passes;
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
- `mise run test-core` and `mise run lint-core` pass.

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

> Add the priority P1 baselines, attacks, ablations, and detector metrics from docs/04-experiment-plan.md. Preserve paired experimental conditions by deriving all randomness from named deterministic seed streams. Add tests proving ground-truth labels are used only for evaluation metrics.

## Phase 4 — Flower visible-update adapter

Read current official Flower docs before coding. Flower APIs may have changed since this pack was generated.

Tasks:

1. Generate the current official PyTorch quickstart in a temporary directory.
2. Port its `ClientApp`, `ServerApp`, `ArrayRecord`, `MetricRecord`, and strategy conventions.
3. Share model/data/train/attack functions with the local simulator.
4. Implement a custom strategy aggregation method that delegates to Rust.
5. Emit the same event schema as local mode.
6. Add a long-lived Docker Compose federation with a pinned SuperLink and one explicitly configured SuperNode per logical client.
7. Derive stable zero-padded logical IDs such as `client-00` from SuperNode `node-config` `partition-id` and each run's deterministic materialized partition manifest, never from transient node/container IDs.
8. Use Flower `subprocess` isolation by default. Treat a full `process` profile with one external server-side SuperExec and one external client-side SuperExec per SuperNode as an optional, separately measured deployment condition.
9. Resolve server-observed `Message.metadata.src_node_id` through the run's deployment/partition mapping, reject unknown/duplicate/remapped identities, and scope TDAW history by project `run_id`.

Implementation status (July 2026): the visible-update adapter, shared runtime, synthetic equivalence proof, in-process Flower smoke, and default 10-SuperNode `subprocess` Compose profile are implemented. The CPU-only images install from the committed lock, all 11 current default services become healthy, and a tested readiness boundary validates the authenticated manifest/key/node/Compose join. The repository and Flower app declare MIT consistently, and `flwr build --app apps/federation` produces a valid format-1 FAB. The optional current `process` topology adds one server-side and 10 client-side SuperExecs for 22 services with AppIO TLS and HMAC authentication. The recorded deployment report remains the earlier five-node condition: authenticated visible TDAW and FedAvg completed through the control API under default `subprocess` isolation, and visible FedAvg completed under its 12-service external `process` profile. Treat those image, topology, readiness, and timing observations in `docs/results/flower-deployment.md` as historical evidence rather than measurements of the expanded topology.

Acceptance:

- a synthetic round produces the same aggregate in local and Flower-visible modes;
- a small Flower simulation completes;
- the Compose federation becomes ready once and remains running across rounds and runs;
- each server-observed source node resolves to exactly one manifest-backed logical client identity for the run;
- only the Rust control API receives PostgreSQL credentials; the ServerApp gets a unique artifact path and training nodes get neither;
- no algorithm formula is duplicated in Python;
- Flower-specific records do not leak into the core contracts.

Suggested Codex prompt:

> Consult the current official Flower quickstart, Docker Compose, and isolation-mode documentation. Implement flower-visible mode using the repository's existing training and Rust aggregation functions. First prove simulation equivalence, then add a long-lived Compose federation with explicit manifest-backed SuperNodes and `subprocess` isolation. Give PostgreSQL credentials only to the Rust control API, give the ServerApp only its unique artifact path, and add an equivalence test against the local simulator on synthetic updates. Do not add SecAgg+ yet.

## Phase 5 — Rust control API and persistence

Read: `schemas/openapi.yaml`, `docs/05-api-and-event-contracts.md`.

Tasks:

- add PostgreSQL/SQLx migrations and a Docker Compose service compatible with OrbStack;
- persist experiments and process state;
- write resolved config files;
- spawn one `local-research` runner through an argument array, never a shell string;
- submit/cancel Flower runs against the existing SuperLink and persist `flower_run_id` separately from the project UUID `run_id`;
- capture stdout/stderr and parse JSONL incrementally;
- reconcile orphaned processes/runs on startup;
- implement metrics/client/sample endpoints.

Implementation status (July 2026): PostgreSQL migrations, loopback-only Compose service, durable compare-and-set lifecycle, explicit-argument local supervision, executable/argument/birth-time-verified artifact-scoped orphan stop requests, server-only Flower registration, submit/cancel/status reconciliation with durable start compensation and retained live retries, and safe filesystem artifact projections are implemented. Isolated SQLx tests cover restart durability and constraints; API integration tests use a stub process and stub Flower boundary, including persisted and initially untracked cancellation retries. The API-backed dashboard consumes the validated contract, and live authenticated visible TDAW, visible FedAvg, SecAgg+ FedAvg, and external-process submissions complete with verified artifacts and API projections.

Acceptance:

- create/start/stop/get/list works across API restarts;
- invalid configs return structured 4xx errors;
- path traversal and shell injection attempts are rejected;
- one experiment process cannot overwrite another run directory;
- Flower start/stop does not create, destroy, or restart SuperNodes;
- the control API does not receive the Docker Engine socket;
- API tests use an isolated temporary PostgreSQL database and a stub child process;
- Flower lifecycle tests use a stub run-submission boundary rather than Docker;
- local PostgreSQL binds only to loopback, persists through a named Docker volume, and becomes healthy before the API starts.

Suggested Codex prompt:

> Implement durable experiment lifecycle in crates/control-api using PostgreSQL/SQLx and the OpenAPI draft. Provide a standard Docker Compose PostgreSQL service that works with OrbStack, keep control metadata in PostgreSQL and run artifacts on disk, and supervise one local runner through explicit args. The control API alone receives PostgreSQL credentials; it passes only a unique artifact path to runner boundaries. For Flower modes, submit/cancel runs against the already-running federation without exposing the Docker Engine socket. Add integration tests with an isolated PostgreSQL database, a stub local process, and a stub Flower submission boundary. Do not connect the frontend until API contracts pass.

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

Implementation status (July 2026): the combined Flower application dispatches registered `flower-secaggplus` runs through the official `SecAggPlusWorkflow`/`secaggplus_mod` contract while preserving the shared MNIST model, data, training, and attack functions. Aggregate-only artifacts omit client decisions, detector/oracle evidence, and TDAW calls; they record protocol stage walls and server-observed Flower record payload estimates. A paired authenticated visible FedAvg/SecAgg+ run completed on the five-node federation. It is a one-round deployment/observability check, not a temporal result; its communication figures exclude transport framing and must not be presented as wire bytes. Exact evidence is in `docs/results/flower-deployment.md`.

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

Implementation status (July 2026): the frozen IID on-off sign-flip matrix completed all 12
FedAvg/fingerprint-only/EMA/full cells with zero failures at Git commit
`ba301b469925b1192ea71a93c6dc08d4b179535d`. The verified experiment-source fingerprint is
`1244683830a30ab1f58aff44e8b9ec078593fba5402a5ea445064a87e064b85d`; generated CSV, Markdown,
and SVG outputs with sample standard deviations and three-seed Student-t confidence intervals are
committed under `docs/results/final-temporal`. The earlier nine-case P1 coverage sweep remains
separate historical evidence.

Acceptance:

- no hand-edited result numbers;
- plot generation is scripted;
- final claims match the configured threat model;
- failed runs are reported rather than silently removed;
- report distinguishes model utility, robustness, privacy, and systems cost.
