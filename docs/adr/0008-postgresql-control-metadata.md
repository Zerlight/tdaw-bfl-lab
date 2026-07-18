# ADR-0008: PostgreSQL for control-plane metadata

- Status: Accepted
- Date: 2026-07-17

## Context

Experiment records must survive control API restarts and support deterministic lifecycle queries. The simulator already writes resolved configs, versioned JSONL events, summaries, logs, and other artifacts to per-run directories; duplicating those artifacts in a database would create competing sources of truth.

The workshop development environment uses OrbStack, while CI and other contributors may use Docker Engine. The local database workflow therefore needs a portable container definition rather than host-specific installation steps.

## Decision

Use PostgreSQL through SQLx for control-plane experiment metadata. Run PostgreSQL from a standard Docker Compose service that is compatible with both OrbStack and Docker Engine. Keep resolved configs, JSONL events, summaries, logs, and other run artifacts in per-run directories.

Only the Rust control API receives PostgreSQL credentials. Local runner/ServerApp processes receive only their unique run-artifact path, and training nodes receive neither database credentials nor artifact write access.

The container must bind only to loopback, use a named volume, declare a readiness check, and pin its PostgreSQL image. Schema changes use committed SQLx migrations, and integration tests use isolated temporary PostgreSQL databases.

The control API uses `sysinfo` at spawn and during startup reconciliation to bind a local PID to its operating-system birth time, executable, and complete argument vector. Because a portable identity check followed by a numeric orphan-PID signal is not atomic, restart recovery instead writes an exclusive cooperative stop request inside the UUID-scoped artifact directory and waits for the matching controlled runner to exit. This closes the PID-reuse and crash-recovery gaps without shell commands, Docker access, or an environment-specific `/proc` implementation.

After Flower returns a run ID, an unconfirmed normal transition is reloaded for ambiguous-commit detection. If it was not committed, PostgreSQL retains the ID and a typed start-compensation cancellation request so cancellation can retry after API restart. When both PostgreSQL retention and Flower cancellation are temporarily unavailable, the live API retains the ID in a periodic in-memory recovery set instead of releasing it after the HTTP request. Flower 1.32's non-idempotent submission boundary still has an unavoidable process/host-crash window before that ID reaches PostgreSQL; closing it requires a Flower lookup or idempotency contract keyed by the project UUID.

## Consequences

- The control API owns durable, queryable lifecycle metadata while artifacts remain on disk.
- Local API development and database-backed tests require Docker Compose or OrbStack.
- PostgreSQL is the only planned persistence service; another database or queue requires a separate demonstrated need.
- Development credentials are local-only and cannot be reused for shared or production deployments.
- Run artifacts remain inspectable without PostgreSQL and do not duplicate full model updates in the database.
