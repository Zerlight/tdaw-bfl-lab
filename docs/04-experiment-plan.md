# Experiment plan

## 1. Workload

Default model:

```text
Flatten(28x28) -> Linear(784, 128) -> ReLU -> Linear(128, 10)
```

Default optimizer: SGD without momentum for interpretability. A momentum ablation can be added after the base matrix is stable.

## 2. Data

- MNIST training set, with a deterministic server calibration subset removed before client partitioning.
- Standard MNIST test set for global evaluation.
- IID partition and Dirichlet label-skew partitions.
- Commit only partition manifests/hashes and seeds, not downloaded dataset files.

Suggested values:

| Parameter | Smoke | Main |
|---|---:|---:|
| clients | 5 | 10 |
| clients per round | 5 | 10 or 70% |
| rounds | 5 | 20–30 |
| local epochs | 1 | 1 |
| batch size | 32 | 32 |
| learning rate | 0.05 | tune once on all-honest FedAvg |
| calibration examples | 256 | 500–1000 |
| seeds | 1 | at least 3 |

## 3. Factors

### Data heterogeneity

- IID;
- Dirichlet `alpha = 1.0`;
- Dirichlet `alpha = 0.3`.

### Malicious fraction

- 0%;
- 20%;
- 40%.

For small smoke runs, choose client counts so `floor(num_clients × malicious_fraction)` is non-zero when an attack is intended; the committed smoke config uses five clients at 20%, yielding one malicious client.

### Attack

- none;
- sign flip with scale 5 or 10;
- Gaussian/random replacement;
- label flip;
- optional on-off schedule.

### Aggregator

- FedAvg;
- coordinate median;
- trimmed mean;
- fingerprint-only weighting;
- temporal EMA weighting;
- full temporal-difference weighting.

Run a staged matrix rather than the full Cartesian product immediately. First establish one clear attack/heterogeneity setting, then broaden only after metrics and seeds are correct.

## 4. Metrics

### Model utility

- global test accuracy and loss per round;
- final accuracy;
- best accuracy;
- area under the accuracy-vs-round curve;
- rounds to a fixed accuracy threshold, when reachable.

### Robustness/detection

Using simulator ground truth only for evaluation:

- true positive rate: malicious clients rejected or below a declared low-weight threshold;
- false positive rate: honest clients rejected or below the same threshold;
- malicious normalized weight mass per round;
- honest rejection rate;
- precision/F1, with class imbalance noted;
- distance between aggregate and oracle honest-only mean;
- attack success rate for any targeted/backdoor experiment.

### Cost

- client training time;
- calibration validation time;
- Python-to-Rust conversion time;
- Rust fingerprint time;
- Rust score/weight time;
- Rust aggregation time;
- total server time;
- total round wall time;
- estimated bytes sent/received based on tensor size and protocol metadata;
- SecAgg+ overhead in the separate strict comparison.

### Stability/fairness diagnostics

- per-client trust trajectory;
- weight entropy;
- accepted client count;
- per-label accuracy when practical;
- correlation between client label skew and anomaly/weight;
- trust recovery delay after an on-off attacker returns to benign behavior.

## 5. Tuning discipline

Tune benign training hyperparameters only on all-honest runs. Choose detector thresholds using a small development scenario, then freeze them before the final matrix. Do not tune each defense separately on each attack condition unless that is explicitly the research question.

All final results must state:

- parameter-selection procedure;
- number of seeds;
- whether error bars are standard deviation, standard error, or confidence interval;
- any failed/diverged runs;
- exact configuration file paths.

## 6. Required ablation sequence

1. All-honest FedAvg sanity check.
2. Sign-flip FedAvg failure check.
3. Current-round fingerprint weighting.
4. Add temporal EMA.
5. Add innovation/hysteresis.
6. Remove validation feature.
7. Add non-IID partitions.
8. Add further attacks.
9. Compare local and Flower-visible modes.
10. Compare Flower-visible and SecAgg+ overhead with TDAW disabled in SecAgg+.

## 7. Expected plots

- accuracy vs round by aggregator;
- loss vs round;
- malicious weight mass vs round;
- TPR/FPR or ROC-like threshold sweep;
- per-client trust/weight trajectories for one illustrative run;
- server algorithm time vs number of clients/update dimension;
- stacked round-time breakdown;
- clean-accuracy vs robustness trade-off;
- overhead table for local, Flower-visible, and Flower-SecAgg+ modes.

## 8. Reproducibility record

Every run directory should contain:

```text
resolved-config.json
environment.json
partition-manifest.json
malicious-clients.json
events.jsonl
summary.json
stdout.log
stderr.log
```

The resolved configuration—not the original partial TOML—is the source of truth for analysis.
