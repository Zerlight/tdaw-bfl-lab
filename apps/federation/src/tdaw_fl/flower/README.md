# Flower adapter staging area

The local simulator is the priority P0 reference implementation. Port it to Flower only after the same deterministic synthetic round can be shown to produce an equivalent aggregate.

Planned files:

- `client_app.py`: Flower `ClientApp` wrapper around the shared PyTorch local-training function.
- `server_app.py`: Flower `ServerApp` composition and run configuration.
- `strategy.py`: visible-update custom strategy that converts individual client updates to a contiguous NumPy matrix and calls `tdaw_py.decide_and_aggregate`.
- `secaggplus.py`: separate aggregate-only comparison profile; it must disable per-client server-side fingerprinting.

Do not copy an old Flower tutorial API from memory. Generate a current official PyTorch quickstart on the target machine, then adapt its current `ClientApp`/`ServerApp` conventions while preserving this repository's algorithm and event contracts.

## Deployment target

After simulation equivalence passes, deploy `flower-visible` as long-lived infrastructure through standard Docker Compose compatible with OrbStack and Docker Engine:

- one pinned, long-lived Flower SuperLink;
- one explicitly configured SuperNode per logical client;
- run-scoped ServerApp/ClientApp processes launched through SuperExec;
- a run-scoped mapping from server-observed `Message.metadata.src_node_id` to the zero-padded logical ID, such as `client-00`, derived from SuperNode `node-config` `partition-id` and the run's materialized partition manifest;
- Flower `subprocess` isolation by default, with the SuperLink and every SuperNode auto-starting a SuperExec in the same container environment;
- an optional full `process` isolation profile with one external server-side SuperExec and one external client-side SuperExec per SuperNode.

Do not trust a client-reported ID for TDAW. Reject unknown, duplicate, or remapped source-node identities, and scope history by project `run_id` so long-lived nodes cannot carry trust across experiments. Do not use anonymous Compose scaling unless it can prove the required run-scoped mapping.

Do not restart client infrastructure between rounds. Report one-time image build, container startup, and federation readiness separately; keep Flower submission and SuperExec app-process launch in end-to-end orchestration timing. Only the Rust control API receives PostgreSQL credentials. The ServerApp receives its unique run-artifact path and is the sole writer of events/artifacts; training nodes receive the global model/run config and return model deltas, sample counts, and bounded metrics through Flower.

The control API treats the Flower federation as existing infrastructure. It submits/cancels Flower runs and records `flower_run_id` separately from the project's `run_id`; it does not mount the Docker Engine socket or create/destroy SuperNodes.

Official deployment references:

- [Flower Docker Compose quickstart](https://flower.ai/docs/framework/docker/tutorial-quickstart-docker-compose.html)
- [Flower application isolation modes](https://flower.ai/docs/framework/docker/run-as-subprocess.html)
- [Flower multi-machine Docker Compose deployment](https://flower.ai/docs/framework/docker/tutorial-deploy-on-multiple-machines.html)
