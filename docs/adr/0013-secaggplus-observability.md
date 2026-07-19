# ADR-0013: SecAgg+ observability and overhead contract

- Status: Accepted
- Date: 2026-07-19

## Context

Flower SecAgg+ hides each client's unmasked model parameters from server application code. The official Flower 1.32.1 example combines `SecAggPlusWorkflow` in the `ServerApp` with `secaggplus_mod` in the `ClientApp`. The workflow securely reconstructs a sample-weighted aggregate, so the visible-update TDAW strategy cannot be reused.

The comparison still needs reproducible systems-cost measurements. Flower records contain countable application payloads, but those counts exclude transport framing and are not equivalent to network-interface byte counters.

## Decision

- `flower-secaggplus` is a separate aggregate-only mode restricted to FedAvg with server candidate validation disabled.
- Public events, API responses, and UI views expose no malicious-client identities, `client_decision`, fingerprint, anomaly, trust, contribution-weight, detector, or honest-oracle evidence in this mode. The deterministic attacker assignment remains only in a server-side private reproducibility artifact.
- The server may expose global model utility, sampled/contributing/dropout counts, resolved share threshold, and server-observed SecAgg+ stage wall times.
- Communication overhead uses Flower `Record.count_bytes()` totals observed at the server boundary. Artifacts label this `flower_record_count_bytes` and state that transport framing is excluded.
- The same payload estimate records the paired plain-model baseline, absolute overhead, and ratio. Flower runtime traffic reported by deployment tooling is a separate transport-level observation and must not be silently substituted.
- Client-reported metrics are not security evidence. No client-reported fingerprint or predicate is accepted as a replacement for server-side TDAW.

## Consequences

- SecAgg+ results compare privacy/observability and systems cost, not TDAW robustness.
- Model quantization/clipping and the multi-stage protocol may affect utility and runtime, so the resolved protocol configuration is part of every run record.
- The server still observes protocol metadata, selected nodes, failures, and masked messages; this mode does not claim to hide all metadata or provide production security by itself.
- TLS, authenticated SuperNodes, and the existing long-lived federation readiness boundary remain prerequisites for recorded deployment runs.
