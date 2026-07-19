# Decision log

This file summarizes active decisions. Detailed rationale is in `docs/adr/`.

| ID | Decision | Status |
|---|---|---|
| ADR-0001 | Start in **research-visible update mode**; add Flower SecAgg+ only as a separate comparison mode. | Accepted |
| ADR-0002 | Implement fingerprints, temporal trust, weighting, clipping, and aggregation in pure Rust; expose them to Python through PyO3/maturin. | Accepted |
| ADR-0003 | Use SWR polling first; do not add WebSockets until polling is demonstrably insufficient. | Accepted |
| ADR-0004 | Call transmitted objects **model updates/model deltas** unless an experiment uses exactly one local optimizer step and explicitly treats the delta as a gradient proxy. | Accepted |
| ADR-0005 | Use MNIST with an MLP as the default workload; a tiny CNN is optional and not part of the first vertical slice. | Accepted |
| ADR-0006 | Use a small server-held calibration/validation subset in the relaxed research mode. | Accepted |
| ADR-0007 | Pin ESLint 9.39.5 and TypeScript 6.0.3 because the Next.js 16 lint stack does not support ESLint 10 or TypeScript 7; align `@types/node` 24.13.3 with the pinned Node.js 24 runtime. | Accepted |
| ADR-0008 | Use PostgreSQL through SQLx for control-plane metadata, run locally with standard Docker Compose compatible with OrbStack; keep run artifacts on disk. | Accepted |
| ADR-0009 | Keep the single-process simulator as the reference and use a long-lived Flower Compose federation for multi-container training. | Accepted |
| ADR-0010 | Omit missing optional fingerprint evidence from temporal drift instead of substituting numeric zero. | Accepted |
| ADR-0011 | Enforce experiment schemas as executable reproducibility boundaries for local runs. | Accepted |
| ADR-0012 | License first-party repository source and documentation under MIT; retain third-party terms. | Accepted |
| ADR-0013 | Run Flower SecAgg+ as FedAvg-only aggregate-observable workflow and report protocol payload estimates separately from transport bytes. | Accepted |
