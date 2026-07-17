# Five-round smoke result

Status: **passed on macOS arm64 under the pinned mise toolchain** on 2026-07-18.

## Reproducibility record

- Git commit: `97dbbce90d8180bf3442e7b681a69a3ce72c8b21` (clean worktree recorded by the run)
- Seed: `20260717`
- Reference run: `.data/runs/smoke-tdaw-signflip-20260717T180943Z-2fce3a55`
- Summary SHA-256: `a66a5c5df4ae95f8d78a837abf4aa0bc144d3458fd04d602f316dffa9e38819d`
- Configuration hash: `cbf3252c1b951e27a799927dbe02ead2879fcf3b6ecfe1662ca370981d51e3a5`
- Partition manifest hash: `6dd8f69bc757869395556fe379e671a0456b3266558023d8730aa5481e2fbc5a`
- Calibration label histogram: `[19, 22, 22, 32, 24, 14, 38, 35, 27, 23]`.
- Result: five rounds completed; final and best test accuracy were both `0.712`, with final test loss `1.840512367248535`.
- Artifact check: `mise run run-smoke` verified all six expected files, their cross-file IDs and hashes, Git provenance, and all 47 JSONL events against `schemas/event.schema.json` with format checking enabled.

A same-seed companion run at `.data/runs/smoke-tdaw-signflip-20260717T181010Z-b921d35d` produced the same resolved configuration, partition manifest, malicious client (`client-04`), per-round client selections, and global-model checksums. Scientific summary values were identical after excluding run IDs and wall-clock timings.

## Weighting behavior

| Round | Anomaly score | Trust | Accepted | Malicious weight | Honest total weight |
| ---: | ---: | ---: | :---: | ---: | ---: |
| 1 | 0.4275 | 0.6745 | yes | 0.0552 | 0.9448 |
| 2 | 0.7063 | 0.5287 | yes | 0.0169 | 0.9831 |
| 3 | 0.7264 | 0.4726 | yes | 0.0132 | 0.9868 |
| 4 | 0.7483 | 0.4230 | yes | 0.0106 | 0.9894 |
| 5 | 0.7611 | 0.3829 | yes | 0.0089 | 0.9911 |

`client-04` was clipped in every round and no aggregation fallback was used. It remained accepted, but its round-5 weight fell below the declared `0.01` detector threshold, so TPR was `1.0` in that round. Its weight fell by about 84% from round 1 to round 5 while test accuracy rose from `0.197` to `0.712`. This satisfies the expected qualitative smoke check but is not a publication claim.

## Rust timing

Milliseconds per round from the reference run:

| Round | Bridge wall | Fingerprint | Scoring | Aggregation |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 16.818 | 6.812 | 0.064 | 6.730 |
| 2 | 26.014 | 15.766 | 0.044 | 6.741 |
| 3 | 26.789 | 16.303 | 0.048 | 6.672 |
| 4 | 26.618 | 16.352 | 0.034 | 6.888 |
| 5 | 26.420 | 16.116 | 0.035 | 6.711 |
