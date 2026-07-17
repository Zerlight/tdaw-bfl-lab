# ADR-0009: Long-lived Flower federation for containerized training

- Status: Accepted
- Date: 2026-07-17

## Context

The single-process simulator is the deterministic reference for algorithm experiments. A Flower deployment is still needed to measure transport and orchestration overhead and to exercise real client/server boundaries. Starting a container for every client in every round would add setup noise, complicate failure recovery, and turn container lifecycle into part of the measured training path.

Temporal trust also depends on stable logical client identity across rounds. Anonymous Compose replicas are insufficient unless their Flower node and partition identities are assigned deterministically.

## Decision

Keep `local-research` as one supervised Python process that simulates all logical clients. Implement `flower-visible` as a long-lived Docker Compose federation compatible with OrbStack and Docker Engine:

- one long-lived Flower SuperLink;
- one explicitly configured SuperNode per logical client in the workshop matrix;
- run-scoped ServerApp/ClientApp processes launched through SuperExec;
- a run-scoped mapping from server-observed Flower source node ID to a zero-padded logical ID such as `client-00`, derived from SuperNode `node-config` `partition-id` and the run's materialized partition manifest;
- Flower's default `subprocess` isolation, where the SuperLink and every SuperNode auto-start a SuperExec in the same container environment;
- an optional full `process` isolation profile with one external server-side SuperExec and one external client-side SuperExec per SuperNode.

The federation starts independently of an experiment and stays alive across rounds and runs. The control API supervises one process for `local-research`; for Flower modes, it submits or cancels a run against the existing SuperLink and records `flower_run_id` separately from the project UUID `run_id`. It does not create or destroy training containers and must not receive the Docker Engine socket.

Only the Rust control API receives PostgreSQL credentials. The local runner/ServerApp receives its unique run-artifact path and owns JSONL events, summaries, and other artifacts. Training nodes receive the global model, run configuration, and local partition access, then return model deltas, sample counts, and bounded metrics through Flower; they receive neither database credentials nor artifact write access.

For each Flower reply, the server resolves the observed source node ID through the run's deployment/partition mapping to the logical client ID. Unknown, duplicate, or remapped identities fail the run, and no client-reported ID is trusted for TDAW. Trust history is keyed by project `run_id` plus logical client ID, preventing state from leaking across experiments on the long-lived federation.

## Consequences

- Local and Flower-visible results can be paired without counting container startup as round time.
- Flower submission and SuperExec app-process launch remain part of end-to-end orchestration timing.
- A ten-client deployment requires ten explicit SuperNodes, so CPU and memory limits must be measured and recorded.
- Compose service scaling is not sufficient by itself because each logical client needs a stable manifest-backed identity.
- `subprocess` isolation minimizes container count; the optional `process` profile measures the cost of external SuperExec containers explicitly.
- Container failure is recorded as dropout/infrastructure failure, not as a malicious model update.
- Multi-machine Flower deployment requires TLS plus SuperNode authentication/registration; the local insecure profile stays confined to the private Compose network and loopback-bound control endpoints.
- This topology does not provide secure aggregation or hide individual updates from the server.
