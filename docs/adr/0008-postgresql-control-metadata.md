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

## Consequences

- The control API gains durable, queryable metadata once the priority P1 persistence task is implemented.
- Local API development and database-backed tests require Docker Compose or OrbStack.
- PostgreSQL is the only planned persistence service; another database or queue requires a separate demonstrated need.
- Development credentials are local-only and cannot be reused for shared or production deployments.
- Run artifacts remain inspectable without PostgreSQL and do not duplicate full model updates in the database.
