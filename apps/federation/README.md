# Federation/training package

The first executable is a **local logical-client simulator**. It preserves client/server interfaces while running in one process, which is sufficient for rapid algorithm work. A current Flower `ClientApp`/`ServerApp` adapter is staged under `src/tdaw_fl/flower/`.

```bash
uv sync --project apps/federation --all-groups
uv run --project apps/federation maturin develop --manifest-path crates/tdaw-py/Cargo.toml
uv run --project apps/federation tdaw-local --config configs/smoke.toml
```

Run output is written under `.data/runs/` unless the config overrides it.
