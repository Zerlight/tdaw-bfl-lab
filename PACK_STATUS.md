# Startup pack status

Generated for the NUS summer workshop prototype. This file separates **present source code** from **verified behavior** so Codex does not assume more than has been tested.

## Present in this pack

- Architecture, threat model, algorithm formulas, experiment plan, event/API contracts, UI specification, ADRs, and phased Codex prompts.
- Pure Rust TDAW core source with deterministic unit tests.
- PyO3/maturin bridge source exposing TDAW and robust baseline aggregation.
- Single-process Python MNIST runner with deterministic partitions, attacks, server validation, events, summaries, and baseline selection.
- Implemented Flower visible-update adapter and a separate aggregate-only Flower SecAgg+ FedAvg comparison on the documented long-lived Compose federation, with default `subprocess` isolation and a separately measured external `process` profile.
- Durable Rust Axum control API with PostgreSQL/SQLx lifecycle metadata, local-process supervision, Flower submission boundaries, and filesystem artifact queries.
- API-backed Next.js dashboard using SWR, ECharts, React Hook Form, Zod, TanStack Table only, and generated coss UI source components.
- mise tasks, committed lockfiles, example configs, schemas, CI scaffold, and repository validation script.

`PACK_MANIFEST.json` records the original generated startup pack. It is provenance, not a live manifest after target-machine bootstrap and coss generation; Git and the committed lockfiles are the working-tree source of truth.

## Verified in the artifact-build environment

- `python scripts/validate_pack.py` passes.
- Python source compiles.
- Python unit/integration tests pass for configuration, attacks, partitioning, model-vector handling, local training, and detector metrics.

## Not verified in the artifact-build environment

- Rust compilation, Clippy, and Rust unit tests: the build environment did not contain Cargo/Rust.
- PyO3 extension build and the five-round MNIST smoke run: these require the pinned Rust/Python toolchain and MNIST download.
- pnpm install, Next.js typecheck/lint/build, and coss registry generation: dependencies were not installed in the build environment.
- Flower execution and the multi-container Deployment Runtime federation were not available in the original artifact-build environment; target-machine verification is recorded below.

## Verified on the target machine

On macOS arm64 under the pinned mise toolchain:

- frozen bootstrap and the PyO3 editable extension build pass;
- repository validation and environment doctor pass, including Flower, CPU-only PyTorch, torchvision, and the Rust bridge;
- Rust formatting, Clippy with warnings denied, workspace tests, and native core/API builds pass;
- Python formatting, Ruff, strict mypy, and the full Python test suite pass;
- Next.js formatting, ESLint, typecheck, and production build pass;
- the deterministic five-round MNIST sign-flip smoke experiment completes, records a clean Git commit and environment, and its six artifacts and 47 schema-valid events pass the automatic verifier;
- named data/model/training/attack seed streams reproduce the same partition, attacker, selections, model checksums, and scientific summary across companion runs, and the partition manifest records calibration class balance;
- the matched fingerprint-only, temporal-EMA, and full sign-flip ablations complete with distinct state paths and the declared detector, oracle, and timing fields;
- the paired nine-case malicious-fraction/non-IID sweep completes with nested attacker sets, matching partition-manifest hashes across each data level, checkpointed JSON/CSV summaries, and captured child logs;
- 564 fresh version `2.0.0` events from the matched ablations and sweep validate against `schemas/event.schema.json`, while historical version `1.0.0` events remain accepted.
- the separate frozen final temporal matrix completes all 12 FedAvg/fingerprint-only/EMA/full cells with zero failures at Git commit `ba301b469925b1192ea71a93c6dc08d4b179535d`; its experiment-source fingerprint is `1244683830a30ab1f58aff44e8b9ec078593fba5402a5ea445064a87e064b85d`, and verified CSV, Markdown, and SVG outputs are committed under `docs/results/final-temporal`;
- the Flower adapter passes real-`Message` synthetic aggregate equivalence, manifest identity, ClientApp, ServerApp, artifact, and in-process simulation tests against the shared local/Rust aggregation path;
- the CPU-only Flower images install the non-development app from the committed lock and import Flower 1.32.1, PyTorch 2.13.0+cpu, and the server-side Rust extension; the current authenticated default topology reaches 11 healthy services with exactly 10 online SuperNodes, while the recorded external `process` acceptance evidence remains the earlier five-node/12-service condition and the current 22-service process topology must be measured separately before making new performance claims;
- the authenticated readiness boundary covers provisioning, topology/map/key/registration/live-node/Compose joins and rejects PostgreSQL credentials, Docker Engine access, identity drift, offline nodes, unsafe identity reset, or server-only SuperNode mounts;
- `flwr build --app apps/federation` packages a valid format-1 FAB with the selected MIT License and the Flower 1.32.1-compatible dependency range;
- authenticated control-API submissions complete for visible TDAW, paired visible FedAvg/SecAgg+ FedAvg under default `subprocess` isolation, and visible FedAvg under external `process` isolation; all mode-specific artifacts and API projections pass verification;
- the control API's isolated SQLx store and HTTP/lifecycle integration suites pass against loopback PostgreSQL, including the aggregate-only mode's reuse of the existing long-lived-federation submission boundary, a sanitized stub child process, artifact-scoped cooperative orphan recovery, natural-exit and stop-result preservation, retryable start and terminal writes, durable local/Flower start compensation, retained untracked-submission retries, live JSONL-tail routing, and a stub Flower submit/cancel/status boundary;
- the standard PostgreSQL 18.4 Compose service binds to loopback, uses a named volume, and reaches healthy status under the local Docker/OrbStack-compatible workflow.
- the Phase 6 dashboard passes Prettier, ESLint, TypeScript, and the Next.js production build; a contract-faithful loopback fixture verifies draft creation, start/stop lifecycle mutations, terminal polling shutdown, forward-compatible historical records, list/detail/compare flows, chart and table rendering, and 390-pixel responsive layouts without page-level horizontal overflow.
- the aggregate-only Flower SecAgg+ path completes the official four protocol stages in both the isolated gate and the authenticated five-node deployment, emits no client decisions or detector/oracle evidence, verifies its private attacker-reproducibility artifact without exposing it through the API, and reports centralized utility plus stage and Flower-record payload costs; its config/contracts, Rust API projection, dashboard views, Flower FAB build, and arithmetic-invariant regressions pass.

The target-machine setup baseline, earlier P1 experiment-coverage slice, final 12-run matrix, Flower adapter/runtime infrastructure, control lifecycle, dashboard integration, aggregate-only comparison, and both isolation profiles are verified within their documented boundaries. The deployment observations are single-round local acceptance checks, and SecAgg+ communication values count Flower record payloads with transport framing excluded; they are not production latency or wire-byte claims. See [the final temporal analysis](docs/results/final-temporal/tables.md) and [the Flower deployment record](docs/results/flower-deployment.md).

## Current verification entry points

Run the repository-wide checks through mise:

```bash
mise run doctor
mise run check
mise run run-smoke
```

The final matrix remains reproducible with `mise run run-final-matrix`, followed by
`mise run analyze-final-matrix -- <matrix-directory>`. Record any necessary version deviation in
`DECISIONS.md` before changing pinned toolchain or package versions.
