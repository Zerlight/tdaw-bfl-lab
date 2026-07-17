# Results directory

Commit only compact, reviewable result summaries and scripted plot inputs. Do not commit MNIST data, full model vectors, client updates, virtual environments, or large run directories.

Every result note must identify:

- Git commit and environment snapshot;
- exact committed config(s) and seed(s);
- successful/failed run count;
- aggregation/attack/partition conditions;
- model utility, robustness, and timing metrics;
- limitations and unexpected behavior.

Verified notes:

- `smoke.md`: five-round vertical-slice smoke result.
- `p1-experiment-coverage.md`: matched TDAW ablations and the paired malicious-fraction/non-IID sweep.
