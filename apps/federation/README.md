# Federation/training package

The first executable is a **local logical-client simulator**. It preserves client/server interfaces while running in one process, which is sufficient for rapid algorithm work. A current Flower `ClientApp`/`ServerApp` adapter is staged under `src/tdaw_fl/flower/`.

The target `flower-visible` deployment is a long-lived Docker Compose federation compatible with OrbStack: one SuperLink plus one explicitly configured SuperNode per logical client. The server maps each reply's observed Flower source node ID through the run's deployment/partition mapping to a stable zero-padded logical ID such as `client-00`; it never trusts a client-reported ID or uses a container name/replica ordinal. Under Flower's default `subprocess` isolation, the SuperLink and every SuperNode auto-start a SuperExec in the same container environment. An optional full `process` profile externalizes one server-side SuperExec and one client-side SuperExec per SuperNode. Infrastructure containers persist across rounds and runs rather than being created per client per round; TDAW history remains scoped to the project run.

Training nodes never connect to PostgreSQL and never mount the server run directory. They receive the global model and run configuration through Flower, then return model deltas, sample counts, and bounded metrics; the ServerApp alone emits JSONL events, summaries, and other run artifacts.

```bash
uv sync --project apps/federation --all-groups
uv run --project apps/federation maturin develop --manifest-path crates/tdaw-py/Cargo.toml
uv run --project apps/federation tdaw-local --config configs/smoke.toml
```

Run output is written under `.data/runs/` unless the config overrides it.
