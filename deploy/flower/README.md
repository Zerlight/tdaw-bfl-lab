# Flower deployment

This directory defines a 10-node workshop federation. It is long-lived infrastructure: one SuperLink and 10 explicit authenticated SuperNodes stay up across rounds and runs. Visible-update experiments select a contiguous prefix of two to 10 logical clients, while SecAgg+ experiments select three to 10; the default profile uses explicit `subprocess` isolation, so the services auto-start colocated SuperExecs for run-scoped `ServerApp` and `ClientApp` processes.

The same long-lived federation runs either `flower-visible` or the separate aggregate-only `flower-secaggplus` mode selected by each registered experiment. `compose.process.yaml` is an optional authenticated condition that externalizes one server-side SuperExec and one client-side SuperExec per SuperNode. It must be measured and reported separately; it does not replace the default subprocess condition.

## Gate: prove simulation equivalence first

Do not use the Compose path as an experiment condition until the deterministic synthetic-round equivalence test passes:

```bash
mise run bridge-build
uv run --project apps/federation --locked pytest \
  -c apps/federation/pyproject.toml \
  apps/federation/tests/test_flower_strategy.py::test_real_messages_match_shared_visible_aggregation
```

That test exercises real Flower messages and the same shared visible-update/Rust aggregation path used by `local-research`. Container startup is not evidence of scientific equivalence.

The separate SecAgg+ gate exercises the current official four-stage workflow with three persistent in-process clients and verifies the aggregate-only run artifacts:

```bash
uv run --project apps/federation --locked pytest \
  -c apps/federation/pyproject.toml \
  apps/federation/tests/test_flower_secaggplus.py
```

## Aggregate-only SecAgg+ mode

Register `configs/flower-secaggplus-smoke.toml` to run the secure comparison on this same federation. It uses Flower's `secaggplus_mod` and `SecAggPlusWorkflow` with FedAvg; it does not reuse server-side TDAW and does not ingest client fingerprints or client metric evidence. Distributed evaluation is disabled, so only centralized global-model test metrics are exposed.

Round timing separates the four protocol stages and the centralized test. The masked-vector collection stage includes local training, masking, and network waits. Communication totals use Flower application-record byte counts; they exclude protobuf/transport framing and TLS, so deployment-level transport counters should be recorded separately when available. Secure events and summaries contain aggregate counts, protocol timing, communication overhead, and global evaluation only. The deterministic attacker assignment is stored as `malicious-clients.private.json` on the server for reproducibility and is not exposed by the control API.

## Topology and trust boundary

`topology.json` is the checked-in deployment topology: partitions `0..9` map to `client-00..client-09` and the 10 named Compose services. `topology.process.json` preserves those identities and also records the one-to-one external SuperExec services. Every physical node declares `num-partitions=10`. A run with `data.num_clients = N` activates only `client-00` through `client-(N-1)`; `training.client_fraction` samples within that prefix. Anonymous scaling is not used, and changing run size never creates, destroys, or re-identifies a container.

Flower 1.32.1 does not expose a SuperNode's `node-config` through the server-side node listing. Therefore, a server cannot securely infer that an observed Flower node ID owns a partition. The accepted mapping is provisioned out of band:

1. give each manifest entry a unique P-384 key pair;
2. register that public key with the TLS-enabled, persistent SuperLink;
3. record the returned Flower node ID against the same manifest entry;
4. start only the named SuperNode with the matching private key and `partition-id`;
5. resolve server-observed `Message.metadata.src_node_id` through that materialized map.

Never derive identity from a metric returned by a client, a container name, a Compose ordinal, or a client-reported partition. Reject unknown, duplicate, or remapped node IDs. Store Flower node IDs as decimal strings in JSON because they are unsigned 64-bit values and can exceed JavaScript's exact integer range; convert them to Python integers once at the validated ServerApp boundary.

The default `compose.yaml` uses Flower's insecure transport and is only a local plumbing smoke profile. It cannot prove the identity binding above. `compose.auth.yaml` adds TLS and CLI-managed per-node authentication and is the default profile for recorded `flower-visible` and `flower-secaggplus` runs. The process condition always layers `compose.process.yaml` after both files; it is not supported with insecure transport.

## Filesystem and credential boundaries

The resolved Compose deployment has no PostgreSQL credentials and no Docker Engine socket.

- In the default subprocess condition, SuperLink mounts `$TDAW_DATA_DIR/runs` read-write at `/app/artifacts`, `$TDAW_DATA_DIR/flower/run-registry` read-only at `/app/run-registry`, and the pre-fetched MNIST cache read-only. Its colocated server SuperExec inherits that container boundary.
- In the process condition, SuperLink mounts only Flower state. The external server SuperExec receives the artifact, registry, and read-only MNIST mounts plus `TDAW_FLOWER_RUN_REGISTRY=/app/run-registry`.
- Each validated `<project-run-uuid>.json` registry entry contains the one absolute `artifact_path` `/app/artifacts/<project-run-uuid>` assigned to that ServerApp; an artifact path is never accepted from shared Flower run config.
- In the default condition, each SuperNode mounts only the read-only MNIST cache. In the process condition, SuperNodes have no application-data mounts and each client SuperExec receives only that cache.
- SuperNodes and client SuperExecs receive neither the registry nor artifact mount, no server-only path environment value, and no database credentials.
- Only the Rust control API may write run-registry entries and receive PostgreSQL credentials. It submits against the existing federation; it does not create containers.

Start the API and Flower Compose with the same `TDAW_DATA_DIR`. The registry
mount targets `/app/run-registry` and `/app/artifacts` are fixed trust-boundary
paths and are not independently configurable.

The named `superlink-state` volume persists Flower's own state database, including authenticated node registrations. It is not the control-plane PostgreSQL database.

`subprocess` is a trusted-application boundary, not per-run filesystem isolation. The ServerApp shares the SuperLink container and UID, so trusted app code can technically read the other SuperLink mounts and TLS secret even though the control plane hands it only one registered `artifact_path`. The process condition separates Flower infrastructure from role-specific SuperExec containers and removes application mounts from SuperLink/SuperNodes. It still launches run-scoped app subprocesses inside long-lived SuperExec containers, so it is not per-run container or filesystem isolation.

## Images

The SuperLink, SuperNode, and server/client SuperExec base images are pinned to Flower 1.32.1 Python 3.13/Ubuntu 24.04 multi-architecture manifest digests, and the server-side Rust 1.97.1 builder image is pinned the same way. The image builds install application dependencies before startup; runtime dependency installation remains disabled.

The workshop containers are CPU-only. `apps/federation/uv.lock` resolves PyTorch and torchvision from PyTorch's explicit CPU index on every supported platform, and both images install the non-development project from that lock with `uv sync --locked`. The application declares the FAB-compatible Flower range `>=1.32.1,<1.33`, while the lock resolves exactly 1.32.1. Ray is not installed because this deployment and its equivalence harness do not use Flower's Ray simulation engine.

The SuperLink and server SuperExec images build and install `tdaw_py` with Rust 1.97.1 and maturin 1.14.1. The SuperNode and client SuperExec images do not contain the Rust aggregation extension because client training does not own aggregation policy.

Dockerfile-specific ignore files limit each build context to the application source, lockfile, and, for server-side images, the Rust workspace. Git metadata, `.data`, run artifacts, and `deploy/flower/secrets` are never sent to image builds. Record final image digests and the resolved package versions emitted by the ServerApp environment snapshot with every run even though dependency selection is locked.

Before validating Compose or building images, export the source provenance embedded in every role image and passed to app subprocesses:

```bash
export TDAW_GIT_COMMIT="$(git rev-parse HEAD)"
if test -z "$(git status --porcelain)"; then
  export TDAW_GIT_DIRTY=false
else
  export TDAW_GIT_DIRTY=true
fi
```

Compose has no provenance defaults. Image builds require a 40-character lowercase commit and a `true`/`false` dirty value; the runtime validates the same values again when producing the environment snapshot.

## FAB packaging

The repository and Flower application are MIT-licensed. FAB format 1 reads the full text from `apps/federation/LICENSE`, while the application dependency range has an inclusive Flower 1.32.1 lower bound. Validate the bundle from the repository root before submission:

```bash
uv run --project apps/federation --locked flwr build --app apps/federation
```

The generated `.fab` is a build artifact and must not be committed. The authenticated control-plane path owns run registration and submission; building a FAB alone does not authorize a recorded experiment.

## Local insecure smoke profile

Prerequisites are Docker Engine or OrbStack, Docker Compose v2, and the pinned local Python environment. Pre-fetch MNIST before starting the read-only mounts:

```bash
mkdir -p "${TDAW_DATA_DIR:-.data}/runs" \
  "${TDAW_DATA_DIR:-.data}/flower/run-registry"
uv run --project apps/federation --locked python -c \
  'from torchvision.datasets import MNIST; MNIST(".data/mnist", train=True, download=True); MNIST(".data/mnist", train=False, download=True)'
```

Compose is configured not to create bind-mount sources. Missing paths fail startup instead of producing root-owned or empty directories.

Flower images run as UID `49999`. On Linux, grant that UID write access to `.data/runs` and read access to the registry, MNIST cache, and credential files using your normal ownership or ACL policy before `compose up`. OrbStack/Docker Desktop file sharing may translate host ownership, but the effective permissions still need to be verified.

Validate and start the infrastructure:

```bash
docker compose --project-name tdaw-flower-smoke \
  -f deploy/flower/compose.yaml config --quiet
docker compose --project-name tdaw-flower-smoke \
  -f deploy/flower/compose.yaml \
  up --build --detach --wait --wait-timeout 300
```

Add a local-only Flower CLI connection to `~/.flwr/config.toml`:

```toml
[superlink.tdaw-local-insecure]
address = "127.0.0.1:9093"
insecure = true
```

This profile proves only that the pinned services can start and communicate. Do not use its automatically assigned node IDs or state volume as the trusted experiment mapping. Before authenticated provisioning, stop it and remove its isolated, untrusted state:

```bash
docker compose --project-name tdaw-flower-smoke \
  -f deploy/flower/compose.yaml down --volumes
```

## Authenticated provisioning

### 1. Prepare credentials

Generate disposable local-only credentials and an isolated Flower CLI configuration:

```bash
mise run flower-provision
export FLWR_HOME="$PWD/.data/flower/flwr-home"
```

The helper requires `openssl` and `ssh-keygen`, stages all output before publishing it, and refuses to replace any existing credential or CLI config. `--force` is the only replacement path and intentionally rotates the deployment identity. Its JSON output records certificate and public-key hashes plus the exact registration commands to run next.

Credential rotation is a coordinated identity reset, not an overwrite operation. The CLI refuses `--force` unless `--confirm-identity-state-reset` is also present and the old registration JSON and both transport maps have already been archived and removed. Before confirming, stop the federation and remove its `tdaw-flower-visible_superlink-state` volume so the new public keys cannot be confused with old registered node IDs. The script never deletes that persistent state automatically.

It creates one local CA, a SuperLink certificate covering `DNS:superlink` and `IP:127.0.0.1`, 10 unique OpenSSH P-384 authentication keypairs, one CA-signed AppIO certificate for each `supernode-00` through `supernode-09` DNS name, and 11 unique 32-byte raw SuperExec HMAC secrets. The latter AppIO/HMAC files are consumed only by the optional external `process` profile. All generated credentials remain under the ignored `deploy/flower/secrets/` path; the CLI config remains under ignored `.data/flower/flwr-home/config.toml` and defines `tdaw-local` with an absolute CA path.

An existing five-node local deployment cannot be expanded by inventing identities for the missing nodes. Archive and remove its registration responses and transport maps, stop the federation, remove the `tdaw-flower-visible_superlink-state` volume, then run `python scripts/provision_flower.py prepare --force --confirm-identity-state-reset` and register all 10 keys. This is a one-time coordinated identity migration; the normal per-experiment node-count control never rotates identities.

Flower containers run as UID `49999`, so mounted files must be readable by that user. On Linux, grant access with the host's normal ownership or ACL policy rather than weakening or committing the credentials.

### 2. Start only the persistent SuperLink

```bash
docker compose \
  -f deploy/flower/compose.yaml \
  -f deploy/flower/compose.auth.yaml \
  config --quiet

docker compose \
  -f deploy/flower/compose.yaml \
  -f deploy/flower/compose.auth.yaml \
  up --build --detach --wait --wait-timeout 300 superlink
```

Keep `FLWR_HOME="$PWD/.data/flower/flwr-home"` exported for every host `flwr` command. This uses the isolated `tdaw-local` connection created above and never changes `~/.flwr/config.toml`.

### 3. Register keys before starting SuperNodes

Register in topology order and preserve each machine-readable response separately:

```bash
mkdir -p .data/flower/registrations
uv run --project apps/federation --locked flwr supernode register deploy/flower/secrets/supernode-00.pub tdaw-local --format json > .data/flower/registrations/client-00.json
uv run --project apps/federation --locked flwr supernode register deploy/flower/secrets/supernode-01.pub tdaw-local --format json > .data/flower/registrations/client-01.json
uv run --project apps/federation --locked flwr supernode register deploy/flower/secrets/supernode-02.pub tdaw-local --format json > .data/flower/registrations/client-02.json
uv run --project apps/federation --locked flwr supernode register deploy/flower/secrets/supernode-03.pub tdaw-local --format json > .data/flower/registrations/client-03.json
uv run --project apps/federation --locked flwr supernode register deploy/flower/secrets/supernode-04.pub tdaw-local --format json > .data/flower/registrations/client-04.json
uv run --project apps/federation --locked flwr supernode register deploy/flower/secrets/supernode-05.pub tdaw-local --format json > .data/flower/registrations/client-05.json
uv run --project apps/federation --locked flwr supernode register deploy/flower/secrets/supernode-06.pub tdaw-local --format json > .data/flower/registrations/client-06.json
uv run --project apps/federation --locked flwr supernode register deploy/flower/secrets/supernode-07.pub tdaw-local --format json > .data/flower/registrations/client-07.json
uv run --project apps/federation --locked flwr supernode register deploy/flower/secrets/supernode-08.pub tdaw-local --format json > .data/flower/registrations/client-08.json
uv run --project apps/federation --locked flwr supernode register deploy/flower/secrets/supernode-09.pub tdaw-local --format json > .data/flower/registrations/client-09.json

mise run flower-materialize-map
```

Each response must contain `{"success":true,"node-id":...}`. The materialization command fails on missing, failed, non-`u64`, or duplicate registrations and on missing or reused public keys. It writes the ignored `.data/flower/transport-node-map.json` with quoted decimal node IDs and SHA-256 hashes of the exact registered `.pub` bytes. It refuses to replace an existing map without `--force`, and its JSON output records the map hash plus the exact readiness commands.

The committed readiness validator recomputes those hashes and joins the registration responses, topology, map, resolved Compose services, and live node set. When the control API writes a run-registry entry, it projects each node to exactly `observed_node_id`, `partition_id`, and `client_id`; provisioning-only fields do not enter the ServerApp identity schema.

Do not delete the `superlink-state` volume after registration. Re-registering keys against a fresh state database produces a different deployment identity map and requires a new materialized map.

### 4. Start the 10 authenticated SuperNodes

```bash
docker compose \
  -f deploy/flower/compose.yaml \
  -f deploy/flower/compose.auth.yaml \
  up --build --detach --wait --wait-timeout 300
```

Compose health checks call Flower's gRPC health service. They prove process liveness only. Federation readiness additionally requires the exact registered node set to be online:

```bash
uv run --project apps/federation --locked flwr supernode list tdaw-local --format json > .data/flower/online-nodes.json
docker compose \
  -f deploy/flower/compose.yaml \
  -f deploy/flower/compose.auth.yaml \
  config --format json > .data/flower/compose.auth.resolved.json

uv run --project apps/federation --locked python -m \
  tdaw_fl.flower.deployment_readiness \
  --topology deploy/flower/topology.json \
  --transport-map .data/flower/transport-node-map.json \
  --registration-responses .data/flower/registrations \
  --public-keys deploy/flower/secrets \
  --online-nodes .data/flower/online-nodes.json \
  --compose .data/flower/compose.auth.resolved.json
```

Run submission may begin only after this check succeeds. The validator also rejects PostgreSQL credentials, Docker Engine access, server-only mounts on SuperNodes, commands that do not match the selected topology, or mismatched private-key bindings. Persist the resolved topology, transport-node map hash, Flower run ID, project run ID, and dependency versions with every experiment.

Capture the authenticated deployment after readiness, supplying the separately measured one-time image build, service startup, and readiness durations in milliseconds:

```bash
mise run flower-capture-deployment -- \
  --build-ms "$FLOWER_BUILD_MS" \
  --startup-ms "$FLOWER_STARTUP_MS" \
  --readiness-ms "$FLOWER_READINESS_MS"
```

This writes ignored `.data/flower/deployment-evidence.subprocess.json`. The capture joins the resolved Compose policy to the running container image inventory and each image's OCI revision/dirty labels. It records exact service names, image IDs, platforms, authentication facts, topology and transport-map hashes, and CPU/memory limits. A missing limit is represented as `{"value":null,"policy":"unbounded_host_default"}` rather than being mistaken for a measured cap. The sanitized document contains no Compose commands, secret definitions, environment values other than the validated Git labels, or absolute host paths; see `deployment-evidence.example.json` for its shape.

For Flower starts, the control API defaults to this profile-specific filename. `TDAW_FLOWER_DEPLOYMENT_EVIDENCE` may select another absolute capture path. The API reads it only when materializing a Flower run, verifies that its version, isolation mode, topology, node count, and exact transport-map SHA-256 match the selected run boundary, and embeds the complete document plus the capture-file SHA-256 in `environment.json`. Local-research runs and API startup do not require a capture.

## Optional authenticated process condition

Use this condition only after the authenticated subprocess federation above is provisioned and its readiness check passes. It reuses the persistent SuperLink identity state and registered node IDs, but it has a separate topology manifest, transport-map artifact, resolved Compose artifact, and measurement label. Docker Compose 2.24.4 or newer is required because the overlay uses `!override` to remove application mounts from SuperLink and SuperNodes.

Stop the default services without deleting the identity volume, then materialize the process-specific map from the same registration responses:

```bash
docker compose \
  -f deploy/flower/compose.yaml \
  -f deploy/flower/compose.auth.yaml \
  down

mise run flower-materialize-map -- \
  --topology deploy/flower/topology.process.json
```

Resolve and start the process condition by layering the files in this exact order:

```bash
docker compose \
  -f deploy/flower/compose.yaml \
  -f deploy/flower/compose.auth.yaml \
  -f deploy/flower/compose.process.yaml \
  config --quiet

docker compose \
  -f deploy/flower/compose.yaml \
  -f deploy/flower/compose.auth.yaml \
  -f deploy/flower/compose.process.yaml \
  up --build --detach --wait --wait-timeout 300
```

The overlay configures Flower `process` isolation and explicit ServerAppIO/ClientAppIO addresses. Each AppIO server presents its CA-signed DNS certificate, and each AppIO pair also shares one unique HMAC secret. SuperExecs receive only the CA and their matching HMAC secret; they do not receive the AppIO server private key or a SuperNode authentication key.

Capture and validate the process condition independently:

```bash
uv run --project apps/federation --locked flwr supernode list tdaw-local --format json \
  > .data/flower/online-nodes.json
docker compose \
  -f deploy/flower/compose.yaml \
  -f deploy/flower/compose.auth.yaml \
  -f deploy/flower/compose.process.yaml \
  config --format json > .data/flower/compose.process.resolved.json

uv run --project apps/federation --locked python -m \
  tdaw_fl.flower.deployment_readiness \
  --topology deploy/flower/topology.process.json \
  --transport-map .data/flower/transport-node-map.process.json \
  --registration-responses .data/flower/registrations \
  --public-keys deploy/flower/secrets \
  --online-nodes .data/flower/online-nodes.json \
  --compose .data/flower/compose.process.resolved.json
```

The canonical process policy has 22 services: SuperLink, 10 SuperNodes, one server SuperExec, and 10 client SuperExecs. Readiness rejects plaintext or cross-wired AppIO, missing HMAC bindings, unpinned SuperExec images, application mounts on SuperLink/SuperNodes, server mounts on client roles, PostgreSQL credentials, and Docker Engine access. Record process-mode image digests, resource limits, one-time startup/readiness time, and SuperExec app-launch time separately from the default subprocess condition.

After the process readiness command succeeds, capture its separately measured deployment condition:

```bash
mise run flower-capture-deployment -- \
  --isolation process \
  --build-ms "$FLOWER_PROCESS_BUILD_MS" \
  --startup-ms "$FLOWER_PROCESS_STARTUP_MS" \
  --readiness-ms "$FLOWER_PROCESS_READINESS_MS"
```

This writes `.data/flower/deployment-evidence.process.json`. When starting the control API for this condition, set `TDAW_FLOWER_ISOLATION_MODE=process`; the derived default evidence and transport-map filenames are then the process-specific files. If the running image IDs or their OCI labels do not match the resolved Compose service environment, capture fails instead of binding stale provenance.

Stop this condition with all three files so no external SuperExec is left running:

```bash
docker compose \
  -f deploy/flower/compose.yaml \
  -f deploy/flower/compose.auth.yaml \
  -f deploy/flower/compose.process.yaml \
  down
```

## Default subprocess operations

Stop the containers without deleting persistent identity state:

```bash
docker compose \
  -f deploy/flower/compose.yaml \
  -f deploy/flower/compose.auth.yaml \
  down
```

`docker compose down --volumes` deliberately destroys the SuperLink state and invalidates the materialized transport map. Do not create or destroy client containers per round or run.

## Official references

- [Flower secure aggregation example](https://flower.ai/docs/examples/flower-secure-aggregation.html)
- [Flower secure aggregation protocols](https://flower.ai/docs/framework/explanation-ref-secure-aggregation-protocols.html)
- [Flower 1.32.x PyTorch quickstart](https://flower.ai/docs/framework/tutorial-quickstart-pytorch.html)
- [Flower FAB format version](https://flower.ai/docs/hub/fab-format-version.html)
- [Flower Deployment Runtime](https://flower.ai/docs/framework/how-to-run-flower-with-deployment-engine.html)
- [Flower Docker Compose quickstart](https://flower.ai/docs/framework/docker/tutorial-quickstart-docker-compose.html)
- [Flower subprocess isolation](https://flower.ai/docs/framework/docker/run-as-subprocess.html)
- [Flower network communication and process isolation](https://flower.ai/docs/framework/ref-flower-network-communication.html)
- [Flower SuperNode authentication](https://flower.ai/docs/framework/how-to-authenticate-supernodes.html)
- [Flower TLS connections](https://flower.ai/docs/framework/how-to-enable-tls-connections.html)
- [Flower CLI JSON output](https://flower.ai/docs/framework/how-to-use-cli-json-output.html)
- [uv locking and syncing](https://docs.astral.sh/uv/concepts/projects/sync/)
- [uv CPU-only PyTorch configuration](https://docs.astral.sh/uv/guides/integration/pytorch/)
- [Docker Compose startup order](https://docs.docker.com/compose/how-tos/startup-order/)
- [Docker Compose merge override tags](https://docs.docker.com/reference/compose-file/merge/)
