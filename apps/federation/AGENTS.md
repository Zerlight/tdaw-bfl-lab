# federation app instructions

This package owns data, models, local training, attack injection, simulator orchestration, and the Flower adapter.

- Keep the local simulator and Flower mode on the same model/train/attack functions.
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
