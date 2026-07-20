# Federation/training package

The first executable is a **local logical-client simulator**. It preserves client/server interfaces while running in one process and remains the scientific reference. The Flower `ClientApp`/`ServerApp` adapter under `src/tdaw_fl/flower/` supports two separate experiment modes: `flower-visible` reuses the Rust-backed visible-update aggregation path, while `flower-secaggplus` uses Flower's official `SecAggPlusWorkflow` as an aggregate-only FedAvg comparison.

The Flower deployment is a long-lived Docker Compose federation compatible with OrbStack and Docker Engine: one pinned SuperLink plus 10 manifest-backed SuperNodes. Visible experiments select a prefix of 2 through 10 nodes, while SecAgg+ selects 3 through 10. The default profile explicitly uses Flower `subprocess` isolation, so the SuperLink and every SuperNode auto-start a colocated SuperExec. The optional authenticated `process` profile externalizes one server SuperExec and one client SuperExec per SuperNode as a distinct deployment condition. Infrastructure containers persist across rounds and runs in both profiles.

All role-specific deployment images install the non-development application from the committed CPU-only `uv.lock`; only server-side images include the Rust aggregation extension, and the Ray simulation extra is intentionally absent. Before submission, the readiness CLI joins the selected checked-in topology with the materialized transport map, registered public keys and node IDs, resolved authenticated Compose configuration, and exact online node set.

The package is MIT-licensed. Flower FAB format 1 packages the full text from this directory's `LICENSE` file. Validate the application bundle from the repository root with:

```bash
uv run --project apps/federation --locked flwr build --app apps/federation
```

The server maps each reply's observed Flower source node ID through an out-of-band deployment map to a stable zero-padded logical ID such as `client-00`. Because Flower does not expose a SuperNode's `node-config` through the server-side node listing, the strong mapping uses TLS, one registered P-384 key per manifest node, persistent SuperLink state, and the matching explicit `partition-id`. It never trusts a client-reported ID, metric, container name, or Compose ordinal.

Training nodes never connect to PostgreSQL and never mount the run registry or server artifact directory. They receive the global model and run configuration through Flower. Visible mode returns model deltas, sample counts, and bounded metrics, including client-reported task startup, training, attack-injection, serialization, and total wall timings. These diagnostics are never detector or aggregation inputs. SecAgg+ mode returns the full locally trained model and sample count through the secure protocol with an empty client metric record; only server-observed aggregate protocol stages are recorded. The ServerApp alone consumes its explicit absolute artifact path from the read-only control-plane registry and emits JSONL events, summaries, and other run artifacts.

```bash
uv sync --project apps/federation --all-groups --locked
uv run --project apps/federation --locked \
  maturin develop --locked --manifest-path crates/tdaw-py/Cargo.toml
uv run --project apps/federation --locked \
  tdaw-local --config configs/smoke.toml \
  --event-schema schemas/event.schema.json
```

Run output is written under `.data/runs/` unless the config overrides it.

Before starting the federation, prove deterministic local/Flower aggregate equivalence:

```bash
mise run bridge-build
uv run --project apps/federation --locked pytest \
  -c apps/federation/pyproject.toml \
  apps/federation/tests/test_flower_strategy.py::test_real_messages_match_shared_visible_aggregation
```

The focused secure-comparison gate runs all four official SecAgg+ stages with three persistent in-process clients and verifies the aggregate-only artifact bundle:

```bash
uv run --project apps/federation --locked pytest \
  -c apps/federation/pyproject.toml \
  apps/federation/tests/test_flower_secaggplus.py
```

See [`deploy/flower/README.md`](../../deploy/flower/README.md) for the pinned images, 10-node topology, Compose commands, authenticated node provisioning, readiness check, deployment evidence, and filesystem boundary.
