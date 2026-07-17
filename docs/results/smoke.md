# Five-round smoke result

Status: **passed on macOS arm64 under the pinned mise toolchain** on 2026-07-17.

## Reproducibility record

- Git commit: `13d2bc0066173ebca1ed9d7f95ecb20150af6900`
- Seed: `20260717`
- Reference run: `.data/runs/smoke-tdaw-signflip-20260717T110750Z-f9950c2c`
- Summary SHA-256: `22da19785d0b27f61ab22f81071b7d89e94d0a6534f9c5c297974866c7d2360d`
- Configuration hash: `9464628f2344059d666c09a5064512bb88b2c34e65c43f7ce7f3745ba0db2b65`
- Partition manifest hash: `aef71d8c6ec17c2e3bd3964df085d13a174c1b79e2bd9f0ba750974a3b1cf165`
- Result: five rounds completed; final and best test accuracy were both `0.613`, with final test loss `1.9102624816894531`.
- Artifact check: all six expected files were present and all 47 JSONL events validated against `schemas/event.schema.json` with format checking enabled.

A same-seed companion run at `.data/runs/smoke-tdaw-signflip-20260717T110648Z-b9177575` selected the same five clients and the same malicious client (`client-03`) in every round. Configuration and partition hashes matched. Scientific summary values were identical after excluding run IDs and wall-clock timings.

## Weighting behavior

| Round | Anomaly score | Trust | Accepted | Malicious weight | Honest total weight |
| ---: | ---: | ---: | :---: | ---: | ---: |
| 1 | 0.4224 | 0.6755 | yes | 0.0561 | 0.9439 |
| 2 | 0.6771 | 0.5413 | yes | 0.0189 | 0.9811 |
| 3 | 0.7006 | 0.4870 | yes | 0.0147 | 0.9853 |
| 4 | 0.7264 | 0.4379 | yes | 0.0116 | 0.9884 |
| 5 | 0.7341 | 0.4016 | yes | 0.0101 | 0.9899 |

`client-03` was clipped in every round and no aggregation fallback was used. The client remained accepted, so threshold-based detector TPR stayed at zero; the observed defense was clipping plus strong downweighting, not rejection. Its weight fell by about 82% from round 1 to round 5 while test accuracy rose from `0.265` to `0.613`. This satisfies the expected qualitative smoke check but is not a publication claim.

## Rust timing

Milliseconds per round from the reference run:

| Round | Bridge wall | Fingerprint | Scoring | Aggregation |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 16.292 | 7.348 | 0.042 | 3.804 |
| 2 | 17.328 | 10.101 | 0.027 | 3.931 |
| 3 | 17.301 | 10.226 | 0.018 | 3.531 |
| 4 | 17.424 | 10.309 | 0.018 | 3.853 |
| 5 | 17.224 | 10.105 | 0.014 | 3.835 |
