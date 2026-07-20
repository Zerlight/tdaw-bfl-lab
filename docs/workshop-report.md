# Temporal-Difference Adaptive Weighting with Update Fingerprints

The frozen matrix completed 12 of 12 runs with no failures. Every run artifact and event stream
passed verification before the committed tables and plots in `docs/results/final-temporal` were
generated.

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

In the configured IID, 20-round, on-off sign-flip setting, temporal EMA did not improve over
current-round fingerprint weighting: their final accuracies were effectively unchanged, while
EMA assigned more active-round weight to attackers and remained depressed during benign rounds.
Adding innovation/hysteresis reduced attacker weight relative to EMA, but did not beat
fingerprint-only weighting on utility, malicious weight mass, or oracle distance.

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
mise run analyze-final-matrix -- <matrix-directory> --output-dir docs/results/final-temporal
```

The matrix ran from Git commit `ba301b469925b1192ea71a93c6dc08d4b179535d`. The global
worktree was dirty because `apps/web/next-env.d.ts` contained an unrelated pre-existing change,
but the runner verified the declared experiment-source scope as clean before and after every case;
its Git-tree SHA-256 was
`1244683830a30ab1f58aff44e8b9ec078593fba5402a5ea445064a87e064b85d`. All twelve runs used
Python 3.13.14, Flower 1.32.1, NumPy 2.5.1, PyTorch 2.13.0, torchvision 0.28.0, and the 0.1.0
TDAW packages on macOS 15.7.4 arm64.

The partition-manifest SHA-256 values for seeds 20260721, 20260722, and 20260723 were respectively
`8481ae6ebfaf3d9a3e73c46cd88f9790225fda03fd486ca1564abd6995d5d9b1`,
`7395335244bf0c92f00a8288014ff116828c7c49266ad431abb4f2c3a607746a`, and
`3dd333462a5bfcb8ba492c25a8cfa90ae4335a31e09cfcaeb6a23301e6bd5508`. The corresponding
visible-research attacker assignments were clients 00/05, 07/08, and 07/08. The analyzer verified
that every condition within a seed used the same partition and attacker assignment. It accepted
12 completed runs and observed zero failed or diverged runs.

## 7. Results

The complete generated analysis is in
[`docs/results/final-temporal/tables.md`](results/final-temporal/tables.md), with per-run,
per-condition, and per-round values in the adjacent CSV files. Each interval below is a two-sided
95% Student-t confidence interval across three seeds (`df = 2`), not a hypothesis test.

### 7.1 Temporal ablation

Each cell is mean ± sample standard deviation [95% Student-t confidence interval].

| Condition | Final accuracy | Mean test accuracy | Active malicious weight mass | Mean FPR | Oracle distance |
|---|---:|---:|---:|---:|---:|
| FedAvg | 0.7952 ± 0.0315 [0.7170, 0.8734] | 0.7355 ± 0.0207 [0.6841, 0.7869] | 0.2000 ± 0.0000 [0.2000, 0.2000] | 0.0000 ± 0.0000 [0.0000, 0.0000] | 0.2229 ± 0.0011 [0.2203, 0.2255] |
| Fingerprint only | 0.8854 ± 0.0035 [0.8768, 0.8941] | 0.8173 ± 0.0056 [0.8034, 0.8312] | 0.0018 ± 0.0003 [0.0012, 0.0025] | 0.0000 ± 0.0000 [0.0000, 0.0000] | 0.0012 ± 0.0005 [0.0000, 0.0024] |
| Temporal EMA | 0.8853 ± 0.0032 [0.8774, 0.8932] | 0.8172 ± 0.0056 [0.8034, 0.8310] | 0.0034 ± 0.0005 [0.0021, 0.0048] | 0.0000 ± 0.0000 [0.0000, 0.0000] | 0.0038 ± 0.0005 [0.0026, 0.0049] |
| Full hysteresis | 0.8852 ± 0.0030 [0.8778, 0.8926] | 0.8172 ± 0.0056 [0.8034, 0.8310] | 0.0022 ± 0.0004 [0.0012, 0.0032] | 0.0000 ± 0.0000 [0.0000, 0.0000] | 0.0044 ± 0.0005 [0.0032, 0.0055] |

FedAvg's FPR value is bookkeeping for an accept-all baseline, not detector evidence.
The [final-metric plot](results/final-temporal/final-metrics.svg) shows the final-accuracy and
active-round malicious-mass confidence intervals.

All three TDAW conditions finished near 0.885 accuracy, compared with 0.795 for FedAvg, and
reduced active malicious weight mass from 0.200 to between 0.0018 and 0.0034 without an observed
honest client crossing the configured low-weight threshold. Within the TDAW ablation, EMA
increased active malicious weight mass from 0.0018 to 0.0034 and oracle distance from 0.0012 to
0.0038, with no meaningful utility gain. Full hysteresis reduced malicious weight mass from EMA's
0.0034 to 0.0022, again without changing utility, but its 0.0044 oracle distance was the largest
of the three TDAW conditions. With only three paired seeds, these descriptive intervals do not
support fine-grained significance claims.

### 7.2 Trust dynamics

The [round trajectories](results/final-temporal/round-trajectories.svg) show the alternating
two-active/two-inactive schedule. At the first attack onset in round 3, mean attacker trust fell to
0.082 for fingerprint-only, 0.663 for EMA, and 0.434 for full hysteresis. Fingerprint-only trust
returned to 1.000 in round 5; EMA and full recovered only to 0.637 and 0.535. Across all active
rounds, mean trust was 0.161, 0.553, and 0.300 respectively; across inactive rounds it was 0.993,
0.669, and 0.570. Thus memory produced slower punishment than current-round scoring and carried
the penalty into benign periods. Fingerprint-only has no recovery state: its return to 1.000 was
an immediate current-round recomputation. Hysteresis punished worsening anomalies more strongly
than EMA, but its smaller recovery bonus prolonged the benign-period penalty. Per-round anomaly
weighting still kept active-round attacker mass close to zero for all three variants.

### 7.3 Systems cost

Mean round wall time was 463.70 ms for FedAvg, 569.31 ms for fingerprint-only, 559.89 ms for EMA,
and 562.97 ms for full hysteresis. Mean client-training time was 278.66, 282.17, 277.21, and
278.06 ms; mean server-validation time was 122.17, 122.88, 120.28, and 121.61 ms. TDAW aggregation
wall time was 99.55, 99.05, and 99.93 ms, of which the Python/Rust bridge occupied 99.43, 98.96,
and 99.83 ms and the measured Rust algorithm phases summed to 88.09, 87.68, and 88.25 ms. The
FedAvg aggregation wall was 0.43 ms and its baseline subroutine total was 0.34 ms; bridge and Rust
phase values are inapplicable and therefore omitted. These overlapping wall intervals must not be
summed. On this small MLP, all three TDAW variants had higher mean round wall time than FedAvg.

### 7.4 Results outside the frozen matrix

Earlier smoke and P1 coverage results establish contract execution only and are not substitutes
for the final three-seed ablation. The separate authenticated deployment record is
[`docs/results/flower-deployment.md`](results/flower-deployment.md).

The default six-service subprocess profile completed visible TDAW, visible FedAvg, and
aggregate-only SecAgg+ submissions through the Rust control API. The one-round visible TDAW run
finished at 0.197 accuracy and assigned 0.0552 normalized weight to the configured attacker versus
0.2362 to each honest client. The paired visible FedAvg and SecAgg+ runs both finished at 0.094
accuracy. SecAgg+ took 39.36 s round wall versus 9.26 s for visible FedAvg (4.25 times), and its
serialized Flower record payload was 0.746% above the plain-model estimate. That payload count
excludes transport framing and is not a wire-byte measurement. SecAgg+ exposed no client
decisions or private attacker identities.

The optional external-process profile also passed an authenticated visible FedAvg acceptance run
across 12 services. Its warm/incremental image build, service startup, and readiness intervals were
26.98 s, 18.35 s, and 1.28 s, and its one-round experiment duration was 12.40 s. The sanitized
capture records fleet TLS, SuperNode public-key authentication, AppIO TLS/HMAC, exact image IDs,
and unbounded host-default resource limits. These one-round local checks establish deployment and
artifact compatibility, not temporal efficacy, privacy, or a general performance comparison.

## 8. Discussion

The dominant result is the effectiveness of current-round fingerprints in this attack setting,
not a benefit from temporal memory. Fingerprint-only weighting already drove active attacker mass
below 0.2% while preserving all honest clients under the configured decision threshold. EMA
smoothed trust in both directions: it punished active attackers less sharply, reduced their
benign-round contribution for longer, and produced a larger oracle distance without improving
accuracy. Full hysteresis corrected part of EMA's weak active-round punishment, but its slower
recovery retained an inactive-round cost and it did not outperform fingerprint-only weighting.
The zero measured FPR is encouraging but applies only to this IID workload and threshold.

The roughly 88 ms measured Rust phase total was material on a workshop-scale MLP, whose training
and validation calls averaged roughly 278 ms and 122 ms per round. Nearly the entire TDAW
aggregation interval was inside the bridge call, so array conversion itself was not the dominant
cost; the algorithmic work was. This is a useful systems observation for the present parameter
count, not a scaling claim for larger models or accelerators.

The paired deployment makes the observability trade-off concrete. Visible updates enabled
explainable per-client decisions but exposed individual deltas to server application code.
SecAgg+ concealed individual updates and consequently removed the evidence required by the
current TDAW design, while adding substantial protocol latency in the one-round local check.
Neither mode alone provides both per-client robust filtering and update privacy; solving that
combination requires a different protocol and threat analysis.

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

In the frozen IID on-off sign-flip experiment, current-round fingerprint weighting improved mean
final accuracy from 0.7952 ± 0.0315 for FedAvg to 0.8854 ± 0.0035 and reduced active malicious
weight mass from 0.2000 to 0.0018 ± 0.0003, with no observed honest client crossing the configured
low-weight threshold. Adding EMA memory did not improve that trade-off: accuracy remained
0.8853 ± 0.0032, malicious mass rose
to 0.0034 ± 0.0005, and trust recovered more slowly during inactive rounds. Innovation/hysteresis
reduced malicious mass relative to EMA, to 0.0022 ± 0.0004, but did not improve utility or oracle
distance relative to fingerprint-only weighting and retained the recovery cost.

These are means and sample standard deviations across three seeds; the accompanying Student-t
intervals are descriptive and wide enough to rule out fine-grained ranking. The result is
empirical, workshop-scale, IID, and specific to one configured attack schedule. TDAW's visible
update filtering is not privacy-preserving, and the separate SecAgg+ acceptance run does not
implement TDAW under encryption. The most defensible next step is therefore a preregistered
non-IID/adaptive-attack replication before adding further temporal machinery.
