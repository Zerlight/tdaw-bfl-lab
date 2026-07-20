# Flower experiment adapters

The local simulator remains the reference implementation. The Flower path must pass the deterministic synthetic-round equivalence gate before the deployment is used for an experiment:

```bash
mise run bridge-build
uv run --project apps/federation --locked pytest \
  -c apps/federation/pyproject.toml \
  apps/federation/tests/test_flower_strategy.py::test_real_messages_match_shared_visible_aggregation
```

Adapter boundaries:

- `client_app.py`: Flower `ClientApp` wrapper around the shared PyTorch local-training function.
- `server_app.py`: dispatch between visible-update and aggregate-only server execution.
- `strategy.py`: visible-update custom strategy that converts individual client updates to a contiguous NumPy matrix and calls `tdaw_py.decide_and_aggregate`.
- `secaggplus.py`: the official Flower `SecAggPlusWorkflow`, an aggregate-only FedAvg boundary, four-stage timing, and Flower record-payload byte counting.
- `secaggplus_server.py` and `secaggplus_recorder.py`: secure-mode orchestration, centralized test evaluation, and aggregate-only artifacts.
- `identity.py` and `run_registry.py`: validated transport-node identity resolution and server-only run-artifact lookup.
- `deployment_readiness.py` and `deployment_compose_policy.py`: pre-submission join across the topology, registered keys and IDs, live node set, and resolved authenticated Compose policy.

The visible implementation follows Flower 1.32.x Deployment Runtime conventions while preserving this repository's algorithm and event contracts. The secure comparison follows the current official secure-aggregation example: a legacy-compatible `FitRes` is wrapped by `secaggplus_mod`, and the ServerApp runs `DefaultWorkflow(fit_workflow=SecAggPlusWorkflow(...))`.

## Aggregate-only SecAgg+ comparison

`flower-secaggplus` is intentionally separate from TDAW. The server never receives individual model updates, never calls the Rust TDAW policy, and never accepts fingerprints or training diagnostics reported by a client. The only model result available to the strategy is the reconstructed FedAvg aggregate. Centralized server evaluation reports global test loss and accuracy.

The committed profile uses explicit integer protocol counts matching the official example defaults. Validation requires at least three sampled clients, `num_shares >= 3`, `2 <= reconstruction_threshold < num_shares`, shares no greater than sampled clients, and an odd share count when it is below the sampled count. The selected-client count times `quantization_range` must remain strictly below `modulus_range`, and every manifest partition must retain a positive quantized sample weight. Round sampling uses the same seed-derived manifest client selector as the visible and local modes.

Each round records walls for setup, key sharing, masked-vector collection, unmasking, the complete protocol, centralized test evaluation, and the round. The masked-vector collection wall includes client training, masking, and transport; it is not presented as pure cryptographic time. Communication uses Flower's application-record `count_bytes()` convention and excludes protobuf metadata, transport framing, TLS, and container/network overhead. The baseline is one model send and one model return per sampled client; signed byte and ratio deltas report protocol overhead against that baseline.

Attacker assignment remains reproducible in the server-only `malicious-clients.private.json`. Client IDs are omitted from secure events and summaries, and the private artifact is outside the control API allowlist.

## Deployment target

After the mode-specific test gate passes, deploy through [`deploy/flower`](../../../../../deploy/flower) as long-lived standard Docker Compose infrastructure compatible with OrbStack and Docker Engine:

- Flower 1.32.1 images pinned by multi-architecture manifest digest;
- one long-lived SuperLink with persistent state;
- 10 explicit authenticated SuperNodes matching the checked-in topology manifest;
- a per-experiment active prefix of two to 10 logical clients for visible mode, or three to 10 for SecAgg+ (`client-00` through `client-(N-1)`), while the full fleet remains long-lived;
- run-scoped ServerApp/ClientApp processes launched through SuperExec;
- default Flower `subprocess` isolation on the SuperLink and every SuperNode;
- an optional authenticated `process` condition with external server/client SuperExec containers and TLS/HMAC-protected AppIO links;
- an authenticated out-of-band mapping from server-observed `Message.metadata.src_node_id` to the manifest partition and zero-padded logical ID.

Flower 1.32.1's server-side node listing exposes node IDs and status, not `node-config`. For recorded runs, enable TLS and CLI-managed SuperNode authentication, register one unique P-384 public key per topology entry, persist the returned node ID as a decimal string, and start that entry's named service with the matching private key and `partition-id`. Do not infer this binding from a client reply, container identity, or startup order. Each physical node declares the fleet capacity of 10 partitions; the run configuration separately chooses an active prefix of `N` partitions. Messages are sent only to identities in that registered prefix, and replies from any other node remain invalid. Scope history by project `run_id` so long-lived nodes cannot carry trust across experiments.

Do not restart client infrastructure between rounds. Report one-time image build, container startup, and federation readiness separately; keep Flower submission and SuperExec app-process launch in end-to-end orchestration timing. Only the Rust control API receives PostgreSQL credentials and writes run-registry entries. In the default profile, the SuperLink mounts the registry and artifact root for its colocated SuperExec; in the process condition, only the server SuperExec receives those mounts. The ServerApp consumes only the explicit absolute artifact path assigned by its registry entry. SuperNodes never receive application-data mounts; client SuperExecs receive only the read-only MNIST cache. Their visible-mode response contains a model delta, sample count, and bounded metrics; their secure-mode response contains a locally trained model and sample count protected by SecAgg+, with no client metric payload.

The control API treats the Flower federation as existing infrastructure. It submits/cancels Flower runs and records `flower_run_id` separately from the project's `run_id`; it does not mount the Docker Engine socket or create/destroy SuperNodes.

Official deployment references:

- [Flower secure aggregation example](https://flower.ai/docs/examples/flower-secure-aggregation.html)
- [Flower secure aggregation protocols](https://flower.ai/docs/framework/explanation-ref-secure-aggregation-protocols.html)
- [Flower Docker Compose quickstart](https://flower.ai/docs/framework/docker/tutorial-quickstart-docker-compose.html)
- [Flower application isolation modes](https://flower.ai/docs/framework/docker/run-as-subprocess.html)
- [Flower SuperNode authentication](https://flower.ai/docs/framework/how-to-authenticate-supernodes.html)
- [Flower TLS connections](https://flower.ai/docs/framework/how-to-enable-tls-connections.html)
