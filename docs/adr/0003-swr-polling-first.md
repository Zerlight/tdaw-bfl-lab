# ADR-0003: SWR polling before streaming transports

- Status: Accepted
- Date: 2026-07-17

## Context

Experiment rounds last much longer than a one-second status poll, and the workshop has limited implementation time. WebSockets or server-sent events add process lifecycle and reconnect complexity.

## Decision

Use SWR polling for experiment status, metrics, and selected-round client decisions. Disable polling for terminal states. Add a streaming transport only if measured UX or server-load problems justify it.

## Consequences

- Simpler frontend/backend contracts.
- Up to approximately one polling interval of display latency.
- API endpoints should support incremental ranges or lightweight summaries if event volume grows.
