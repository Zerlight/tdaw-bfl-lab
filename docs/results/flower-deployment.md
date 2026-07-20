# Authenticated Flower deployment acceptance

This record covers the authenticated, single-round Flower deployment checks completed on
2026-07-20. It separates infrastructure build/start/readiness measurements from experiment timing
and treats the default `subprocess` deployment and optional external `process` deployment as
distinct conditions.

All four accepted runs completed through the Rust control API against a long-lived federation. The
run artifact verifier accepted each resolved configuration, environment, event stream, summary,
partition manifest, and mode-specific private artifact. Flower run IDs are recorded as decimal
strings so values above JavaScript's safe-integer limit remain exact.

## Provenance and captured deployment policy

Both captures used Flower 1.32.1 on `linux/arm64` under OrbStack and bind the running image IDs to
OCI revision `ba301b469925b1192ea71a93c6dc08d4b179535d`. The captures record the global dirty label as
`true`; at capture time the only worktree modification was the unrelated generated file
`apps/web/next-env.d.ts`. No deployment credential, private key, HMAC secret, or absolute host
credential path is present in either sanitized evidence file.

| Profile | Services | Image build | Service startup | Readiness | Evidence SHA-256 |
|---|---:|---:|---:|---:|---|
| Default `subprocess` | 6 | 52,290 ms | 11,700 ms | 1,260 ms | `fa22158c2ebff604428fbab15361129388b0d68834756d97314f911be8ab358b` |
| External `process` | 12 | 26,980 ms | 18,350 ms | 1,280 ms | `65b5b8f32f039cbfbb850d27cbd9d41acada1bc46c5ffbe5ce8f5883aa9f4a48` |

Image build measures `docker compose build`, service startup measures the detached Compose start
through health completion, and readiness measures the authenticated topology/map/live-node join.
These intervals are deployment preparation and are excluded from experiment round timing. The
26,980 ms process-profile build was warm and incremental after the subprocess images had already
been built, so it is not a cold-build comparison.

The default profile contains one SuperLink and five persistent SuperNodes. Fleet traffic uses TLS,
and each SuperNode is authenticated by its provisioned public key. Its SuperExec remains colocated
and Flower-managed under `subprocess`, so there is no external AppIO link to secure. The topology
SHA-256 is `71808482c43357038556506468fbb4a520e2fbe9eeb48094ec49df492a04c53c`, the transport-map
SHA-256 is `8d0df37a4f59898db465a4de07661c7deab2d5ebf24f83cffafea6d24af80576`, and the resolved policy
SHA-256 is `d00e07cefbbf144b3d58c41c7f2db45d09e00ec9eb0d9590c0154d8945e9b6e6`.

The process profile contains one SuperLink, five persistent SuperNodes, one external server-side
SuperExec, and five external client-side SuperExecs. It preserves fleet TLS and SuperNode public-key
authentication, and additionally protects every external AppIO link with TLS and a unique HMAC
secret. Its topology SHA-256 is
`b6d3d75bf6a90b9adb32c49ae48005a22e6f5846383d58cc30b6aa36232d6187`, the transport-map SHA-256
is `c6166cf0fda7cdbfcd6f9b71d4198cc480efbe97589d510da0c0f16b7d68e14e`, and the resolved policy
SHA-256 is `1410dc3b9eb46eb087653a1c7895a509a91730e984d0fadc47909fee9702cbf0`.

Neither profile configured explicit CPU or memory limits. Every service therefore records a null
limit with policy `unbounded_host_default`; these measurements are not resource-normalized.

### Running image identities

| Profile | Role | Image reference | Full image ID |
|---|---|---|---|
| Both | SuperLink | `tdaw/flower-superlink:1.32.1` | `sha256:43649fa8baf452606f29121caab610a99996db20e47a77287ce8da67c03b9b23` |
| `subprocess` | SuperNode, five services | `tdaw/flower-supernode:1.32.1` | `sha256:01e344f2e5b59a1c83f5ef6cff3ea24e638549c2fcff0215421ee7bfe26c13cf` |
| `process` | SuperNode, five services | `tdaw/flower-supernode:1.32.1` | `sha256:401d8c2358adff5c6df56aa64d9832a04407e32fea5fd6a3d9f4bd96dfc1e3ef` |
| `process` | ServerApp SuperExec | `tdaw/flower-superexec-server:1.32.1` | `sha256:6e179f2f5ab1ccb9a4ddf0983bf80c45f35007052c8d92e3877f369444353ca2` |
| `process` | ClientApp SuperExec, five services | `tdaw/flower-superexec-client:1.32.1` | `sha256:18b3b3e999ba0ec7aac4f3d6ace2e4448966e1159e5f5a24a989b637bb31ce55` |

## Default subprocess acceptance runs

The same authenticated five-node subprocess federation completed three control-API submissions.
Each used one training round and the same five-client MNIST smoke workload where applicable.

| Mode | Project run UUID | Flower run ID | Accuracy | Loss | Run duration | Round wall |
|---|---|---|---:|---:|---:|---:|
| Visible TDAW, full | `c7990a54-70e0-4065-8dda-e7e6357a3bd2` | `4979473552586399342` | 0.197 | 2.2451473236083985 | 12,492.77572700521 ms | 12,421.631061006337 ms |
| Visible FedAvg | `ddaa9781-bfd4-4cb4-98f7-ad3a7d6f2c2e` | `18360237930172770763` | 0.094 | 2.3281834564208985 | 9,323.37446504971 ms | 9,256.409958994482 ms |
| Aggregate-only SecAgg+ FedAvg | `5fe1fecc-ac2d-4d8b-bed0-57f740aef36f` | `4311070257219237463` | 0.094 | 2.328183006286621 | 39,427.049748948775 ms | 39,363.75937599223 ms |

The visible TDAW run used Rust aggregation and accepted all five updates. The active configured
attacker received normalized weight `0.055219076423425315`, compared with
`0.23619523089414368` for each honest client. Aggregation wall time was
`4.9219930078834295 ms`, of which the bridge call occupied `4.761991964187473 ms`; summed model
training was `1538.1351709947921 ms`, server validation was `143.0072120274417 ms`, and test
evaluation was `115.86577200796455 ms`. This is an acceptance observation, not evidence for the
multi-round temporal research claim.

### Paired visible/SecAgg+ observation

The visible FedAvg and SecAgg+ runs used the matched workload, partition, and attacker assignment.
The private SecAgg+ attacker-assignment artifact passed local verification but is not API-visible,
and no private attacker ID is reproduced here. SecAgg+ exposed only the aggregate and therefore
emitted no per-client decisions, fingerprints, detector metrics, or TDAW weights.

For visible FedAvg, Flower-through-aggregation time was `9112.940093968064 ms`, aggregation wall
time was `1.0665430454537272 ms`, summed model training was `1011.8683130131103 ms`, and test
evaluation was `118.66795498644933 ms`. SecAgg+ protocol time was
`39285.73074698215 ms`, split into setup `12072.574245976284 ms`, share keys
`9051.93502700422 ms`, collect masked vectors `9104.829940013587 ms`, and unmask
`9056.323700991925 ms`; test evaluation was `72.70479801809415 ms`.

On this single round, the SecAgg+ round wall was `4.2526×` the visible FedAvg round wall, and its
protocol time was `4.3110×` the visible Flower-through-aggregation interval. These ratios are an
operational observation for this local deployment, not a general latency claim.

The plain-model estimate was `4,071,200` bytes. SecAgg+ recorded `2,055,019` bytes sent and
`2,046,565` bytes received, or `4,101,584` bytes total: `30,384` bytes (`0.7463155826292003%`)
above the paired estimate. These are serialized Flower record-payload counts only;
`transport_framing_included = false`. They are not wire-byte or network-traffic measurements.

## External process-profile acceptance run

The 12-service process profile completed a visible FedAvg run through the same control API:

- project run UUID: `15c9e176-0864-4000-aa86-b5bd43544817`;
- Flower run ID: `3009004492401615207`;
- status: `completed`;
- final accuracy: `0.094`;
- final loss: `2.3281834564208985`;
- run duration: `12403.27273402363 ms`;
- round wall: `12313.362214015797 ms`;
- Flower-through-aggregation: `12153.704195981845 ms`;
- summed model training: `1634.7005059942603 ms`;
- aggregation wall: `9.33221896411851 ms`;
- test evaluation: `131.07194303302094 ms`.

The artifact verifier passed. The API returned five client decisions, each accepted with a defined
FedAvg weight of `0.2`, trust `1.0`, anomaly score and innovation `0.0`, and all five required
component scores set to the neutral value `0.0`. This proves the external ServerApp/ClientApp
SuperExec topology and its artifact/API projection worked for the smoke workload. It does not show
a statistically meaningful performance difference from subprocess isolation: both observations
are one-round local runs, the process build was warm, and neither profile had fixed resource limits.

## Interpretation boundary

These checks establish authenticated control-plane submission, manifest-backed client identity,
artifact completeness, aggregate-only SecAgg+ behavior, and operability of both Flower isolation
profiles. They do not establish production security, network-scale performance, temporal robustness,
or privacy for visible-update TDAW. TLS protects transport, but the visible modes intentionally let
server application code inspect individual model updates. SecAgg+ changes that observability boundary
and therefore cannot execute the present per-client TDAW rule.
