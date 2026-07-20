# TDAW-BFL Lab

A reproducible research lab for studying **history-aware adaptive weighting in Byzantine-robust federated learning**.

The project trains a small MNIST classifier across multiple logical clients, injects controlled model-poisoning attacks, and compares standard FedAvg with Temporal-Difference Adaptive Weighting (TDAW). The custom detection, trust, clipping, and aggregation path is implemented in Rust; PyTorch and Flower provide training and orchestration; a Rust control API and Next.js dashboard make experiments inspectable.

> [!IMPORTANT]
> The primary research modes are **not privacy-preserving**: they expose individual client model updates to the server and do not provide secure aggregation or production security. Flower SecAgg+ is implemented as a separate aggregate-only comparison and cannot run server-side TDAW scoring.

## Why this project exists

Current-round anomaly detectors can react quickly to obviously malicious model updates, but they ignore how a client's behavior changes over time. TDAW tests whether a small amount of client history can improve resistance to intermittent or on-off attacks without causing excessive rejection of honest clients.

For each submitted model delta, the server:

1. extracts an interpretable fingerprint from magnitude, direction, sign, temporal, and optional validation evidence;
2. normalizes client evidence with robust round statistics based on medians and median absolute deviations;
3. updates bounded client trust, penalizing deterioration faster than it rewards recovery;
4. rejects hard failures, assigns capped normalized weights, and clips accepted update norms;
5. aggregates the weighted model deltas and records explainable per-client decisions.

The study is deliberately narrow: it prioritizes a clear ablation, deterministic execution, and interpretable evidence over large models, broad benchmarks, or claims of universal Byzantine robustness.

## System overview

```mermaid
flowchart LR
  C["MNIST clients"] -->|"model deltas"| P["Python orchestration\nlocal runner or Flower"]
  P --> R["Rust TDAW core\nfingerprint · trust · weights · clipping"]
  R -->|"aggregate delta + decisions"| P
  P --> A["Versioned run artifacts\nJSONL · config · summaries"]
  A --> API["Rust control API"]
  API <--> DB[("PostgreSQL metadata")]
  UI["Next.js dashboard"] <--> API
```

Rust is the authoritative implementation of the custom algorithm. Python handles tensor conversion, PyTorch training, deterministic data partitioning, attack injection, and Flower integration without duplicating TDAW policy.

## Experiment modes

| Mode                | Runtime                                             | Server visibility                                                           | Intended use                                     |
| ------------------- | --------------------------------------------------- | --------------------------------------------------------------------------- | ------------------------------------------------ |
| `local-research`    | Deterministic single Python process                 | Individual client deltas and derived evidence                               | Scientific reference and final experiment matrix |
| `flower-visible`    | Long-lived Flower SuperLink and explicit SuperNodes | Individual client deltas and derived evidence                               | Deployment-equivalence and orchestration study   |
| `flower-secaggplus` | Flower `SecAggPlusWorkflow` and `secaggplus_mod`    | Aggregate model update, participant counts, utility, and protocol cost only | Privacy/observability trade-off comparison       |

The control API supervises one local runner or submits a run to an already-running Flower federation. The authenticated Docker fleet has 10 explicitly named SuperNodes; visible-update experiments choose 2 through 10 logical clients, while SecAgg+ experiments choose 3 through 10, using the matching prefix of that long-lived fleet. It never receives the Docker Engine socket. Only the control API receives PostgreSQL credentials; training nodes receive neither database credentials nor shared artifact-write access.

## What the repository contains

| Path                                       | Purpose                                                                                           |
| ------------------------------------------ | ------------------------------------------------------------------------------------------------- |
| [`crates/tdaw-core`](crates/tdaw-core)     | Pure Rust fingerprinting, robust statistics, temporal trust, weighting, clipping, and aggregation |
| [`crates/tdaw-py`](crates/tdaw-py)         | Thin PyO3/maturin bridge between NumPy and the Rust core                                          |
| [`crates/control-api`](crates/control-api) | Axum control API, experiment lifecycle, PostgreSQL metadata, and safe artifact projections        |
| [`apps/federation`](apps/federation)       | PyTorch/MNIST simulator, attacks, deterministic partitions, Flower apps, and artifact recording   |
| [`apps/web`](apps/web)                     | Next.js experiment runboard, round/client inspection, charts, and two-run comparison              |
| [`configs`](configs)                       | Committed smoke, deployment, ablation, and final-matrix configurations                            |
| [`schemas`](schemas)                       | Versioned experiment, event, and OpenAPI contracts                                                |
| [`deploy`](deploy)                         | PostgreSQL and long-lived Flower Docker Compose profiles                                          |
| [`docs`](docs)                             | Algorithm, architecture, threat model, experiment design, reports, and decisions                  |

## Main experimental result

The frozen study ran one IID, 10-client, 20-round on-off sign-flip workload across three seeds. It compared FedAvg, current-round fingerprint weighting, temporal EMA weighting, and full temporal-difference hysteresis. All 12 runs completed and passed artifact verification.

| Condition        | Final accuracy | Active-round malicious weight mass |
| ---------------- | -------------: | ---------------------------------: |
| FedAvg           |         79.52% |                             20.00% |
| Fingerprint only |         88.54% |                              0.18% |
| Temporal EMA     |         88.53% |                              0.34% |
| Full hysteresis  |         88.52% |                              0.22% |

In this specific workload, every TDAW variant substantially reduced malicious contribution weight relative to FedAvg. Temporal memory did **not** outperform current-round fingerprint weighting: EMA reacted more slowly at attack onset and carried lower trust into benign rounds, while hysteresis recovered some of that gap without improving final utility. These are descriptive results from three seeds, not a general robustness or significance claim.

![Final accuracy and active malicious weight mass across the frozen study](docs/results/final-temporal/final-metrics.svg)

See the [generated result tables](docs/results/final-temporal/tables.md) and [workshop report](docs/workshop-report.md) for confidence intervals, round trajectories, runtime measurements, limitations, and related work.

## Quick start

### Prerequisites

- [mise](https://mise.jdx.dev/) for the pinned Rust, Python, Node.js, uv, and pnpm toolchain;
- Docker Engine, Docker Desktop, or OrbStack for PostgreSQL and Flower deployment modes;
- network access on first setup to install dependencies and obtain MNIST.

Install the toolchain and verify the local research path:

```bash
mise trust
mise install
mise run bootstrap
mise run doctor
mise run run-smoke
```

Run the control plane and dashboard:

```bash
mise run db-up
```

Then start these in separate terminals:

```bash
mise run api
mise run web
```

Open [http://localhost:3000](http://localhost:3000). The dashboard creates experiments from committed presets, checks deployment readiness before starting Flower runs, follows lifecycle state, surfaces bounded backend failure diagnostics, visualizes round-level utility and robustness, drills into visible per-client evidence, and compares two compatible runs.

For the long-lived Flower topology, start with the [deployment guide](deploy/flower/README.md). It covers local credentials, SuperNode identity mapping, visible-update runs, SecAgg+, and the optional external-process isolation profile.

## Reproduce the frozen study

The matrix runner checkpoints every completed or failed cell. The analyzer rejects incomplete matrices and verifies the recorded configs, artifacts, event streams, partition manifests, and paired seeds before producing tables and plots.

```bash
mise run run-final-matrix
mise run analyze-final-matrix -- <matrix-directory>
```

The committed analysis is in [`docs/results/final-temporal`](docs/results/final-temporal). Earlier malicious-fraction and non-IID coverage remains available in the [P1 experiment report](docs/results/p1-experiment-coverage.md), but it is not part of the final temporal ablation.

## Development and validation

Use mise as the entry point for repository tasks:

```bash
mise run fmt
mise run lint
mise run test
mise run check
```

`mise run check` performs repository validation, environment diagnostics, formatting checks, Rust/Python/web linting, unit and integration tests, and production builds. PostgreSQL-backed lifecycle tests require the local Compose service.

Useful focused commands include:

```bash
mise run test-core
mise run test-python
mise run web-lint
mise run web-typecheck
```

To return the checkout to a fresh-clone state, first stop any locally running API,
dashboard, or experiment processes, then run:

```bash
mise run purge
mise run bootstrap
```

`purge` asks for confirmation, stops the repository's Compose services, deletes
their PostgreSQL and Flower volumes, and removes all Git-ignored project files.
This includes experiment artifacts, downloaded MNIST data, generated Flower
credentials, dependency directories, caches, and build outputs. It preserves
tracked changes, untracked source files, global tool installations, and unrelated
Docker state.

To delete only previous experiment records and artifacts, use:

```bash
mise run purge-experiments
```

This partial purge resets PostgreSQL experiment metadata and removes run
artifacts, sweep outputs, final matrices, and per-run Flower control records. It
preserves MNIST data, Flower credentials and identity state, dependencies, caches,
and build outputs. Flower services are stopped so their preserved identity state
and newly emptied run registry can be mounted cleanly on the next start.

## Documentation

- [Project brief](docs/00-project-brief.md)
- [Architecture and trust boundaries](docs/01-architecture.md)
- [TDAW algorithm specification](docs/02-algorithm-spec.md)
- [Threat model and limitations](docs/03-threat-model.md)
- [Experiment plan](docs/04-experiment-plan.md)
- [API and event contracts](docs/05-api-and-event-contracts.md)
- [Dashboard specification](docs/06-ui-spec.md)
- [Flower deployment evidence](docs/results/flower-deployment.md)
- [Workshop report](docs/workshop-report.md)

## Scope and limitations

- The default model is a small `784 → 128 → 10` MNIST MLP, not a large or production workload.
- The main experiments use synchronous rounds and a trusted centralized research server.
- Attack labels are simulator ground truth used for evaluation; they are never detector input.
- A clean server calibration set is an explicit assumption when candidate validation is enabled.
- Full model deltas are not stored in JSONL, PostgreSQL, or the browser, but visible research modes still expose them to trusted server code during aggregation.
- SecAgg+ protects individual updates from server application code at the cost of per-client TDAW observability.

Use **model update** or **model delta** for the client payload. With local training across multiple mini-batches or epochs, it is not a literal per-batch gradient.

## License

First-party source code and documentation are available under the [MIT License](LICENSE). Third-party dependencies and vendored components retain their own terms; see [LICENSE-NOTICE.md](LICENSE-NOTICE.md).
