# TDAW-BFL Lab

A workshop-scale research platform for **temporal-difference adaptive weighting in Byzantine-robust collaborative learning**.

The platform simulates multiple MNIST clients that train locally and send model updates to a centralized server. The server computes low-dimensional update fingerprints, tracks client behavior over rounds, assigns adaptive weights, clips/aggregates accepted updates, and updates a global model. The algorithmic path is implemented in Rust; PyTorch and Flower remain in Python; experiments are controlled through a Rust API and inspected through a Next.js dashboard.

> The default configuration is deliberately **not privacy-preserving secure aggregation**. The server sees individual client updates so it can validate, fingerprint, and weight them. Flower SecAgg+ is retained as a later comparison mode because it hides individual updates from the server.

## Read this first

1. `CODEX_START_HERE.md` — operating brief for Codex.
2. `PACK_STATUS.md` — what is present, verified, and still unverified.
3. `AGENTS.md` — repository rules and definition of done.
4. `docs/00-project-brief.md` through `docs/07-codex-execution-plan.md`.
5. `TASKS.md` — prioritized implementation backlog.

## Proposed vertical slice

```text
MNIST partitions
    -> local PyTorch training
    -> per-client model deltas
    -> Rust fingerprints + temporal trust + adaptive weights
    -> clipped weighted aggregation
    -> global model evaluation
    -> JSONL events
    -> Rust control API
    -> Next.js experiment dashboard
```

## Target execution topology

The deterministic `local-research` runner and the `flower-visible` adapter/deployment are implemented. Authenticated run submission through the durable control API remains priority P1 work.

`local-research` will remain the scientific reference: one Python process runs every logical client with deterministic selection, partitions, and seed streams. `flower-visible` will be the deployment comparison: a long-lived Docker Compose federation, compatible with OrbStack, contains one Flower SuperLink and one explicitly configured SuperNode per logical client. Under Flower's default `subprocess` isolation, the SuperLink and every SuperNode auto-start a SuperExec in the same container environment to manage run-scoped ServerApp/ClientApp processes. An optional full `process` profile will use one external server-side SuperExec plus one external client-side SuperExec per SuperNode when stronger runtime separation is being measured.

The control API will supervise one local runner or submit/cancel a run against the existing Flower federation. It will not create containers per round or receive the Docker Engine socket. Only the Rust control API will receive PostgreSQL credentials. The local runner or ServerApp will receive its unique artifact path and write resolved configs, JSONL events, summaries, and logs; training nodes will receive neither database credentials nor shared artifact write access.

## Quick start

```bash
mise trust
mise install
mise run bootstrap
mise run doctor
mise run run-smoke
```

In separate terminals:

```bash
mise run api
mise run web
```

The pack contains the Rust algorithm source, a verified local-process MNIST runner, the equivalent Flower visible-update adapter, a long-lived five-SuperNode Compose federation, and API/dashboard scaffolds. On the target macOS arm64 machine, the pinned toolchain, full repository check, Rust bridge, five-round smoke run, Flower synthetic equivalence gate, deployment images, and Compose health checks pass. Authenticated control-plane submission and dashboard integration remain staged. See `PACK_STATUS.md` for the exact verification record.

## Technology choices

| Layer | Choice |
|---|---|
| Algorithm core | Rust (`tdaw-core`) |
| Python bridge | PyO3 + maturin (`tdaw-py`) |
| Training | PyTorch, torchvision, MNIST |
| Federated orchestration | Flower; visible-update strategy first, SecAgg+ comparison later |
| Control plane | Rust, Axum; PostgreSQL/SQLx is the target metadata store, run locally with Docker Compose or OrbStack |
| Frontend | Next.js, React, SWR, coss UI, TanStack Table only, Apache ECharts |
| Toolchain | mise, uv, pnpm, Cargo |

## Research question

Does a history-aware weighting rule that reacts to the **change** in a client's anomaly score improve attack robustness and recovery behavior over current-round-only robust aggregation, without unacceptable accuracy loss, false-positive rejection, or runtime overhead?

## First experiment matrix

- 10 clients, 20–30 rounds, 1 local epoch, batch size 32.
- IID and Dirichlet non-IID partitions (`alpha = 1.0`, `0.3`).
- 0%, 20%, and 40% malicious clients.
- Attacks: sign flip/scaling, Gaussian update, and label flip.
- Aggregators: FedAvg, coordinate median, trimmed mean, fingerprint-only weighting, temporal EMA weighting, and full temporal-difference weighting.
- Metrics: clean accuracy/loss, attack success where applicable, TPR/FPR, malicious weight mass, honest rejection rate, update-distance diagnostics, wall-clock time, algorithm time, and approximate communication bytes.

The committed fingerprint-only, temporal-EMA, and full sign-flip configs form a matched ablation trio. After the smoke run is healthy, run the paired coverage matrix with:

```bash
mise run run-sweep
```

The sweep holds the base config fixed while crossing three malicious fractions (`0`, `0.2`, `0.4`) with IID, Dirichlet `alpha = 1.0`, and Dirichlet `alpha = 0.3`. It writes nine resolved runs and consolidated `summary.json` and `summary.csv` tables under `.data/sweeps/`.

## Important terminology

With multiple local mini-batches or local epochs, clients send **model deltas**, not literal per-batch gradients. The project may describe them as gradient proxies when comparing update directions, but reports and code should use precise terminology.

## License

First-party source code and documentation are available under the [MIT License](LICENSE). Third-party dependencies and vendored components retain their own terms; see [the license notice](LICENSE-NOTICE.md).
