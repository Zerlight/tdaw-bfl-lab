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

These three TDAW conditions use `aggregation.method = "tdaw"` with `aggregation.tdaw_variant` set to `fingerprint_only`, `temporal_ema`, or `full`. Baseline methods omit the variant or resolve it to `null`.

Run a staged matrix rather than the full Cartesian product immediately. First establish one clear attack/heterogeneity setting, then broaden only after metrics and seeds are correct.

## 4. Metrics

### Model utility

- global test accuracy and loss per round;
- final accuracy;
- best accuracy;
- area under the accuracy-vs-round curve;
- rounds to a fixed accuracy threshold, when reachable.

### Robustness/detection

Using simulator ground truth only for evaluation, a client is malicious in a round only when its configured attack is active in that round. `is_configured_malicious_client` records persistent assignment separately, so an inactive on-off attacker is evaluated as currently honest.

A detector-positive decision means `accepted = false` or, when a meaningful contribution weight exists, `weight <= aggregation.low_weight_threshold`. The default threshold is `0.01` and the resolved configuration records the exact value. Report:

- true positive rate over currently active malicious clients;
- false positive rate over currently honest clients;
- malicious normalized weight mass per round;
- honest rejection rate, defined strictly as the fraction of currently honest clients with `accepted = false` and therefore not including accepted low-weight clients;
- precision/F1, with class imbalance noted;
- distance between aggregate and oracle honest-only mean;
- attack success rate for any targeted/backdoor experiment.

Support counts accompany every detector result. TPR is `null` when malicious support is zero; FPR and honest rejection rate are `null` when honest support is zero; precision is `null` when there are no detector-positive clients; F1 is `null` when its required rates are unavailable. Malicious weight mass remains the defined sum `0` when there are no active malicious clients. If any client contribution weight is undefined, as for coordinate median and trimmed mean, weight-dependent TPR/FPR, precision/F1, malicious weight mass, and weight entropy are `null`; strict honest rejection remains available when honest support exists.

The oracle update is the sample-count-weighted mean of the submitted model deltas from selected clients that are currently honest in that round. It uses the same pre-aggregation submissions as the evaluated method and is `null` when no currently honest client was selected. `oracle_honest_mean_distance` is the L2 distance from the actual aggregate to this oracle.

### Cost

Every `timing_ms` object reports milliseconds. Common keys are `model_training`, `attack_injection`, `server_validation`, `aggregation_wall`, `test_evaluation`, and `round_wall`. `model_training` is the sum of complete per-client `train_local` call walls, and `server_validation` is the sum of complete base/candidate evaluation call walls.

TDAW additionally reports `python_array_conversion`, `python_input_json_serialization`, `python_output_json_deserialization`, `bridge_call_wall`, `bridge_total_wall`, `rust_input_copy`, `rust_input_json_deserialization`, `rust_fingerprinting`, `rust_scoring_weighting`, `rust_aggregation`, `rust_output_array_conversion`, and `rust_output_json_serialization`. Its aggregation backend is `rust_tdaw`.

Baselines additionally report `python_array_conversion`, `baseline_aggregation`, and `baseline_total_wall`. `aggregation_backend` is `numpy` for FedAvg, `rust_bridge` for a Rust coordinate-median/trimmed-mean call, or `numpy_fallback` when the explicitly enabled fallback runs.

SecAgg+ reports `secaggplus_setup`, `secaggplus_share_keys`, `secaggplus_collect_masked_vectors`, `secaggplus_unmask`, and `secaggplus_protocol`; it does not expose per-client training, attack, validation, bridge, detector, or oracle timings. Its communication record sums server-observed Flower `Record.count_bytes()` values and explicitly excludes transport framing. Compare that estimate with the paired plain-model payload and report both absolute overhead and ratio. Transport-level Flower runtime counters, when collected, remain a separately labeled deployment measurement.

Wall totals overlap their leaf phases: for example, `bridge_call_wall` contains the Rust phases, `bridge_total_wall` contains the bridge path, `secaggplus_protocol` contains its four secure-aggregation stages, and `aggregation_wall` contains the selected aggregation path. `round_wall` runs from client selection through the mode's final aggregate bookkeeping; final aggregate/evaluation event writes occur afterward. Do not sum or stack a wall total together with phases it already contains.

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

The local/Flower comparison is paired at the experiment boundary:

- use the same resolved training configuration, seed, malicious-client IDs, and partition-manifest hash;
- map the server-observed Flower source node ID through the run's deployment/partition mapping to the same stable logical client ID used locally; reject unknown, duplicate, or remapped identities;
- start the long-lived SuperLink and SuperNodes before timed runs, with one explicit SuperNode per logical client in the workshop matrix;
- use Flower `subprocess` isolation for the primary comparison and label the optional full `process` profile—one external server-side SuperExec and one external client-side SuperExec per SuperNode—as a distinct deployment condition;
- record image versions/digests, node count, isolation mode, CPU/memory limits, and `flower_run_id` separately from the project `run_id`;
- report image build, container startup, and federation readiness separately; retain Flower submission and SuperExec app-process launch in end-to-end orchestration timing;
- treat node loss as dropout/infrastructure failure rather than a detector-positive update.

The first three TDAW stages have a committed matched trio:

| Config | Variant | Temporal fingerprint weight | `rho` | Worsening penalty | Recovery bonus | Soft-reject warm-up |
|---|---|---:|---:|---:|---:|---:|
| `configs/tdaw-fingerprint-only-signflip.toml` | `fingerprint_only` | 0 | 0 | 0 | 0 | 0 |
| `configs/tdaw-ema-signflip.toml` | `temporal_ema` | 0 | 0.8 | 0 | 0 | 0 |
| `configs/tdaw-full-signflip.toml` | `full` | 0 | 0.8 | 0.25 | 0.05 | 0 |

All other workload, attack, validation, scoring, weighting, and clipping fields match. Keeping the temporal fingerprint component disabled in all three makes fingerprint-only → EMA isolate trust memory and EMA → full isolate innovation/hysteresis.

Run `mise run run-sweep` after the smoke path passes. It crosses malicious fractions `0`, `0.2`, and `0.4` with IID, Dirichlet `alpha = 1.0`, and Dirichlet `alpha = 0.3`, producing nine paired cases. Each timestamped `.data/sweeps/p1-coverage-*` directory contains materialized per-case inputs, fully resolved run artifacts, and consolidated `summary.json` plus `summary.csv`. The files are checkpointed after every case and replaced atomically; JSON is the checkpoint authority and CSV is its derived table. Failed cases remain present rather than being silently dropped, captured child output is retained only after its reported directory is validated beneath the expected run root, and the sweep root is atomically reserved rather than overwritten.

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
```

Aggregate-only SecAgg+ runs replace `malicious-clients.json` with the server-only `malicious-clients.private.json`. The deterministic assignment remains part of the reproducibility record, but its client identities are excluded from JSONL events, summaries, the control API artifact allowlist, and the dashboard.

The resolved configuration—not the original partial TOML—is the source of truth for analysis. Before round 1, the runner expands a partial `aggregation.tdaw` object through the authoritative Rust defaults and persists that complete object in `resolved-config.json`. Flower-visible runs additionally record `flower_run_id`, the observed-node-to-logical-client mapping, pinned container images, isolation profile, and resource limits in `environment.json` or a referenced deployment manifest. TDAW history is scoped by project `run_id` and cannot carry across runs merely because the federation is long-lived.

The partition manifest records named seeds for the train/validation split, client partitioning, and test subset, plus the calibration-set label histogram required to interpret server-validation bias. `mise run run-smoke` validates the six mode-appropriate required successful-run artifacts, their cross-file hashes and IDs, and every emitted event against `schemas/event.schema.json`.

When a run is supervised by the paired sweep (or later by the control API), the supervisor also captures `stdout.log` and `stderr.log` beside these artifacts. The sweep checkpoints its consolidated tables after each finished case; interruption preserves every prior checkpoint, while output from the currently active child is captured only after that child exits.
