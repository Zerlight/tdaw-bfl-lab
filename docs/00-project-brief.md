# Project brief

## Working title

**Temporal-Difference Adaptive Weighting with Update Fingerprints for Byzantine-Robust Collaborative Learning**

## Context

A small group of clients trains an MNIST classifier on private local partitions. Each round, selected clients receive the current global model, train locally, and return a model delta. A centralized server evaluates each returned delta, assigns a weight, aggregates accepted deltas, and updates the global model.

This is a short workshop project. The goal is a defensible, reproducible experiment rather than a full production federated-learning deployment or a new cryptographic protocol.

## Core hypothesis

A client should not be judged only by how unusual its current update looks. The server should also consider whether the client's behavior has **deteriorated or improved relative to its own recent history**. A sharp rise in anomaly should reduce trust quickly; recovery should be more conservative to avoid on-off attackers gaming the rule.

## Proposed contribution

The proposed method combines four familiar ideas in a deliberately small design:

1. **Update fingerprinting:** reduce each high-dimensional model delta to interpretable statistics such as norm, direction similarity, sign agreement, temporal drift, and optional validation-loss change.
2. **Robust cross-client normalization:** use median/MAD rather than mean/standard deviation for round-level feature normalization.
3. **Temporal-difference trust:** track the change in anomaly score and apply asymmetric hysteresis—fast penalty, slow recovery.
4. **Clipped weighted aggregation:** normalize trust into weights, reject hard failures, clip accepted update norms, and compute a weighted mean.

This combination may be novel as a workshop implementation and ablation, but the report must not claim broad novelty without a systematic literature search. Closely related ideas exist in FLDetector, FoolsGold, FLTrust, SignGuard, LEGATO, spatial-temporal defenses, validation-scored aggregation, and history-aware reputation systems.

## Explicit scope

Included:

- MNIST and a small MLP;
- synchronous rounds;
- 5–20 clients in development, approximately 10 in the main matrix;
- IID and Dirichlet label-skew partitions;
- sign-flip/scaling, Gaussian/random update, and label-flip attacks;
- server-side root/validation data in the default research mode;
- Rust algorithm implementation and timing;
- a single-process reference simulator, then a long-lived multi-container Flower visible-update federation;
- a Flower SecAgg+ comparison profile only after the main experiment works;
- a web dashboard for run control and inspection.

Excluded from the first deliverable:

- formal Byzantine convergence proofs;
- large models/datasets;
- asynchronous FL;
- cross-device production deployment;
- differential privacy guarantees;
- secure per-client scoring under MPC or zero-knowledge proofs;
- trusted execution environments;
- adaptive attackers with full knowledge of every defense parameter, except as a clearly labeled stretch test.

## Success criteria

The project is successful when it can answer, with at least three seeds per final condition:

- Does temporal information improve final clean accuracy under attack compared with FedAvg and current-round-only weighting?
- Does it reduce malicious weight mass or increase detection TPR without an unacceptable increase in honest-client FPR?
- How quickly does trust fall when a client turns malicious, and how quickly does it recover when behavior becomes benign?
- How much server runtime does fingerprinting/weighting add relative to training and baseline aggregation?
- How strongly do non-IID partitions confuse the detector?
- What functionality is lost when Flower SecAgg+ hides individual updates?

## Deliverables

- Reproducible code and committed configs.
- A small benchmark table and plots.
- A threat-model/limitations section that distinguishes robustness from privacy.
- An architecture diagram and algorithm pseudocode.
- A short report or presentation organized by `docs/10-research-report-outline.md`.
