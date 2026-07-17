# Implementation backlog

Status markers: `[ ]` not started, `[-]` in progress, `[x]` complete.

## P0 — establish the scientific vertical slice

- [ ] Run `mise run bootstrap` on the target development machine and commit generated lockfiles (`uv.lock`, `pnpm-lock.yaml`, `Cargo.lock`).
- [ ] Run and fix `cargo test -p tdaw-core`; add missing deterministic edge-case tests.
- [-] Verify and fix the implemented local MNIST simulator in `apps/federation/src/tdaw_fl/local_sim.py` under the pinned toolchain.
- [x] Make the PyO3 bridge the default path for `aggregation.method = "tdaw"`; fail clearly if it is unavailable.
- [-] Event and summary emission are implemented; validate produced events during the first smoke run.
- [x] Implement FedAvg, coordinate median, and trimmed mean baselines against the same update batch.
- [ ] Verify a five-round sign-flip smoke experiment and capture expected qualitative behavior in `docs/results/smoke.md`.

## P1 — complete experiment coverage

- [x] Add Gaussian/random-update and label-flip attacks.
- [x] Add deterministic IID and Dirichlet partition manifests.
- [ ] Add current-round fingerprint-only and temporal-EMA ablations.
- [ ] Compute detection TPR/FPR, honest rejection rate, malicious weight mass, and oracle honest-mean distance.
- [ ] Separate model training, server validation, fingerprinting, weighting, aggregation, serialization, and bridge timings.
- [ ] Add experiment sweep scripts for malicious fractions and non-IID levels.

## P1 — Flower visible-update mode

- [ ] Generate a fresh official Flower PyTorch quickstart in a temporary directory and port its current `ClientApp`/`ServerApp` conventions into `apps/federation/src/tdaw_fl/flower/`.
- [ ] Keep local training and attack functions shared with the local simulator.
- [ ] Implement a custom strategy that receives individual `ArrayRecord` updates and delegates decisions to Rust.
- [ ] Confirm local-process and Flower-visible runs produce equivalent aggregate updates on a synthetic deterministic round.
- [ ] Document platform constraints, especially Ray/WSL considerations.

## P1 — control API and dashboard

- [ ] Replace the control API in-memory store with SQLite/SQLx migrations.
- [ ] Persist experiment configs, lifecycle, event file path, summary, and process exit status.
- [ ] Spawn and stop simulator/Flower processes safely without shell interpolation.
- [ ] Parse JSONL incrementally and expose paginated metrics/client-decision endpoints.
- [ ] Initialize coss UI with `mise run coss-init`, review the generated component/license diff, and replace temporary primitives.
- [ ] Connect the dashboard to the API with SWR polling.
- [ ] Implement experiment form, status cards, accuracy/loss charts, timing charts, digit samples, and TanStack client table.
- [ ] Add a two-run comparison screen.

## P2 — strict/privacy comparison

- [ ] Add a Flower SecAgg+ profile using the official workflow/mod example.
- [ ] Disable server-side per-client fingerprinting in SecAgg+ mode and label resulting metrics accordingly.
- [ ] Compare runtime and communication overhead against visible-update Flower mode.
- [ ] Document, rather than solve, the cryptographic gap between secure aggregation and per-client Byzantine filtering.

## P2 — workshop deliverables

- [ ] Freeze a small experiment matrix and run at least three seeds per condition.
- [ ] Produce plots with confidence intervals or clearly stated spread statistics.
- [ ] Write limitations: MNIST simplicity, server root-data assumption, adaptive attacker limits, and lack of privacy in default mode.
- [ ] Prepare the final report structure from `docs/10-research-report-outline.md`.
- [ ] Select and add a repository-wide license before publication.
