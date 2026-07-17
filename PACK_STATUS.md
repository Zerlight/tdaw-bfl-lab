# Startup pack status

Generated for the NUS summer workshop prototype. This file separates **present source code** from **verified behavior** so Codex does not assume more than has been tested.

## Present in this pack

- Architecture, threat model, algorithm formulas, experiment plan, event/API contracts, UI specification, ADRs, and phased Codex prompts.
- Pure Rust TDAW core source with deterministic unit tests.
- PyO3/maturin bridge source exposing TDAW and robust baseline aggregation.
- Single-process Python MNIST runner with deterministic partitions, attacks, server validation, events, summaries, and baseline selection.
- Staged Flower adapter boundary with explicit visible-update and SecAgg+ modes, plus a documented long-lived Compose/SuperNode target topology.
- Rust Axum lifecycle API scaffold.
- Next.js dashboard scaffold using SWR, ECharts, React Hook Form, Zod, TanStack Table only, and generated coss UI source components.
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
- Flower adapter execution and the multi-container Deployment Runtime federation remain unimplemented and unverified; the single-process local reference is verified separately below.

## Verified on the target machine

On macOS arm64 under the pinned mise toolchain:

- frozen bootstrap and the PyO3 editable extension build pass;
- repository validation and environment doctor pass, including Flower, Ray, PyTorch, torchvision, and the Rust bridge;
- Rust formatting, Clippy with warnings denied, workspace tests, and native core/API builds pass;
- Python formatting, Ruff, strict mypy, and all 149 tests pass;
- Next.js formatting, ESLint, typecheck, and production build pass;
- the deterministic five-round MNIST sign-flip smoke experiment completes, records a clean Git commit and environment, and its six artifacts and 47 schema-valid events pass the automatic verifier;
- named data/model/training/attack seed streams reproduce the same partition, attacker, selections, model checksums, and scientific summary across companion runs, and the partition manifest records calibration class balance;
- the matched fingerprint-only, temporal-EMA, and full sign-flip ablations complete with distinct state paths and the declared detector, oracle, and timing fields;
- the paired nine-case malicious-fraction/non-IID sweep completes with nested attacker sets, matching partition-manifest hashes across each data level, checkpointed JSON/CSV summaries, and captured child logs;
- 564 fresh version `2.0.0` events from the matched ablations and sweep validate against `schemas/event.schema.json`, while historical version `1.0.0` events remain accepted.

The target-machine setup baseline and priority P1 experiment-coverage slice are verified. Remaining Flower, control API, dashboard, and SecAgg+ work stays tracked in `TASKS.md`.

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
