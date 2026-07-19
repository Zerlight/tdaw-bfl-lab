# Flower deployment

This directory defines the five-client workshop federation. It is long-lived infrastructure: one SuperLink and five explicit SuperNodes stay up across rounds and runs, while Flower starts each run's `ServerApp` and `ClientApp` processes inside those containers with explicit `subprocess` isolation.

The same long-lived federation runs either `flower-visible` or the separate aggregate-only `flower-secaggplus` mode selected by each registered experiment. It does not provide a `process`-isolation profile.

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

`topology.json` is the checked-in logical topology: partitions `0..4` map to `client-00..client-04` and the five named Compose services. The matching `--node-config` values are explicit in `compose.yaml`; anonymous Compose scaling is not used.

Flower 1.32.1 does not expose a SuperNode's `node-config` through the server-side node listing. Therefore, a server cannot securely infer that an observed Flower node ID owns a partition. The accepted mapping is provisioned out of band:

1. give each manifest entry a unique P-384 key pair;
2. register that public key with the TLS-enabled, persistent SuperLink;
3. record the returned Flower node ID against the same manifest entry;
4. start only the named SuperNode with the matching private key and `partition-id`;
5. resolve server-observed `Message.metadata.src_node_id` through that materialized map.

Never derive identity from a metric returned by a client, a container name, a Compose ordinal, or a client-reported partition. Reject unknown, duplicate, or remapped node IDs. Store Flower node IDs as decimal strings in JSON because they are unsigned 64-bit values and can exceed JavaScript's exact integer range; convert them to Python integers once at the validated ServerApp boundary.

The default `compose.yaml` uses Flower's insecure transport and is only a local plumbing smoke profile. It cannot prove the identity binding above. `compose.auth.yaml` adds TLS and CLI-managed per-node authentication and is the profile for recorded `flower-visible` and `flower-secaggplus` runs.

## Filesystem and credential boundaries

The resolved Compose deployment has no PostgreSQL credentials and no Docker Engine socket.

- SuperLink mounts `$TDAW_DATA_DIR/runs` read-write at `/app/artifacts` and `$TDAW_DATA_DIR/flower/run-registry` read-only at `/app/run-registry`; the host root defaults to `.data`.
- SuperLink receives only `TDAW_FLOWER_RUN_REGISTRY=/app/run-registry` for server-side lookup. Each validated `<project-run-uuid>.json` registry entry contains the one absolute `artifact_path` `/app/artifacts/<project-run-uuid>` assigned to that ServerApp; an artifact path is never accepted from shared Flower run config.
- SuperLink and SuperNodes mount the pre-fetched MNIST cache read-only at `/app/.data/mnist`, matching the committed run configuration relative to the image's `/app` working directory.
- SuperNodes receive neither the registry nor artifact mount, no server-only path environment value, and no database credentials.
- Only the Rust control API may write run-registry entries and receive PostgreSQL credentials. It submits against the existing federation; it does not create containers.

Start the API and Flower Compose with the same `TDAW_DATA_DIR`. The registry
mount targets `/app/run-registry` and `/app/artifacts` are fixed trust-boundary
paths and are not independently configurable.

The named `superlink-state` volume persists Flower's own state database, including authenticated node registrations. It is not the control-plane PostgreSQL database.

`subprocess` is a trusted-application boundary, not per-run filesystem isolation. The ServerApp shares the SuperLink container and UID, so trusted app code can technically read the other SuperLink mounts and TLS secret even though the control plane hands it only one registered `artifact_path`. True per-run mount isolation would require the deliberately deferred `process` profile and must be measured as a separate deployment condition.

## Images

Both Flower base images are pinned to the 1.32.1 Python 3.13/Ubuntu 24.04 multi-architecture manifest digest, and the SuperLink's Rust 1.97.1 builder image is pinned the same way. The image builds install the application dependencies before startup, and SuperLink runtime dependency installation is disabled.

The workshop containers are CPU-only. `apps/federation/uv.lock` resolves PyTorch and torchvision from PyTorch's explicit CPU index on every supported platform, and both images install the non-development project from that lock with `uv sync --locked`. The application declares the FAB-compatible Flower range `>=1.32.1,<1.33`, while the lock resolves exactly 1.32.1. Ray is not installed because this deployment and its equivalence harness do not use Flower's Ray simulation engine.

The SuperLink image also builds and installs `tdaw_py` with Rust 1.97.1 and maturin 1.14.1. The SuperNode image does not contain the Rust aggregation extension because client training does not own aggregation policy.

Dockerfile-specific ignore files limit each build context to the application source, lockfile, and, for SuperLink, the Rust workspace. Git metadata, `.data`, run artifacts, and `deploy/flower/secrets` are never sent to the image build. Record the final image digest and the resolved package versions emitted by the ServerApp environment snapshot with every run even though dependency selection is locked.

Before validating Compose or building images, export the source provenance embedded in both images and passed to their app subprocesses:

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

Create TLS material according to Flower's TLS guide or your organization's CA policy. Place these untracked files under `deploy/flower/secrets/`:

- `ca.crt`;
- `server.pem` and `server.key` for the SuperLink;
- `supernode-00` through `supernode-04`, each with a matching `.pub` file.

The server certificate must cover the `superlink` Compose DNS name and the `127.0.0.1` IP address used by the documented host CLI connection. Flower containers run as UID `49999`, so mounted files must be readable by that user. For a local prototype, an OpenSSH P-384 key pair compatible with Flower 1.32.1 can be generated with:

```bash
ssh-keygen -t ecdsa -b 384 -N '' -f deploy/flower/secrets/supernode-00
```

Repeat for `01` through `04`; never reuse a private key. The secrets directory is ignored by Git.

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

Configure the host CLI with an absolute CA path:

```toml
[superlink.tdaw-local]
address = "127.0.0.1:9093"
root-certificates = "/absolute/path/to/tdaw-bfl-lab/deploy/flower/secrets/ca.crt"
```

### 3. Register keys before starting SuperNodes

Register in topology order and preserve each machine-readable response separately:

```bash
mkdir -p .data/flower/registrations
flwr supernode register deploy/flower/secrets/supernode-00.pub tdaw-local --format json > .data/flower/registrations/client-00.json
flwr supernode register deploy/flower/secrets/supernode-01.pub tdaw-local --format json > .data/flower/registrations/client-01.json
flwr supernode register deploy/flower/secrets/supernode-02.pub tdaw-local --format json > .data/flower/registrations/client-02.json
flwr supernode register deploy/flower/secrets/supernode-03.pub tdaw-local --format json > .data/flower/registrations/client-03.json
flwr supernode register deploy/flower/secrets/supernode-04.pub tdaw-local --format json > .data/flower/registrations/client-04.json
```

Each response contains `{"success":true,"node-id":...}`. Copy `transport-node-map.example.json` to the ignored `.data/flower/transport-node-map.json`, then fill each `observed_node_id` from the corresponding response as a quoted decimal string. Record the SHA-256 digest of the exact registered `.pub` file in `auth_public_key_sha256`. The committed readiness validator below recomputes those hashes and joins the registration responses, topology, map, resolved Compose services, and live node set. When the control API writes a run-registry entry, it projects each node to exactly `observed_node_id`, `partition_id`, and `client_id`; provisioning-only fields do not enter the ServerApp identity schema.

Do not delete the `superlink-state` volume after registration. Re-registering keys against a fresh state database produces a different deployment identity map and requires a new materialized map.

### 4. Start the five authenticated SuperNodes

```bash
docker compose \
  -f deploy/flower/compose.yaml \
  -f deploy/flower/compose.auth.yaml \
  up --build --detach --wait --wait-timeout 300
```

Compose health checks call Flower's gRPC health service. They prove process liveness only. Federation readiness additionally requires the exact registered node set to be online:

```bash
flwr supernode list tdaw-local --format json > .data/flower/online-nodes.json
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

Run submission may begin only after this check succeeds. The validator also rejects PostgreSQL credentials, Docker Engine access, server-only mounts on SuperNodes, non-`subprocess` commands, or mismatched private-key bindings. Persist the resolved topology, transport-node map hash, Flower run ID, project run ID, and dependency versions with every experiment.

## Operations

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
- [Flower SuperNode authentication](https://flower.ai/docs/framework/how-to-authenticate-supernodes.html)
- [Flower TLS connections](https://flower.ai/docs/framework/how-to-enable-tls-connections.html)
- [Flower CLI JSON output](https://flower.ai/docs/framework/how-to-use-cli-json-output.html)
- [uv locking and syncing](https://docs.astral.sh/uv/concepts/projects/sync/)
- [uv CPU-only PyTorch configuration](https://docs.astral.sh/uv/guides/integration/pytorch/)
- [Docker Compose startup order](https://docs.docker.com/compose/how-tos/startup-order/)
