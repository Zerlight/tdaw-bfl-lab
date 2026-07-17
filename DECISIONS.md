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
