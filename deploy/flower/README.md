# Flower visible-update deployment

This directory defines the five-client workshop federation. It is long-lived infrastructure: one SuperLink and five explicit SuperNodes stay up across rounds and runs, while Flower starts each run's `ServerApp` and `ClientApp` processes inside those containers with explicit `subprocess` isolation.

The deployment is intentionally limited to `flower-visible`. It does not provide SecAgg+ or a `process`-isolation profile.

## Gate: prove simulation equivalence first

Do not use the Compose path as an experiment condition until the deterministic synthetic-round equivalence test passes:

```bash
mise run bridge-build
uv run --project apps/federation --locked pytest \
  -c apps/federation/pyproject.toml \
  apps/federation/tests/test_flower_strategy.py::test_real_messages_match_shared_visible_aggregation
```

That test exercises real Flower messages and the same shared visible-update/Rust aggregation path used by `local-research`. Container startup is not evidence of scientific equivalence.

## Topology and trust boundary

`topology.json` is the checked-in logical topology: partitions `0..4` map to `client-00..client-04` and the five named Compose services. The matching `--node-config` values are explicit in `compose.yaml`; anonymous Compose scaling is not used.

Flower 1.32.1 does not expose a SuperNode's `node-config` through the server-side node listing. Therefore, a server cannot securely infer that an observed Flower node ID owns a partition. The accepted mapping is provisioned out of band:

1. give each manifest entry a unique P-384 key pair;
2. register that public key with the TLS-enabled, persistent SuperLink;
3. record the returned Flower node ID against the same manifest entry;
4. start only the named SuperNode with the matching private key and `partition-id`;
5. resolve server-observed `Message.metadata.src_node_id` through that materialized map.

Never derive identity from a metric returned by a client, a container name, a Compose ordinal, or a client-reported partition. Reject unknown, duplicate, or remapped node IDs. Store Flower node IDs as decimal strings in JSON because they are unsigned 64-bit values and can exceed JavaScript's exact integer range; convert them to Python integers once at the validated ServerApp boundary.

The default `compose.yaml` uses Flower's insecure transport and is only a local plumbing smoke profile. It cannot prove the identity binding above. `compose.auth.yaml` adds TLS and CLI-managed per-node authentication and is the profile for recorded `flower-visible` runs.

## Filesystem and credential boundaries

The resolved Compose deployment has no PostgreSQL credentials and no Docker Engine socket.

- SuperLink mounts `.data/runs` read-write at `/app/artifacts` and `.data/flower/run-registry` read-only at `/app/run-registry`.
- SuperLink receives only `TDAW_FLOWER_RUN_REGISTRY=/app/run-registry` for server-side lookup. Each validated `<project-run-uuid>.json` registry entry contains the one absolute `artifact_path` `/app/artifacts/<project-run-uuid>` assigned to that ServerApp; an artifact path is never accepted from shared Flower run config.
- SuperLink and SuperNodes mount the pre-fetched MNIST cache read-only at `/app/.data/mnist`, matching the committed run configuration relative to the image's `/app` working directory.
- SuperNodes receive neither the registry nor artifact mount, no server-only path environment value, and no database credentials.
- Only the Rust control API may write run-registry entries and receive PostgreSQL credentials. It submits against the existing federation; it does not create containers.

The named `superlink-state` volume persists Flower's own state database, including authenticated node registrations. It is not the control-plane PostgreSQL database.

`subprocess` is a trusted-application boundary, not per-run filesystem isolation. The ServerApp shares the SuperLink container and UID, so trusted app code can technically read the other SuperLink mounts and TLS secret even though the control plane hands it only one registered `artifact_path`. True per-run mount isolation would require the deliberately deferred `process` profile and must be measured as a separate deployment condition.

## Images

Both Flower base images are pinned to the 1.32.1 Python 3.13/Ubuntu 24.04 multi-architecture manifest digest. The image builds install the application dependencies before startup, and SuperLink runtime dependency installation is disabled.

The workshop containers are CPU-only. They install the pinned PyTorch and torchvision CPU wheels from PyTorch's official CPU index before installing the application, avoiding the CUDA runtime packages selected by the default Linux PyPI wheels.

The SuperLink image also builds and installs `tdaw_py` with Rust 1.97.1 and maturin 1.14.1. The SuperNode image does not contain the Rust aggregation extension because client training does not own aggregation policy.

Dockerfile-specific ignore files limit each build context to the application source and, for SuperLink, the Rust workspace. Git metadata, `.data`, run artifacts, and `deploy/flower/secrets` are never sent to the image build.

The image build follows Flower's documented subprocess pattern by installing from a copy of `pyproject.toml` with the simulation/Ray dependency removed. This does not consume `uv.lock`; rebuilds must therefore record the final image digest and the resolved package versions emitted by the ServerApp environment snapshot. Moving deployment installs to a frozen, non-simulation lock export remains follow-up work.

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

## Local insecure smoke profile

Flower FAB format 1 also requires `[project].license` to reference `LICENSE` or `LICENSE.md` in the Flower app root (`apps/federation`). This repository has not yet selected its publication license, so infrastructure health can be verified now but `flwr run` remains intentionally blocked until that explicit project decision is completed. Do not downgrade the FAB format or add placeholder license text as a workaround.

Prerequisites are Docker Engine or OrbStack, Docker Compose v2, and the pinned local Python environment. Pre-fetch MNIST before starting the read-only mounts:

```bash
mkdir -p .data/runs .data/flower/run-registry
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

Each response contains `{"success":true,"node-id":...}`. Copy `transport-node-map.example.json` to the ignored `.data/flower/transport-node-map.json`, then fill each `observed_node_id` from the corresponding response as a quoted decimal string. Record the SHA-256 digest of the exact registered `.pub` file in `auth_public_key_sha256`. Validate that node IDs, partitions, logical IDs, service names, and public-key digests are all unique. When the control API writes a run-registry entry, it projects each node to exactly `observed_node_id`, `partition_id`, and `client_id`; provisioning-only fields do not enter the ServerApp identity schema.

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

uv run --project apps/federation --locked python - <<'PY'
import json
import re
from pathlib import Path

topology = json.loads(Path('deploy/flower/topology.json').read_text())
mapping = json.loads(Path('.data/flower/transport-node-map.json').read_text())
listing = json.loads(Path('.data/flower/online-nodes.json').read_text())

if topology.get('schema_version') != '1.0.0' or topology.get('flower_version') != '1.32.1':
    raise SystemExit('unsupported topology schema or Flower version')
if topology.get('isolation') != 'subprocess' or topology.get('num_partitions') != 5:
    raise SystemExit('topology must declare five subprocess partitions')
topology_nodes = {
    (entry['logical_client_id'], entry['partition_id'], entry['compose_service'])
    for entry in topology['nodes']
}
canonical_nodes = {
    (f'client-{index:02d}', index, f'supernode-{index:02d}') for index in range(5)
}
if topology_nodes != canonical_nodes or len(topology['nodes']) != 5:
    raise SystemExit('checked-in topology is not the canonical five-node manifest')

mapped_nodes = {
    (entry['client_id'], entry['partition_id'], entry['compose_service'])
    for entry in mapping['nodes']
}
if mapping.get('schema_version') != '1.0.0' or mapping.get('flower_version') != '1.32.1':
    raise SystemExit('unsupported transport-map schema or Flower version')
if mapped_nodes != topology_nodes or len(mapping['nodes']) != 5:
    raise SystemExit('transport map does not exactly join the checked-in topology')
expected = {entry['observed_node_id'] for entry in mapping['nodes']}
if len(expected) != 5 or any(not value.isdecimal() for value in expected):
    raise SystemExit('transport node IDs must be five unique decimal strings')
key_hashes = {entry['auth_public_key_sha256'] for entry in mapping['nodes']}
if len(key_hashes) != 5 or any(re.fullmatch(r'[0-9a-f]{64}', value) is None for value in key_hashes):
    raise SystemExit('public-key hashes must be five unique lowercase SHA-256 values')
if listing.get('success') is not True:
    raise SystemExit('Flower node listing did not report success')
reported = {entry['node-id'] for entry in listing['nodes']}
online = {entry['node-id'] for entry in listing['nodes'] if entry['status'] == 'online'}
if reported != expected:
    raise SystemExit(f'node set mismatch: expected={sorted(expected)}, reported={sorted(reported)}')
if online != expected:
    raise SystemExit(f'not all expected nodes are online: online={sorted(online)}')
print('five authenticated manifest nodes are online')
PY
```

Run submission may begin only after this check succeeds. Persist the resolved topology, transport-node map hash, Flower run ID, project run ID, and dependency versions with every experiment.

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

- [Flower 1.32.x PyTorch quickstart](https://flower.ai/docs/framework/tutorial-quickstart-pytorch.html)
- [Flower Deployment Runtime](https://flower.ai/docs/framework/how-to-run-flower-with-deployment-engine.html)
- [Flower Docker Compose quickstart](https://flower.ai/docs/framework/docker/tutorial-quickstart-docker-compose.html)
- [Flower subprocess isolation](https://flower.ai/docs/framework/docker/run-as-subprocess.html)
- [Flower SuperNode authentication](https://flower.ai/docs/framework/how-to-authenticate-supernodes.html)
- [Flower TLS for Docker](https://flower.ai/docs/framework/docker/enable-tls.html)
- [Flower CLI JSON output](https://flower.ai/docs/framework/how-to-use-cli-json-output.html)
- [Docker Compose startup order](https://docs.docker.com/compose/how-tos/startup-order/)
