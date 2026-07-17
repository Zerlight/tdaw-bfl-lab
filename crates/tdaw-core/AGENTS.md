# tdaw-core instructions

This crate is the authoritative algorithm implementation.

- Keep it pure Rust: no Python, Flower, Tokio, filesystem, network, or UI dependencies.
- Public functions must be deterministic for identical inputs/configs.
- Validate dimensions and finite values; return typed errors rather than panicking.
- Keep fingerprints interpretable and small. New features require docs and tests.
- Preserve component scores and reason codes for explainability.
- Do not use malicious ground-truth labels in any scoring function.
- Benchmark conversions outside this crate; benchmarks here measure algorithm work only.
- Every formula change must update `docs/02-algorithm-spec.md`.

Required command:

```bash
cargo test -p tdaw-core
cargo clippy -p tdaw-core --all-targets -- -D warnings
```
