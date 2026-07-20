# Implementation backlog

Status markers: `[ ]` not started, `[-]` in progress, `[x]` complete. `P0`, `P1`, and `P2` are backlog priorities; execution phases are defined only in `docs/07-codex-execution-plan.md`.

## Priority P0 — establish the scientific vertical slice

- [x] Run `mise run bootstrap` on the target development machine and commit generated lockfiles (`uv.lock`, `pnpm-lock.yaml`, `Cargo.lock`).
- [x] Finish and verify the Phase 1 Rust core: fingerprints, robust statistics, temporal weighting, capped normalization, clipping, robust baselines, and deterministic edge cases.
- [x] Verify and fix the implemented local MNIST simulator in `apps/federation/src/tdaw_fl/local_sim.py` under the pinned toolchain.
- [x] Make the PyO3 bridge the default path for `aggregation.method = "tdaw"`; fail clearly if it is unavailable.
- [x] Event and summary emission are implemented; validate produced events during the first smoke run.
- [x] Enforce strict local-run configuration/JSON boundaries and automatically verify smoke artifacts against the event schema.
- [x] Implement FedAvg, coordinate median, and trimmed mean baselines against the same update batch.
- [x] Verify a five-round sign-flip smoke experiment and capture expected qualitative behavior in `docs/results/smoke.md`.

## Priority P1 — complete experiment coverage

- [x] Add Gaussian/random-update and label-flip attacks.
- [x] Add deterministic IID and Dirichlet partition manifests.
- [x] Add current-round fingerprint-only and temporal-EMA ablations.
- [x] Compute detection TPR/FPR, honest rejection rate, malicious weight mass, and oracle honest-mean distance.
- [x] Separate model training, server validation, fingerprinting, weighting, aggregation, serialization, and bridge timings.
- [x] Add experiment sweep scripts for malicious fractions and non-IID levels.

## Priority P1 — Flower visible-update mode

- [x] Generate a fresh official Flower PyTorch quickstart in a temporary directory and port its current `ClientApp`/`ServerApp` conventions into `apps/federation/src/tdaw_fl/flower/`.
- [x] Keep local training and attack functions shared with the local simulator.
- [x] Implement a custom strategy that receives individual `ArrayRecord` updates and delegates decisions to Rust.
- [x] Confirm local-process and Flower-visible runs produce equivalent aggregate updates on a synthetic deterministic round.
- [x] Add a long-lived Docker Compose federation with a pinned SuperLink and one explicitly configured SuperNode per logical client; derive stable zero-padded `client-00`-style IDs from the provisioned `node-config` partition and run-scoped transport manifest.
- [x] Use Flower `subprocess` isolation by default.
- [x] Resolve server-observed `Message.metadata.src_node_id` through the run's deployment/partition mapping to a logical `client_id`; fail on unknown, duplicate, or remapped identities and scope TDAW history by project `run_id`.
- [x] Give PostgreSQL credentials only to the Rust control API; give the local runner/ServerApp only its unique artifact path and keep both away from training-node containers.
- [x] Document platform constraints, especially Ray/WSL considerations.
- [x] Install deployment dependencies from the committed CPU-only `uv.lock`, satisfy FAB format 1's Flower-version lower-bound rule, and validate the authenticated topology/map/key/live-node/Compose join with tested code.
- [x] Select MIT as the repository license, declare it in `apps/federation/pyproject.toml`, and include the full text in the Flower app root so FAB format 1 can package the app.

## Priority P1 — control API and dashboard

- [x] Replace the control API in-memory store with PostgreSQL/SQLx migrations and a Docker Compose service compatible with OrbStack.
- [x] Persist experiment configs, lifecycle revisions, artifact paths, execution identities, failures, and process exit status; keep summaries and events on disk.
- [x] Spawn and stop one local simulator process safely without shell interpolation.
- [x] Atomically write the server-only Flower run registration with a control-plane-derived artifact path and submit/cancel through a stub-tested long-lived-federation boundary without Docker Engine access or per-run containers.
- [x] Complete one live authenticated end-to-end Flower run through the control API.
- [x] Parse JSONL incrementally and expose bounded metrics/client-decision/sample/artifact endpoints.
- [x] Initialize coss UI, review the generated component/license diff, and replace temporary primitives.
- [x] Connect the dashboard to the API with SWR polling.
- [x] Implement experiment form, status cards, accuracy/loss charts, timing charts, digit samples, and TanStack client table.
- [x] Add a two-run comparison screen.

## Priority P2 — strict/privacy comparison

- [x] Add and measure the optional full Flower `process`-isolation profile as a separate deployment condition.
- [x] Add a Flower SecAgg+ profile using the official workflow/mod example.
- [x] Disable server-side per-client fingerprinting in SecAgg+ mode and label resulting metrics accordingly.
- [x] Instrument SecAgg+ stage runtime and Flower record-payload overhead against a paired plain-model estimate.
- [x] Execute and report a paired authenticated Flower-visible/SecAgg+ deployment run.
- [x] Document, rather than solve, the cryptographic gap between secure aggregation and per-client Byzantine filtering.

## Priority P2 — workshop deliverables

- [x] Freeze a small experiment matrix and run at least three seeds per condition.
- [x] Produce plots with confidence intervals or clearly stated spread statistics.
- [x] Write limitations: MNIST simplicity, server root-data assumption, adaptive attacker limits, and lack of privacy in default mode.
- [x] Prepare the final report structure from `docs/10-research-report-outline.md`.
- [x] Select and add the repository-wide MIT License before publication.
