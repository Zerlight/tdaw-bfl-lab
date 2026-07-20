# Temporal-Difference Adaptive Weighting with Update Fingerprints

> Draft status: experiment and analysis structure is frozen; all final numeric claims are
> **pending** until the twelve runs in `configs/final-temporal-matrix.json` complete and
> `scripts/analyze_final_matrix.py` verifies their artifacts. Do not replace a pending marker
> with a hand-calculated value.

## 1. Introduction

Collaborative learning can receive faulty or adversarial model updates from participating
clients. Current-round outlier rules must distinguish attacks from legitimate variation, and
that distinction becomes harder when honest client data are heterogeneous. This study asks a
narrower question: in a fixed on-off sign-flip scenario, does remembering each client's recent
anomaly history improve the trade-off between global model utility and malicious contribution
weight?

The evaluated method combines a compact update fingerprint, robust cross-client scaling,
history-aware trust, capped weights, and norm clipping. Against the related literature, this
study's contribution is the integrated design, authoritative Rust implementation, controlled
fingerprint-only/EMA/hysteresis ablation, and reproducible evaluation of utility, robustness,
observability, and systems trade-offs. Historical detection, fingerprints, adaptive weighting,
and server validation are not claimed as individually new, nor is the result a general
Byzantine-robust protocol or privacy guarantee.

**Pending result statement.** After analysis, state whether temporal EMA improves over
fingerprint-only weighting and whether innovation/hysteresis adds a further benefit. Name the
measured setting in the sentence; do not generalize beyond it.

## 2. Background and related work

Byzantine-robust aggregation must distinguish harmful model updates from honest variation. That
distinction is especially difficult under heterogeneous client data: an unusual update may
reflect rare but legitimate examples rather than an attack. SignGuard combines magnitude, sign,
and similarity statistics ([Xu et al., 2021](https://arxiv.org/abs/2109.05872)); GAS studies how
splitting high-dimensional updates can improve robust aggregation under heterogeneity
([Liu et al., 2023](https://proceedings.mlr.press/v202/liu23d.html)); and LEGATO motivates
layer-aware reweighting ([Varma et al., 2021](https://arxiv.org/abs/2107.12490)). These works
motivate TDAW's compact, interpretable fingerprint but do not make fingerprint detection novel.

Cross-round evidence also has direct precedents. FLDetector predicts a client's current update
from its history and detects inconsistency
([Zhang et al., 2022](https://arxiv.org/abs/2207.09209)); FoolsGold accumulates update histories to
downweight suspiciously similar clients
([Fung et al., 2018](https://arxiv.org/abs/1808.04866)); and spatial-temporal defenses combine
geometric evidence with temporal prediction for time-varying attacks
([Li et al., 2021](https://research.google/pubs/byzantine-robust-federated-learning-through-spatial-temporal-analysis-of-local-model-updates/)).
TDAW therefore does not claim to introduce historical Byzantine detection. Its narrower design
choice is a bounded trust state whose deterioration and recovery can be isolated in a matched
ablation.

Server reference data and adaptive weighting are likewise established. FLTrust derives
directional trust and norm control from a clean server update
([Cao et al., 2021](https://www.ndss-symposium.org/ndss-paper/fltrust-byzantine-robust-federated-learning-via-trust-bootstrapping/));
Zeno++ scores candidate updates against a server objective
([Xie et al., 2019](https://arxiv.org/abs/1903.07020)); and FedVal uses validation performance to
balance contributions ([Valadi et al., 2023](https://arxiv.org/abs/2306.04040)). TDAW uses
comparable evidence as one component and retains the clean, representative calibration set as an
explicit limitation.

Finally, robustness and update privacy are different properties. Visible model updates can reveal
training information ([Wang et al., 2023](https://proceedings.mlr.press/v206/wang23g.html);
[Kariyappa et al., 2023](https://proceedings.mlr.press/v202/kariyappa23a.html)).
[Flower SecAgg+](https://flower.ai/docs/framework/explanation-ref-secure-aggregation-protocols.html)
instead prevents server application code from seeing each unmasked update, which also prevents
the present TDAW rule from computing per-client evidence. BREA
([So et al., 2020](https://arxiv.org/abs/2007.11115)), RoFL
([Burkhalter et al., 2022](https://www.usenix.org/conference/usenixsecurity22/presentation/burkhart)),
and SLVR ([2025](https://arxiv.org/abs/2502.08968)) illustrate that combining privacy with robust
validation requires protocol-level machinery outside this study.

## 3. Threat model and assumptions

The primary experiment uses a centralized trusted server and synchronous rounds. The server sees
each selected client's individual model delta, sample count, and bounded metrics. A deterministic
20% of ten logical clients are assigned as attackers for each seed; all ten clients participate
in every round. The configured attackers alternate between benign and sign-flipped submissions
after a two-round warm-up. The weighting algorithm never receives malicious ground-truth labels;
those labels are used only to evaluate detector behavior.

The attacker does not know the exact calibration examples, other clients' current submissions,
or all detector parameters before submitting. The experiment therefore evaluates configured
model poisoning under limited attacker knowledge. It does not establish robustness against an
arbitrary or fully adaptive adversary.

## 4. Method

For each model delta, the server extracts magnitude, direction, sign-agreement, temporal-drift,
and candidate-validation features. Round-level scalar features are normalized using medians and
median absolute deviations. The resulting anomaly components are combined into a bounded current
anomaly score. A client's trust then combines current benign evidence with memory and, in the full
variant, an asymmetric penalty for worsening anomaly plus a smaller recovery bonus. Accepted
updates receive capped normalized weights and are norm-clipped before aggregation.

The matched conditions deliberately disable the temporal-distance fingerprint component. Their
only differences are:

| Condition | Trust memory `rho` | Worsening penalty | Recovery bonus |
|---|---:|---:|---:|
| Fingerprint only | 0.00 | 0.00 | 0.00 |
| Temporal EMA | 0.80 | 0.00 | 0.00 |
| Full hysteresis | 0.80 | 0.25 | 0.05 |

This makes fingerprint-only → temporal EMA isolate trust memory, and temporal EMA → full isolate
the innovation/hysteresis term. Full formulas, thresholds, fallback behavior, and complexity are
specified in `docs/02-algorithm-spec.md`.

## 5. System implementation

Rust owns fingerprinting, robust statistics, trust, weighting, clipping, and aggregation. Python
owns PyTorch/MNIST training, deterministic partitioning and seed streams, attack injection, and
local or Flower orchestration. The PyO3 bridge keeps Python from becoming a second authoritative
implementation of TDAW. Versioned JSONL events and per-run summaries retain derived decisions and
timings without storing complete model updates.

The final temporal matrix uses `local-research`, the deterministic single-process reference.
`flower-visible` retains individual-update observability in a long-lived federation.
`flower-secaggplus` is a separate aggregate-only FedAvg comparison: it cannot run the server-side
TDAW rule because the server no longer sees individual updates.

## 6. Experimental setup

The frozen matrix is `configs/final-temporal-matrix.json`. It contains one IID MNIST workload, a
matched FedAvg baseline and three TDAW variants, and seeds `20260721`, `20260722`, and `20260723`,
for twelve runs in total. The model is a `784 → 128 → 10` MLP trained for 20 rounds with one local
SGD epoch per round. A 500-example server calibration set enables candidate validation. Two of ten
logical clients are assigned as on-off sign-flip attackers at scale 5; attack activity begins in
round 3 and alternates two active rounds with two inactive rounds.

No factor is tuned inside the final matrix. Attack family, malicious fraction, partition
heterogeneity, deployment mode, and detector thresholds remain fixed. This avoids a Cartesian
product and makes the final result an ablation of temporal state, not a broad robustness benchmark.

The primary metrics are final and mean test accuracy, malicious normalized weight mass during
active attack rounds, FPR, and distance from the oracle honest-only mean. Attacker trust
trajectories and aggregation wall time are supporting diagnostics. The runner checkpoints every
completed or failed cell. The analyzer rejects missing or failed cells, verifies every successful
artifact set and event stream, checks pairing across variants, and then reports the mean, sample
standard deviation, and two-sided 95% Student-t confidence interval across three seeds
(`df = 2`, `t* = 4.30265273`).

Reproduction commands:

```bash
mise run run-final-matrix
mise run analyze-final-matrix -- <matrix-directory>
```

**Pending provenance:** Git commit, dependency/runtime versions, partition hashes, malicious-client
IDs, successful run count, and failed run count will be copied from the verified analysis output.

## 7. Results

All entries below are pending. The generated `analysis/tables.md`, CSV files, and SVG plots are the
only permitted source of final numbers.

### 7.1 Temporal ablation

| Condition | Final accuracy | Mean active malicious weight mass | Mean FPR | Oracle distance |
|---|---:|---:|---:|---:|
| FedAvg | **Pending** | **Pending** | **Pending** | **Pending** |
| Fingerprint only | **Pending** | **Pending** | **Pending** | **Pending** |
| Temporal EMA | **Pending** | **Pending** | **Pending** | **Pending** |
| Full hysteresis | **Pending** | **Pending** | **Pending** | **Pending** |

**Pending interpretation:** compare paired condition means and uncertainty without treating
overlapping or non-overlapping intervals as a standalone hypothesis test. Report every failed or
diverged run before interpreting condition differences.

### 7.2 Trust dynamics

**Pending:** insert or link `analysis/round-trajectories.svg`. Describe trust at attack onset and
through inactive recovery rounds. Do not infer fast punishment or slow recovery merely from the
configured coefficients; require the observed trajectories.

### 7.3 Systems cost

**Pending:** report aggregation wall time separately from training, validation, bridge conversion,
and total round time. Overlapping wall totals must not be stacked or summed with phases they contain.

### 7.4 Results outside the frozen matrix

Earlier smoke and P1 coverage results establish contract execution only and are not substitutes
for the final three-seed ablation. Flower-visible and SecAgg+ deployment measurements, non-IID
false-positive behavior, and other attack families must be labeled as separate evidence if added.

## 8. Discussion

**Pending:** explain where temporal state helped, did not help, or imposed a recovery cost. Relate
changes in model utility to malicious weight mass, FPR, oracle distance, and trust trajectories
rather than selecting a single favorable metric. Discuss whether measured Rust algorithm time is
material relative to MNIST training and server validation, while avoiding performance claims for
larger models.

The observability comparison is conceptual unless paired deployment artifacts are available.
Visible updates enable explainable per-client decisions but expose information; SecAgg+ conceals
individual updates but removes the evidence needed for the current TDAW design. Neither mode alone
solves both robustness and privacy.

## 9. Limitations and future work

### MNIST and workshop scale

MNIST, a small MLP, ten logical clients, and 20 synchronous rounds are useful for deterministic
iteration but are not representative of modern cross-device or cross-silo learning. Update
geometry, validation behavior, systems bottlenecks, and attack effectiveness can change with model
size, optimizer state, dataset complexity, participation rate, and training duration. The frozen
matrix also fixes an IID partition, so it cannot answer whether temporal memory reduces or worsens
false positives for honest clients with rare labels. Results must therefore be phrased as evidence
for this workload, not as a general robustness guarantee. A next study should preregister a small
non-IID replication and at least one materially different dataset/model without retuning per seed.

### Trusted server root data

Candidate validation assumes the server owns a clean, correctly labeled, and sufficiently
representative calibration subset. That subset is a root of trust: contamination can bias every
client score, while class imbalance can penalize honest updates that improve underrepresented
client distributions. The assumption may also be unrealistic where the coordinator has no
trusted examples. This matrix keeps server validation enabled and therefore cannot separate
history-aware weighting from dependence on root data. Future work should repeat the frozen
ablation without validation, report calibration class balance and size sensitivity, and consider
heterogeneity-aware validation rather than treating one server distribution as universal.

### Adaptive and coordinated attackers

The configured sign-flip attackers do not optimize against known thresholds, trust coefficients,
the exact calibration set, or other clients' current updates. A knowledgeable adversary could
shape norm, direction, sign agreement, and validation impact to resemble honest updates; it could
also deteriorate gradually, coordinate across clients, or time benign behavior to rebuild trust.
The on-off schedule probes hysteresis but is not an adaptive attack. No claim should extend to
fully informed, colluding, sybil, backdoor, or availability adversaries. A future evaluation should
freeze the defense first and then test attacks explicitly optimized under increasing knowledge,
including slow-drift and trust-recovery gaming strategies.

### Visible-update privacy

`local-research` and `flower-visible` intentionally expose each model delta to the centralized
server. Model updates can reveal properties of client training data and may support reconstruction
or membership attacks; keeping raw examples on clients is not a privacy guarantee. Container
boundaries and TLS do not change what the trusted server can inspect. The project therefore must
not call the default TDAW mode private, secure, or privacy-preserving.

Flower SecAgg+ offers a different observability boundary by revealing only an aggregate, but that
boundary prevents the server from computing the current per-client fingerprints, validation
scores, trust, or weights. Client-reported fingerprints would not be trustworthy security
evidence. Combining privacy with this defense would require a redesigned protocol—such as secure
computation, verifiable predicates, or trusted hardware—with its own leakage and systems analysis.
That cryptographic design is future work, not a configuration toggle demonstrated here.

### Additional limitations

The study provides no convergence proof or worst-case Byzantine bound. It uses a centralized
trusted server, fixed synchronous participation, deterministic simulator attacks, and a small
number of seeds. A three-seed Student-t interval honestly exposes substantial uncertainty but does
not guarantee stable tail behavior or support fine-grained ranking. The local reference also does
not measure real network jitter, node dropout, multi-host scheduling, or transport bytes. These
boundaries should remain visible in the abstract, results, and conclusion.

## 10. Conclusion

**Pending:** answer only the frozen research question. State whether memory and innovation changed
the measured utility/robustness trade-off, give the direction and uncertainty of the primary
metrics, and name important countervailing effects such as honest-client FPR or slow recovery.
Conclude with the explicit boundary that visible-update filtering is not privacy-preserving and
that the result is empirical, workshop-scale, and attack-specific.
