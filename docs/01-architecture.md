# Architecture

## Recommended architecture

The primary path is a centralized research server with explicit per-client update visibility. Flower is an orchestration layer, not the owner of the weighting algorithm.

```mermaid
flowchart LR
  subgraph Clients[Logical clients]
    C1[Client 1\nMNIST partition]
    C2[Client 2\nMNIST partition]
    CN[Client N\nMNIST partition]
  end

  GM[(Global MLP)]
  PY[Python training/orchestration\nPyTorch + local simulator or Flower]
  VAL[Server calibration set\noptional candidate validation]
  BRIDGE[PyO3 / maturin bridge]

  subgraph RUST[Rust algorithm path]
    FP[Fingerprint extraction]
    RS[Robust round statistics\nmedian + MAD]
    TD[Temporal anomaly difference\ntrust hysteresis]
    WT[Reject + normalize weights]
    AGG[Norm clipping + aggregation]
  end

  EV[Versioned JSONL events]
  API[Rust Axum control API]
  DB[(PostgreSQL target\nDocker Compose / OrbStack)]
  UI[Next.js dashboard\nSWR + coss UI + ECharts\nTanStack Table only]

  GM --> PY
  PY --> C1
  PY --> C2
  PY --> CN
  C1 -->|model delta + num examples| PY
  C2 -->|model delta + num examples| PY
  CN -->|model delta + num examples| PY
  PY --> VAL
  PY --> BRIDGE
  VAL -->|validation loss deltas| BRIDGE
  BRIDGE --> FP --> RS --> TD --> WT --> AGG
  AGG -->|aggregate delta| PY
  PY --> GM
  PY --> EV
  BRIDGE -->|decision diagnostics| EV
  EV --> API
  API <--> DB
  UI <--> API
```

## Process layout

```text
Repository process                    Responsibility
─────────────────────────────────────────────────────────────────────
Python local runner                    One-process deterministic reference
Flower SuperLink + SuperNodes          Long-lived federation infrastructure
Flower SuperExec                       App-process launcher; colocated by default
Flower ServerApp / ClientApp           Run-scoped app execution
Rust tdaw-core via Python extension    Fingerprints, trust, weights, aggregate
Rust control-api                       Create/start/stop/index experiments
Next.js dev/server process             Experiment UI and plots
PostgreSQL + run directories           Metadata in PostgreSQL; JSONL, summaries, artifacts in files
```

The first vertical slice can run the simulator directly and write files. The control API and web UI are integrated afterward, which keeps experiment correctness independent of frontend progress. PostgreSQL stores control-plane experiment metadata only; resolved configs, JSONL events, summaries, logs, and other run artifacts remain in per-run directories.

## Execution and container topology

```mermaid
flowchart LR
  API["Rust control API"] <--> DB[("PostgreSQL metadata")]
  API -->|"local-research: spawn one process"| LOCAL["Python local runner\nall logical clients"]
  API -->|"flower-visible: submit/cancel run"| SL["Long-lived Flower SuperLink"]
  SL --> SSX["Colocated SuperExec"]
  SSX --> SA["Run-scoped ServerApp"]
  SL <--> SN1["SuperNode 0"]
  SL <--> SNN["SuperNode N"]
  SN1 --> CSX1["Colocated SuperExec"]
  SNN --> CSXN["Colocated SuperExec"]
  CSX1 --> CA1["Run-scoped ClientApp\nclient-00"]
  CSXN --> CAN["Run-scoped ClientApp\nclient-N"]
  LOCAL --> RUNS[("Per-run artifacts")]
  SA --> RUNS
```

`local-research` remains the paired scientific reference: one supervised Python process executes logical clients with deterministic IDs, partitions, and seed streams. `flower-visible` uses a long-lived Docker Compose federation compatible with OrbStack and Docker Engine. The deployment provisions 10 explicit authenticated SuperNodes as fleet capacity. A run with `N` logical clients, where `2 <= N <= 10`, binds only the canonical prefix of that fleet; `flower-secaggplus` additionally requires `N >= 3`. Flower's server-side node listing does not expose `node-config`, so a recorded run binds each selected `partition-id` to a unique authenticated SuperNode key and persists the returned Flower node ID in an out-of-band transport manifest. For every reply, the server resolves `Message.metadata.src_node_id` through that run-scoped map to a zero-padded logical ID such as `client-00`. Missing selected identities, duplicate replies, remapping, or an unknown reply source fail the run; unselected fleet nodes may remain online and are never messaged. Client-reported IDs are not trusted. TDAW history is keyed by project `run_id` plus logical client ID and never by a container name or Compose replica ordinal.

Flower `subprocess` isolation is the default: the SuperLink and every SuperNode auto-start a SuperExec in the same container environment, which manages run-scoped ServerApp/ClientApp processes without doubling the container count. An optional full `process` profile externalizes one server-side SuperExec and one client-side SuperExec per SuperNode when stronger runtime separation is itself being measured. Anonymous `docker compose --scale` replicas are not sufficient unless they can prove the required run-scoped identity mapping.

The control API never receives the Docker Engine socket. It supervises one local runner process or submits/cancels a Flower run against the existing SuperLink and stores `flower_run_id` separately from the project UUID `run_id`. Only the Rust control API receives PostgreSQL credentials. The local runner/ServerApp receives a unique artifact path and owns event/artifact writes. Training nodes receive the global model and run configuration and return model deltas, sample counts, and bounded metrics; they receive neither database credentials nor artifact write access. With default `subprocess` isolation, the trusted ServerApp process shares the SuperLink container's filesystem namespace; the unique-path rule is a control-plane handoff boundary, not OS-level isolation between trusted ServerApps.

## Data passed across boundaries

### Client to server

- server-observed transport identity, resolved through the run mapping to a manifest-derived logical client ID;
- number of local examples used;
- flattened model delta;
- bounded training metrics that are not trusted as security evidence;
- fixed-shape, client-reported task timing phases that are not detector inputs;
- timing/byte estimates.

Do not transmit raw images or labels to the server in the Flower path. The local-process simulator may access all partitions because it is a simulation, but its interfaces should preserve the logical client/server boundary.

### Python to Rust

- matrix of client deltas with shape `[clients, parameters]`;
- client IDs and sample counts;
- previous aggregate/reference update, when available;
- previous fingerprints and trust histories;
- optional server-computed validation-loss deltas;
- resolved TDAW configuration.

### Rust to Python

- aggregate delta;
- normalized client weights;
- accepted/rejected status and reason codes;
- anomaly component scores;
- updated trust/history state;
- algorithm timing.

### Backend to browser

Only derived metadata and small samples:

- run status and configuration;
- per-round accuracy/loss/timing;
- per-client fingerprint values, trust, score, weight, status, and bounded task timings in visible Flower mode;
- label histograms and a small, intentionally selected set of display images;
- comparison summaries.

Never stream full model deltas to the browser.
For `flower-secaggplus`, do not emit or display per-client fingerprints, anomaly scores, trust, weights, detector results, or honest-oracle distances. The browser receives global evaluation, aggregate-observable participant/dropout counts, protocol stage timings, and explicitly labeled application-payload estimates only.

## Local, Flower-visible, and Flower-SecAgg+ modes

```mermaid
flowchart TD
  A[Select execution mode] --> L[local-research]
  A --> F[flower-visible]
  A --> S[flower-secaggplus]

  L --> LV[One process simulates logical clients\nserver sees individual deltas]
  F --> FV[Long-lived Flower federation\ncustom Strategy sees individual deltas]
  S --> SA[Flower SecAgg+ workflow\nserver sees aggregate only]

  LV --> T[TDAW fingerprint + temporal weighting]
  FV --> T
  SA --> X[No current-round per-client TDAW\nmeasure privacy-protocol overhead only]
```

Flower SecAgg+ securely sums masked vectors so the server can recover the aggregate without inspecting each client's unmasked vector. The separate mode uses Flower 1.32.1's official `SecAggPlusWorkflow`/`secaggplus_mod` pairing and sample-weighted FedAvg; server candidate validation and the Rust TDAW call are disabled. Consequently, it is incompatible with the default server-side fingerprint/weight pipeline unless the scoring computation itself is redesigned using secure computation, verified client predicates, or another cryptographic protocol. That redesign is outside the workshop MVP.

SecAgg+ overhead is recorded as server-observed workflow stage wall time and Flower `Record.count_bytes()` payload totals. The masked-vector collection stage includes client training, masking, transport, and protocol waits; it is not decomposed into invented per-client encryption or transfer measurements. Those payload totals exclude transport framing and are not network-interface byte counters. The paired plain-model estimate remains separate so overhead is reported without overstating measurement precision.

## Why not put everything in Rust?

PyTorch and Flower are mature Python ecosystems, and reimplementing training/runtime orchestration in Rust would consume the workshop schedule without advancing the research question. Rust remains the authoritative implementation for the custom algorithm and server control plane, which is sufficient to evaluate algorithm runtime and enforce clean boundaries.

## Original sketch

The initial workshop sketch is retained at `docs/assets/original-draft-architecture.png`. It is useful conceptually but should not be interpreted as a literal MPC protocol. In particular, the boxes labeled `Share` and `MPC` conflict with server-side individual validation unless the secure protocol exposes verified per-client evidence.

## Round sequence

```mermaid
sequenceDiagram
  autonumber
  participant S as Central server / Python orchestration
  participant C as Selected logical clients
  participant V as Server validation subset
  participant R as Rust tdaw-core
  participant E as Event writer

  S->>C: Broadcast global model θᵗ and round config
  loop each selected client
    C->>C: Train locally on private MNIST partition
    C-->>S: Model delta Δᵢᵗ + sample count
  end
  S->>S: Inject configured simulator attacks (evaluation harness only)
  opt server validation enabled
    S->>V: Evaluate θᵗ
    loop each submitted delta
      S->>V: Evaluate θᵗ + Δᵢᵗ
      V-->>S: Validation-loss delta qᵢᵗ
    end
  end
  S->>R: Updates, IDs, counts, q, reference, prior fingerprints/history
  R->>R: Fingerprint → robust score → temporal trust → weights → clipping
  R-->>S: Aggregate delta + explainable decisions + next history
  S->>S: θᵗ⁺¹ = θᵗ + aggregate
  S->>S: Evaluate global model on test split
  S->>E: Append client_decision, round_aggregated, evaluation events
```

In Flower-visible mode, Flower replaces the client-selection/message transport portions of this sequence. The SuperLink and SuperNodes are already running before the experiment starts, each selected logical client retains its manifest-backed identity, and no container is created inside a round. The Rust call and event contracts should remain equivalent. In Flower-SecAgg+ mode, the per-client Rust call is removed because the server receives only the aggregate.
