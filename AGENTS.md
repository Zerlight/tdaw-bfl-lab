# AGENTS.md

## Project intent

This repository supports a short NUS summer workshop study of temporal/history-aware adaptive weighting for Byzantine-robust collaborative MNIST training. Optimize for a clear experiment, reproducibility, and interpretable results—not maximum feature count.

## Required reading order

1. `CODEX_START_HERE.md`
2. `PACK_STATUS.md`
3. `docs/00-project-brief.md`
4. `docs/01-architecture.md`
5. `docs/02-algorithm-spec.md`
6. `docs/03-threat-model.md`
7. `docs/04-experiment-plan.md`
8. `docs/05-api-and-event-contracts.md`
9. `docs/07-codex-execution-plan.md`
10. The nearest nested `AGENTS.md` for the directory being edited

## Non-negotiable architecture rules

- The initial research mode exposes individual client model deltas to the server.
- Do not claim secure aggregation, client privacy, or production security in that mode.
- Flower SecAgg+ is a separate aggregate-only experiment mode because it prevents server inspection of individual updates.
- Keep `local-research` as the deterministic single-process reference. In `flower-visible`, use a long-lived Flower federation with one SuperLink and explicitly configured SuperNodes; do not create or destroy client containers per round.
- Prefer Flower's default `subprocess` isolation for the workshop deployment: the SuperLink and every SuperNode auto-start a SuperExec in the same container environment. A full `process` profile with one external server-side SuperExec and one external client-side SuperExec per SuperNode is optional and must be measured separately.
- Only the Rust control API receives PostgreSQL credentials. Local runner/ServerApp processes receive a unique run-artifact path. Training nodes receive global model/run configuration and return model deltas, sample counts, and bounded metrics; they receive neither database credentials nor artifact write access.
- Do not mount the Docker Engine socket into the control API. The API may supervise one local runner process or submit/cancel a run against an already-running Flower federation.
- Custom fingerprinting, scoring, temporal state, weighting, clipping, and aggregation logic belongs in `crates/tdaw-core`.
- Python may orchestrate and convert tensors, but must not become the authoritative duplicate implementation of TDAW.
- Use the term `model update` or `model delta`; use `gradient` only when mathematically justified.
- The default model is a small MNIST MLP. Do not add transformers or large datasets.
- The frontend uses Next.js, React, SWR, coss UI, ESLint, Apache ECharts, and TanStack Table. No other TanStack product is allowed.
- Use mise as the documented entry point for setup and common tasks.

## Repository map

- `crates/tdaw-core`: pure Rust algorithms and tests.
- `crates/tdaw-py`: thin PyO3/maturin adapter; no algorithm policy.
- `crates/control-api`: experiment process/control API; target metadata storage is PostgreSQL through SQLx, run locally with Docker Compose or OrbStack.
- `apps/federation`: PyTorch/MNIST simulator and Flower adapter.
- `apps/web`: experiment dashboard.
- `configs`: committed reproducible experiment configurations.
- `schemas`: shared API/event/config contracts.
- `docs`: architecture, algorithm, threat model, experiment plan, and decisions.

## Engineering conventions

- Prefer deterministic functions with explicit configuration structs.
- Reject NaN/Inf updates before scoring or aggregation.
- Validate vector dimensions and non-empty accepted sets.
- Keep all per-client decisions explainable through component scores and reason codes.
- Never log complete model updates to JSONL, PostgreSQL, or the browser.
- Store timestamps in UTC and durations in milliseconds or microseconds with units in field names.
- Version event and configuration schemas.
- Record Git commit, resolved config, dependency/runtime versions, seed, client partition manifest hash, and malicious-client IDs for every run.
- Separate algorithm time from Python/Rust bridge conversion time and model-training time.
- PostgreSQL is the planned control-plane metadata store. Avoid additional persistence services until local run files and PostgreSQL are proven insufficient.

## Test expectations

For every algorithm change, cover at least:

- all-honest inputs;
- one sign-flip/scaled update;
- non-finite input rejection;
- dimension mismatch;
- no accepted client fallback;
- temporal deterioration and slow recovery;
- deterministic output for identical inputs/configuration.

For experiment changes, include a smoke test with a tiny synthetic or MNIST subset. Expensive matrices belong in scripts/configs, not normal CI.

## Commands

```bash
mise run doctor
mise run fmt
mise run lint
mise run test
mise run check
mise run run-smoke
```

Run targeted commands while iterating:

```bash
cargo test -p tdaw-core
uv run --project apps/federation pytest
pnpm --dir apps/web lint
pnpm --dir apps/web typecheck
```

## Dependency policy

Use existing dependencies first. New dependencies require a concrete need and must be documented in the relevant ADR or pull request description. Avoid overlapping state management, charting, table, validation, or process-control libraries.

## Definition of done

A task is done only when:

- behavior matches the relevant specification;
- deterministic tests pass;
- errors are surfaced with actionable messages;
- contracts and docs are updated;
- the change does not silently alter the threat model;
- the smoke configuration still runs or the reason it cannot is documented;
- no generated datasets, secrets, full updates, or large artifacts are committed.
