# ADR-0001: Research-visible updates first

- Status: Accepted
- Date: 2026-07-17

## Context

Current-round server-side fingerprints, candidate validation, and client-specific weights require the server to inspect individual model updates. Secure aggregation deliberately hides those updates.

## Decision

The primary modes are `local-research` and `flower-visible`, both with server-visible individual deltas. Flower SecAgg+ is added later as a separate aggregate-only comparison.

## Consequences

- The core experiment is easy to implement and inspect.
- The default mode is not privacy preserving against the server.
- Real sensitive data is prohibited.
- TDAW metrics are unavailable in SecAgg+ mode unless a future secure-computation protocol is introduced.
