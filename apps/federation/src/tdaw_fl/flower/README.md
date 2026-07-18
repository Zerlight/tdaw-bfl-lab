# Flower visible-update adapter

The local simulator remains the reference implementation. The Flower path must pass the deterministic synthetic-round equivalence gate before the deployment is used for an experiment:

```bash
mise run bridge-build
uv run --project apps/federation --locked pytest \
  -c apps/federation/pyproject.toml \
  apps/federation/tests/test_flower_strategy.py::test_real_messages_match_shared_visible_aggregation
```

Adapter boundaries:

- `client_app.py`: Flower `ClientApp` wrapper around the shared PyTorch local-training function.
- `server_app.py`: Flower `ServerApp` composition and run configuration.
- `strategy.py`: visible-update custom strategy that converts individual client updates to a contiguous NumPy matrix and calls `tdaw_py.decide_and_aggregate`.
- `identity.py` and `run_registry.py`: validated transport-node identity resolution and server-only run-artifact lookup.
- `deployment_readiness.py`: pre-submission join across the topology, registered keys and IDs, live node set, and resolved authenticated Compose policy.
- `secaggplus.py`: unimplemented placeholder for a future aggregate-only comparison; it is not part of Phase 4.

The implementation follows the current official Flower 1.32.x PyTorch quickstart and Deployment Runtime conventions while preserving this repository's algorithm and event contracts.

## Deployment target

After simulation equivalence passes, deploy `flower-visible` through [`deploy/flower`](../../../../../deploy/flower) as long-lived standard Docker Compose infrastructure compatible with OrbStack and Docker Engine:

- Flower 1.32.1 images pinned by multi-architecture manifest digest;
- one long-lived SuperLink with persistent state;
- five explicit smoke SuperNodes matching the checked-in topology manifest;
- run-scoped ServerApp/ClientApp processes launched through SuperExec;
- explicit Flower `subprocess` isolation on the SuperLink and every SuperNode;
- an authenticated out-of-band mapping from server-observed `Message.metadata.src_node_id` to the manifest partition and zero-padded logical ID.

Flower 1.32.1's server-side node listing exposes node IDs and status, not `node-config`. For recorded runs, enable TLS and CLI-managed SuperNode authentication, register one unique P-384 public key per topology entry, persist the returned node ID as a decimal string, and start that entry's named service with the matching private key and `partition-id`. Do not infer this binding from a client reply, container identity, or startup order. Reject unknown, duplicate, or remapped source-node identities, and scope history by project `run_id` so long-lived nodes cannot carry trust across experiments.

Do not restart client infrastructure between rounds. Report one-time image build, container startup, and federation readiness separately; keep Flower submission and SuperExec app-process launch in end-to-end orchestration timing. Only the Rust control API receives PostgreSQL credentials and writes run-registry entries. The SuperLink mounts that registry read-only and the artifact root read-write; the ServerApp consumes only the explicit absolute artifact path assigned by its registry entry. Training nodes mount neither and return model deltas, sample counts, and bounded metrics through Flower.

The control API treats the Flower federation as existing infrastructure. It submits/cancels Flower runs and records `flower_run_id` separately from the project's `run_id`; it does not mount the Docker Engine socket or create/destroy SuperNodes.

Official deployment references:

- [Flower Docker Compose quickstart](https://flower.ai/docs/framework/docker/tutorial-quickstart-docker-compose.html)
- [Flower application isolation modes](https://flower.ai/docs/framework/docker/run-as-subprocess.html)
- [Flower SuperNode authentication](https://flower.ai/docs/framework/how-to-authenticate-supernodes.html)
- [Flower TLS connections](https://flower.ai/docs/framework/how-to-enable-tls-connections.html)
