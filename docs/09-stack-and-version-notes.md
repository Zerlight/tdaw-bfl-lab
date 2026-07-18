# Stack and version notes

The versions in `mise.toml` and package manifests are a reproducible starting point generated in July 2026. Lockfiles should be generated on the target machine and committed.

## Toolchain

- Rust 1.97.1, edition 2024.
- Python 3.13.14.
- Node.js 24 LTS.
- uv for Python environments and locking.
- pnpm for the web workspace.
- mise for tool installation and task entry points.

## Flower

- The initial manifest targets Flower 1.32.1 and Python 3.13.
- The application uses FAB format 1, declares the repository's MIT License through `apps/federation/LICENSE`, and sets an inclusive Flower 1.32.1 dependency lower bound so `flwr build` can validate the bundle.
- Flower's Strategy abstraction supports custom client sampling, instructions, update/metric aggregation, and evaluation.
- The Phase 4 adapter follows the current Flower 1.32.x PyTorch quickstart and Deployment Runtime APIs; its focused equivalence test must pass before Compose is used as an experiment condition.
- Flower's optional simulation engine uses Ray. This repository's equivalence harness does not require that extra, so Ray is absent from the locked runtime. If a later Ray-backed simulation is added, prefer Linux/macOS and use WSL2 on Windows unless the then-current Flower/Ray docs support the intended native setup. The recommended multi-container path uses Flower's Deployment Runtime.
- Run the deployment comparison as long-lived Docker Compose infrastructure: one SuperLink and one explicitly configured SuperNode per logical client. The Phase 4 images use Flower 1.32.1/Python 3.13/Ubuntu 24.04 tags pinned to their multi-architecture manifest digests; see `deploy/flower/`.
- Use explicit `subprocess` isolation for the workshop profile: the SuperLink and every SuperNode auto-start the app process in the same container environment. Phase 4 deliberately does not ship a full external `process` profile; if added later, measure it as a separate condition.
- Flower's server-side node listing does not expose SuperNode `node-config`. Bind server-observed `Message.metadata.src_node_id` to a manifest partition out of band using TLS, one CLI-registered P-384 key per explicit SuperNode, and persistent SuperLink state. Store IDs as decimal strings in JSON, validate and convert once at the Python boundary, and reject unknown, duplicate, or remapped identities. Do not trust client-reported IDs, metrics, container names, or Compose ordinals.
- Scope TDAW history by project `run_id` plus logical client ID. Record `flower_run_id` separately for orchestration reconciliation.
- Give PostgreSQL credentials only to the Rust control API. It writes a server-only run-registry entry containing the ServerApp's explicit absolute artifact path; the SuperLink mounts the registry read-only and artifact root read-write, while training nodes mount neither. The control API submits/cancels runs against the existing SuperLink and never receives the Docker Engine socket.
- Flower SecAgg+ uses a server workflow plus a client mod and reveals only the aggregate. It is a distinct experiment mode.

Official references:

- https://flower.ai/docs/framework/explanation-flower-strategy-abstraction.html
- https://flower.ai/docs/framework/main/en/how-to-use-strategies.html
- https://flower.ai/docs/framework/tutorial-quickstart-pytorch.html
- https://flower.ai/docs/framework/docker/tutorial-quickstart-docker-compose.html
- https://flower.ai/docs/framework/docker/run-as-subprocess.html
- https://flower.ai/docs/framework/how-to-run-flower-with-deployment-engine.html
- https://flower.ai/docs/framework/how-to-authenticate-supernodes.html
- https://flower.ai/docs/framework/how-to-enable-tls-connections.html
- https://flower.ai/docs/framework/how-to-use-cli-json-output.html
- https://flower.ai/docs/framework/explanation-ref-secure-aggregation-protocols.html
- https://flower.ai/docs/examples/flower-secure-aggregation.html

## Rust/Python bridge

- PyO3 0.29.
- rust-numpy 0.29.
- maturin 1.14.

The bridge accepts a contiguous `float64` NumPy matrix and copies each row into core Rust vectors in the initial implementation. Record conversion time separately. After correctness is established, optimize unnecessary allocations without changing the core API semantics.

## Frontend

- Next.js 16 and React 19.
- SWR 2.
- TanStack Table 8 only.
- Apache ECharts 6 with `echarts-for-react`.
- Tailwind CSS 4 and coss UI.
- ESLint flat config. Next.js 16 removed `next lint`, so scripts invoke `eslint` directly.
- ESLint 9.39.5 and TypeScript 6.0.3 are compatibility pins: the installed Next.js lint plugins reject ESLint 10, and `@typescript-eslint` rejects TypeScript 7. `@types/node` stays on major 24 to match the pinned runtime.

coss UI setup:

```bash
mise run coss-init
# equivalent inside apps/web:
pnpm dlx shadcn@latest init @coss/style
```

coss UI is distributed as source components through a shadcn-compatible registry. Review generated source and licenses before committing.

## Dependency update policy

Do not mass-upgrade during experiment execution. Updates are allowed before the experiment freeze when they:

- fix a build/security issue;
- are required by the current official Flower template;
- maintain Python 3.13 and Node 24 compatibility;
- pass the full check suite;
- are recorded in the decision log.

After freezing final configs, only critical fixes should change dependencies.
