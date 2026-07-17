# Priority P1 experiment-coverage result

Status: **passed on macOS arm64 under the pinned mise toolchain** on 2026-07-17.

## Reproducibility record

- Git commit: `687e25b819b083c858bee6db00cfeb86153aff1e`
- Seed: `20260717` for every run.
- Environment: macOS `15.7.4` arm64, Python `3.13.14`, PyTorch `2.13.0`, torchvision `0.28.0`, NumPy `2.5.1`, Flower `1.32.1`, and `tdaw_py` `0.1.0`.
- Matched configs: `configs/tdaw-fingerprint-only-signflip.toml`, `configs/tdaw-ema-signflip.toml`, and `configs/tdaw-full-signflip.toml`.
- Matched run directories:
  - `.data/runs/fingerprint-only-signflip-20260717T131802Z-1162a5de`
  - `.data/runs/ema-signflip-20260717T131811Z-434ae4f4`
  - `.data/runs/full-signflip-20260717T131818Z-6e4d331b`
- Matched summary SHA-256 values, in the same order: `262cca16df72e588864cc7c368180b80df21dd85b8cf0df98cbb28e5abe5bb77`, `bc8b6f03da4d4adc357dcc03b9b471ec8ee40dbd4a2e5aa7c1094a85c2437429`, and `7c1f13b42cf2f41f13fc31df61aa0c28679bcc8048d0ee8ee9252eb5617983d8`.
- Sweep directory: `.data/sweeps/p1-coverage-20260717T131838Z`.
- Sweep summary SHA-256: JSON `8771799fb9f7fb3aec6eba6ea2baff500802455497143108ade4cf415abdbd85`; CSV `368bfb4b37645bf155a535bc0749a64384719736ca2545e50798e9352e3e6973`.
- Artifact checks: all three matched runs and all nine sweep cells completed. All 12 environment snapshots identify the Git commit above. The 564 emitted events validate against `schemas/event.schema.json` as version `2.0.0`; all seven committed configs and nine resolved sweep configs validate against `schemas/experiment.schema.json`.

## Matched ablations

The three runs share the IID partition hash `aef71d8c6ec17c2e3bd3964df085d13a174c1b79e2bd9f0ba750974a3b1cf165` and malicious client `client-04`. They differ only in the named temporal state path and its declared coefficients.

| Variant | Final accuracy | Final loss | TPR | FPR | Malicious mass | Oracle distance |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Fingerprint only | 0.673 | 1.8781 | 1.0 | 0.0 | 0.0 | 0.0 |
| Temporal EMA | 0.668 | 1.8850 | 1.0 | 0.0 | 0.0 | 0.000876 |
| Full innovation/hysteresis | 0.666 | 1.8851 | 1.0 | 0.0 | 0.0 | 0.001677 |

The state-path evidence is distinct: fingerprint-only emitted no per-client temporal distances and no nonzero anomaly innovations; EMA emitted no temporal distances and six nonzero innovation diagnostics; full emitted 20 temporal distances and six nonzero innovations. EMA has zero worsening/recovery coefficients, so its innovations remain diagnostic, while full applies the hysteresis terms.

Mean milliseconds per round:

| Variant | Training | Validation | Fingerprint | Score/weight | Aggregate | Input JSON serialize | Output JSON serialize | Bridge wall | Round wall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Fingerprint only | 73.387 | 37.777 | 9.854 | 0.026 | 3.241 | 0.035 | 0.124 | 16.869 | 150.169 |
| Temporal EMA | 87.244 | 40.743 | 9.823 | 0.028 | 3.241 | 0.050 | 0.113 | 16.440 | 168.849 |
| Full innovation/hysteresis | 72.970 | 36.840 | 9.658 | 0.032 | 3.272 | 0.067 | 0.115 | 16.369 | 148.580 |

These wall times are descriptive checks from one short sequential run per variant, not a performance benchmark.

## Paired coverage sweep

The sweep crossed malicious fractions `0`, `0.2`, and `0.4` with IID, Dirichlet `alpha = 1.0`, and Dirichlet `alpha = 0.3`. The attacker sets were nested (`[]`, `[client-04]`, `[client-01, client-04]`), and every fraction within a data level reused the same partition-manifest hash.

| Data level | Malicious fraction | Final accuracy | Final TPR | Malicious mass | Oracle distance |
| --- | ---: | ---: | ---: | ---: | ---: |
| IID | 0.0 | 0.658 | null | 0.0 | 0.00149 |
| IID | 0.2 | 0.661 | 0.0 | 0.01001 | 0.00663 |
| IID | 0.4 | 0.582 | 0.0 | 0.02667 | 0.01634 |
| Dirichlet `alpha = 1.0` | 0.0 | 0.637 | null | 0.0 | 0.01211 |
| Dirichlet `alpha = 1.0` | 0.2 | 0.588 | 0.0 | 0.01249 | 0.01273 |
| Dirichlet `alpha = 1.0` | 0.4 | 0.192 | 0.0 | 0.10600 | 0.08871 |
| Dirichlet `alpha = 0.3` | 0.0 | 0.529 | null | 0.0 | 0.05257 |
| Dirichlet `alpha = 0.3` | 0.2 | 0.445 | 0.0 | 0.04386 | 0.08286 |
| Dirichlet `alpha = 0.3` | 0.4 | 0.444 | 0.0 | 0.16562 | 0.20817 |

The no-attacker cells correctly report TPR as `null`, not zero. In the malicious cells, final TPR is zero at the declared `0.01` low-weight threshold, even though malicious weight mass and oracle distance increase with attack fraction and heterogeneity. The IID 20% attacker finishes at weight mass `0.0100068`, just above the threshold. This result proves that the coverage and metric contracts execute; it does **not** establish robust performance for the smoke configuration.

The consolidated JSON is the atomic checkpoint authority and the CSV is its derived table. The final CSV has one header plus nine rows, all 18 child process logs are present, and no checkpoint temporary files remain.

## Verification

`mise run check` passed at the recorded code revision: doctor, format checks, Clippy with warnings denied, 11 Rust tests, Ruff, strict mypy, 58 Python tests, web lint/typecheck, native builds, and the production Next.js build. The web lint step retains two pre-existing React Compiler compatibility warnings and no errors.
