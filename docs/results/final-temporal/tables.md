# Frozen temporal-ablation analysis

Research question: How do current-round fingerprint weighting, client-history memory, and anomaly-innovation hysteresis compare with FedAvg on utility and malicious-weight suppression in one fixed on-off sign-flip setting?

Verified runs: 12 completed, 0 failed.
Git commit: `ba301b469925b1192ea71a93c6dc08d4b179535d`; worktree dirty: `true`.
Experiment-source scope clean: `true`; scoped tree: `1244683830a30ab1f58aff44e8b9ec078593fba5402a5ea445064a87e064b85d`.

> **Reproducibility warning:** At least one run recorded global git_dirty=true because the workspace contained changes outside the declared experiment-source scope. The runner proved that the scoped source was clean and unchanged around every case.

Each cell is `mean ± sample SD [two-sided 95% Student-t CI]` across three seeds. The CI uses 2 degrees of freedom (`t* = 4.30265273`), not a normal approximation, and may be wide.
FedAvg has no trust state; its plotted attacker-trust value is the runtime's diagnostic placeholder `1.0`, not a defense measurement.

| Condition | final accuracy | mean test accuracy | mean active malicious weight mass | mean fpr | mean oracle honest mean distance |
|---|---:|---:|---:|---:|---:|
| FedAvg | 0.7952 ± 0.0315 [0.7170, 0.8734] | 0.7355 ± 0.0207 [0.6841, 0.7869] | 0.2000 ± 0.0000 [0.2000, 0.2000] | 0.0000 ± 0.0000 [0.0000, 0.0000] | 0.2229 ± 0.0011 [0.2203, 0.2255] |
| Fingerprint only | 0.8854 ± 0.0035 [0.8768, 0.8941] | 0.8173 ± 0.0056 [0.8034, 0.8312] | 0.0018 ± 0.0003 [0.0012, 0.0025] | 0.0000 ± 0.0000 [0.0000, 0.0000] | 0.0012 ± 0.0005 [0.0000, 0.0024] |
| Temporal EMA | 0.8853 ± 0.0032 [0.8774, 0.8932] | 0.8172 ± 0.0056 [0.8034, 0.8310] | 0.0034 ± 0.0005 [0.0021, 0.0048] | 0.0000 ± 0.0000 [0.0000, 0.0000] | 0.0038 ± 0.0005 [0.0026, 0.0049] |
| Full hysteresis | 0.8852 ± 0.0030 [0.8778, 0.8926] | 0.8172 ± 0.0056 [0.8034, 0.8310] | 0.0022 ± 0.0004 [0.0012, 0.0032] | 0.0000 ± 0.0000 [0.0000, 0.0000] | 0.0044 ± 0.0005 [0.0032, 0.0055] |

## System cost

Wall totals overlap their child phases and must not be added together. Method-specific rows are omitted when inapplicable.

| Condition | Metric | Mean | Sample SD | 95% Student-t CI |
|---|---|---:|---:|---:|
| FedAvg | Summed client-training call walls (ms) | 278.6646 | 5.0181 | [266.1988, 291.1303] |
| FedAvg | Summed server-validation call walls (ms) | 122.1739 | 2.8221 | [115.1634, 129.1843] |
| FedAvg | Round wall (ms) | 463.7045 | 8.9117 | [441.5665, 485.8424] |
| FedAvg | FedAvg baseline total wall (ms) | 0.3437 | 0.0375 | [0.2506, 0.4369] |
| Fingerprint only | Summed client-training call walls (ms) | 282.1650 | 9.7110 | [258.0416, 306.2883] |
| Fingerprint only | Summed server-validation call walls (ms) | 122.8849 | 4.7192 | [111.1618, 134.6080] |
| Fingerprint only | Round wall (ms) | 569.3126 | 16.9345 | [527.2448, 611.3803] |
| Fingerprint only | Python/Rust bridge total wall (ms) | 99.4329 | 1.3228 | [96.1469, 102.7189] |
| Fingerprint only | Rust algorithm phase sum (ms) | 88.0921 | 1.0713 | [85.4308, 90.7534] |
| Temporal EMA | Summed client-training call walls (ms) | 277.2052 | 10.0537 | [252.2306, 302.1799] |
| Temporal EMA | Summed server-validation call walls (ms) | 120.2843 | 4.1752 | [109.9126, 130.6559] |
| Temporal EMA | Round wall (ms) | 559.8928 | 16.8175 | [518.1157, 601.6698] |
| Temporal EMA | Python/Rust bridge total wall (ms) | 98.9606 | 0.4332 | [97.8844, 100.0368] |
| Temporal EMA | Rust algorithm phase sum (ms) | 87.6829 | 0.4575 | [86.5464, 88.8193] |
| Full hysteresis | Summed client-training call walls (ms) | 278.0557 | 11.4159 | [249.6972, 306.4143] |
| Full hysteresis | Summed server-validation call walls (ms) | 121.6129 | 5.4141 | [108.1635, 135.0623] |
| Full hysteresis | Round wall (ms) | 562.9718 | 20.1160 | [513.0009, 612.9426] |
| Full hysteresis | Python/Rust bridge total wall (ms) | 99.8283 | 1.0312 | [97.2666, 102.3900] |
| Full hysteresis | Rust algorithm phase sum (ms) | 88.2520 | 0.7789 | [86.3172, 90.1868] |

Generated artifacts: `run-metrics.csv`, `condition-summary.csv`, `round-summary.csv`, `final-metrics.svg`, and `round-trajectories.svg`.
