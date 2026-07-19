# Startup pack status

Generated for the NUS summer workshop prototype. This file separates **present source code** from **verified behavior** so Codex does not assume more than has been tested.

## Present in this pack

- Architecture, threat model, algorithm formulas, experiment plan, event/API contracts, UI specification, ADRs, and phased Codex prompts.
- Pure Rust TDAW core source with deterministic unit tests.
- PyO3/maturin bridge source exposing TDAW and robust baseline aggregation.
- Single-process Python MNIST runner with deterministic partitions, attacks, server validation, events, summaries, and baseline selection.
- Implemented Flower visible-update adapter and a separate aggregate-only Flower SecAgg+ FedAvg comparison on the documented long-lived Compose federation.
- Durable Rust Axum control API with PostgreSQL/SQLx lifecycle metadata, local-process supervision, Flower submission boundaries, and filesystem artifact queries.
- API-backed Next.js dashboard using SWR, ECharts, React Hook Form, Zod, TanStack Table only, and generated coss UI source components.
- mise tasks, committed lockfiles, example configs, schemas, CI scaffold, and repository validation script.

`PACK_MANIFEST.json` records the original generated startup pack. It is provenance, not a live manifest after target-machine bootstrap and coss generation; Git and the committed lockfiles are the working-tree source of truth.

## Verified in the artifact-build environment

- `python scripts/validate_pack.py` passes.
- Python source compiles.
- Twelve Python unit/integration tests pass for configuration, attacks, partitioning, model-vector handling, local training, and detector metrics.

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
- Python formatting, Ruff, strict mypy, and all 225 tests pass;
- Next.js formatting, ESLint, typecheck, and production build pass;
- the deterministic five-round MNIST sign-flip smoke experiment completes, records a clean Git commit and environment, and its six artifacts and 47 schema-valid events pass the automatic verifier;
- named data/model/training/attack seed streams reproduce the same partition, attacker, selections, model checksums, and scientific summary across companion runs, and the partition manifest records calibration class balance;
- the matched fingerprint-only, temporal-EMA, and full sign-flip ablations complete with distinct state paths and the declared detector, oracle, and timing fields;
- the paired nine-case malicious-fraction/non-IID sweep completes with nested attacker sets, matching partition-manifest hashes across each data level, checkpointed JSON/CSV summaries, and captured child logs;
- 564 fresh version `2.0.0` events from the matched ablations and sweep validate against `schemas/event.schema.json`, while historical version `1.0.0` events remain accepted.
- the Flower adapter passes real-`Message` synthetic aggregate equivalence, manifest identity, ClientApp, ServerApp, artifact, and in-process simulation tests against the shared local/Rust aggregation path;
- both CPU-only Flower images install the non-development app from the committed lock and import Flower 1.32.1, PyTorch 2.13.0+cpu, and the server-side Rust extension; the insecure smoke federation reaches six healthy services with exactly five online SuperNodes;
- the authenticated readiness boundary has 22 focused tests covering the topology/map/key/registration/live-node/Compose join and rejects PostgreSQL credentials, Docker Engine access, identity drift, offline nodes, or server-only SuperNode mounts;
- `flwr build --app apps/federation` packages a valid format-1 FAB with the selected MIT License and the Flower 1.32.1-compatible dependency range; authenticated run submission remains a Phase 5 control-plane acceptance check.
- the control API's 3 isolated SQLx store tests and 13 HTTP/lifecycle integration tests pass against loopback PostgreSQL, including the aggregate-only mode's reuse of the existing long-lived-federation submission boundary, a sanitized stub child process, artifact-scoped cooperative orphan recovery, natural-exit and stop-result preservation, retryable start and terminal writes, durable local/Flower start compensation, retained untracked-submission retries, live JSONL-tail routing, and a stub Flower submit/cancel/status boundary;
- the standard PostgreSQL 18.4 Compose service binds to loopback, uses a named volume, and reaches healthy status under the local Docker/OrbStack-compatible workflow.
- the Phase 6 dashboard passes Prettier, ESLint, TypeScript, and the Next.js production build; a contract-faithful loopback fixture verifies draft creation, start/stop lifecycle mutations, terminal polling shutdown, forward-compatible historical records, list/detail/compare flows, chart and table rendering, and 390-pixel responsive layouts without page-level horizontal overflow.
- the aggregate-only Flower SecAgg+ path completes the official four protocol stages with three persistent in-process clients, emits no client decisions or detector/oracle evidence, verifies its private attacker-reproducibility artifact without exposing it through the API, and reports centralized utility plus stage and Flower-record payload costs; its config/contracts, Rust API projection, dashboard views, Flower FAB build, and arithmetic-invariant regressions pass.

The target-machine setup baseline, priority P1 experiment-coverage slice, Flower adapter/runtime infrastructure, Phase 5 control lifecycle, Phase 6 dashboard integration, and Phase 7 aggregate-only adapter are verified through their deterministic and isolated boundaries. A paired live authenticated Flower-visible/SecAgg+ deployment run remains tracked in `TASKS.md`; no production or wire-level overhead claim is made from the in-process gate.

## First Codex objective

Complete Phase 0 from `docs/07-codex-execution-plan.md` by fixing build/setup defects only and generating the lockfiles. Then run the existing local vertical-slice readiness checks on the target machine:

```bash
mise run bootstrap
mise run doctor
mise run test-core
mise run run-smoke
mise run web-lint
mise run web-typecheck
```

Record any necessary version deviation in `DECISIONS.md` before changing pinned toolchain or package versions.
