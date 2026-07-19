# Codex startup brief

## Mission

Build a reproducible workshop prototype that evaluates **temporal-difference adaptive client weighting** against Byzantine or poisoned client updates on MNIST.

The primary scientific contribution is deliberately narrow:

1. Construct a compact fingerprint for each client update.
2. Convert the current fingerprint into an anomaly score.
3. Compare the anomaly score with the client's recent history.
4. Penalize sudden deterioration quickly and restore trust slowly after recovery.
5. Normalize the resulting trust into aggregation weights.
6. Measure robustness, false positives, and overhead against simple baselines.

Do not broaden the project into a production privacy platform, a general distributed scheduler, a large-model benchmark, or a novel cryptographic protocol.

## Default operating mode

Use `execution.mode = "local-research"` first, then `"flower-visible"`.

In both modes, the centralized server receives individual model deltas. This is intentional: server-side current-round fingerprinting, validation, and per-client weighting require access to individual updates. Treat Flower SecAgg+ as a separate comparison mode, not as a transparent switch. Under SecAgg+, the server sees only the aggregate, so the default weighting design cannot run unchanged.

The modes have deliberately different deployment shapes:

- `local-research` is the deterministic reference: one supervised Python process simulates all logical clients.
- `flower-visible` targets a long-lived Docker Compose federation compatible with OrbStack: one SuperLink and one explicitly configured SuperNode per logical client. Under Flower's default `subprocess` isolation, the SuperLink and every SuperNode auto-start a SuperExec in the same container environment. An optional full `process` profile externalizes one server-side SuperExec and one client-side SuperExec per SuperNode.
- The control API starts/stops one local runner, but submits/cancels Flower runs against the existing federation. It does not create client containers per round and must not receive the Docker Engine socket.
- Only the Rust control API receives PostgreSQL credentials. The local runner/ServerApp receives a unique artifact path; training nodes receive neither database credentials nor that path.

## Architecture boundary

- **Rust owns:** fingerprint extraction, robust statistics, temporal trust state, rejection, weighting, clipping, aggregation, algorithm benchmarks, experiment control API.
- **Python owns:** PyTorch model/data/training, MNIST partitioning, attack injection, Flower ClientApp/ServerApp integration, conversion between tensors and the Rust bridge.
- **Next.js owns:** experiment configuration, live status, client table, digit/data inspection, plots, and run comparison.
- **SWR owns client data fetching.** Do not add React Query or any other TanStack package. TanStack Table is the sole allowed TanStack dependency.
- **coss UI owns presentation primitives** after initialization through the shadcn-compatible coss preset.

## First command sequence

```bash
mise trust
mise install
mise run bootstrap
mise run doctor
mise run test-core
mise run run-smoke
```

## First verification target

The local runner is already scaffolded. Build and verify one end-to-end local experiment before changing its architecture or integrating Flower:

```text
config.toml
  -> deterministic MNIST partitions
  -> local client training
  -> deterministic attack injection
  -> Rust decide_and_aggregate
  -> global model update/evaluation
  -> JSONL round events and summary.json
```

Acceptance criteria:

- Rust and web source compile under the pinned toolchain.
- A five-round smoke run completes with a fixed seed.
- FedAvg and TDAW runs use the same client partitions and attack identities.
- A sign-flip client receives lower total weight than honest clients in a deterministic unit/integration test.
- Every run writes its exact resolved configuration, seed, versions, per-round metrics, client decisions, and timings.
- No private data, model tensors, or complete updates are written to the UI event stream.

## After the local vertical slice

Port the same client training function into Flower's current `ClientApp`/`ServerApp` structure. Implement a custom visible-update strategy by overriding the server-side aggregation path. Keep the Rust function and event schema unchanged so local and Flower modes can be compared. After simulation equivalence passes, deploy the adapter to the long-lived Compose federation described above; container startup time is infrastructure setup, not round time.

The implemented Flower SecAgg+ profile is a separate aggregate-only FedAvg comparison. It disables individual fingerprinting and server validation, exposes only aggregate utility and protocol-cost observations, and never accepts client-supplied fingerprints as trustworthy evidence.

## Coding sequence

Follow `docs/07-codex-execution-plan.md` and work in small commits. For each phase:

1. Read the linked specification.
2. Implement the smallest coherent slice.
3. Add deterministic tests before broadening behavior.
4. Run the phase-specific checks.
5. Update `TASKS.md`, `DECISIONS.md`, and any changed contract document.
6. Do not refactor unrelated layers.

## Stop conditions

Stop and record a decision instead of improvising when:

- A Flower API mismatch would require changing event or algorithm contracts.
- A proposed privacy mechanism hides information required by the weighting rule.
- A new dependency duplicates SWR, TanStack Table, ECharts, coss UI, Axum, uv, pnpm, or mise.
- An experiment cannot be reproduced from a committed config and seed.
- An algorithm is called Byzantine-robust without an explicit threat model and measured limitations.
