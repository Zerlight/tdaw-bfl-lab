# Startup pack status

Generated for the NUS summer workshop prototype. This file separates **present source code** from **verified behavior** so Codex does not assume more than has been tested.

## Present in this pack

- Architecture, threat model, algorithm formulas, experiment plan, event/API contracts, UI specification, ADRs, and phased Codex prompts.
- Pure Rust TDAW core source with deterministic unit tests.
- PyO3/maturin bridge source exposing TDAW and robust baseline aggregation.
- Single-process Python MNIST runner with deterministic partitions, attacks, server validation, events, summaries, and baseline selection.
- Staged Flower adapter boundary with explicit visible-update and SecAgg+ modes.
- Rust Axum lifecycle API scaffold.
- Next.js dashboard scaffold using SWR, ECharts, React Hook Form, Zod, and TanStack Table only.
- mise tasks, example configs, schemas, CI scaffold, and repository validation script.

## Verified in the artifact-build environment

- `python scripts/validate_pack.py` passes.
- Python source compiles.
- Twelve Python unit/integration tests pass for configuration, attacks, partitioning, model-vector handling, local training, and detector metrics.

## Not verified in the artifact-build environment

- Rust compilation, Clippy, and Rust unit tests: the build environment did not contain Cargo/Rust.
- PyO3 extension build and the five-round MNIST smoke run: these require the pinned Rust/Python toolchain and MNIST download.
- pnpm install, Next.js typecheck/lint/build, and coss registry generation: dependencies were not installed in the build environment.
- Flower execution: intentionally staged until the local vertical slice is verified with the current official Flower template.

## First Codex objective

Run Phase 0 from `docs/07-codex-execution-plan.md`, fix build/setup defects only, generate lockfiles, and make the following pass on the target machine:

```bash
mise run bootstrap
mise run doctor
cargo test -p tdaw-core
mise run run-smoke
pnpm --dir apps/web lint
pnpm --dir apps/web typecheck
```

Record any necessary version deviation in `DECISIONS.md` before changing pinned toolchain or package versions.
