# federation app instructions

This package owns data, models, local training, attack injection, simulator orchestration, and the Flower adapter.

- Keep the local simulator and Flower mode on the same model/train/attack functions.
- Keep `local-research` as the deterministic single-process reference.
- Target a long-lived Flower Compose federation: one SuperLink and explicitly configured SuperNodes with stable manifest-backed client/partition identities. Do not create client containers per round.
- Use Flower `subprocess` isolation by default: SuperLink and each SuperNode auto-start a SuperExec in the same container environment. Treat a full `process` profile with external server-side and per-SuperNode client-side SuperExec containers as optional and measured.
- Resolve server-observed Flower source node IDs through a run-scoped deployment/partition mapping to logical client IDs. Reject unknown, duplicate, or remapped identities; never trust a client-reported ID for TDAW history.
- Scope TDAW client history by project `run_id` so long-lived nodes cannot carry trust across experiments.
- Never give a training node PostgreSQL credentials or write access to the server run directory. The local runner/ServerApp receives only its unique artifact path.
- Derive every random stream from the run seed plus a named purpose/round/client key.
- Do not pass malicious ground-truth labels to Rust scoring.
- Never implement a second authoritative TDAW formula in Python.
- Model deltas are one-dimensional contiguous `float64` NumPy arrays at the Rust boundary.
- Persist the resolved configuration and partition manifest before round 1.
- Do not log complete update vectors.
- Keep MNIST MLP as the default; no hard models.
- Use current official Flower templates/docs when implementing `flower/`; do not rely on stale remembered APIs.
- Under SecAgg+, disable per-client server scoring instead of trusting client-reported evidence.

Commands:

```bash
uv run --project apps/federation pytest
uv run --project apps/federation ruff check .
uv run --project apps/federation mypy src
uv run --project apps/federation tdaw-local --config configs/smoke.toml
```
