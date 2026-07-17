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
- Flower's Strategy abstraction supports custom client sampling, instructions, update/metric aggregation, and evaluation.
- Use a fresh official PyTorch quickstart to confirm the exact current `ClientApp`/`ServerApp` API before implementing the adapter.
- Flower simulations use Ray. Linux/macOS are the preferred environments; on Windows, use WSL2 unless the current Flower/Ray docs clearly support the intended native setup. The recommended multi-container path uses Flower's Deployment Runtime, not the Ray simulation runtime.
- Run the deployment comparison as long-lived Docker Compose infrastructure: one SuperLink and one explicitly configured SuperNode per logical client. Pin Flower images to the same verified version as the Python dependency.
- Use `subprocess` isolation for the primary workshop profile: the SuperLink and every SuperNode auto-start a SuperExec in the same container environment. Keep a full `process` profile with one external server-side SuperExec and one external client-side SuperExec per SuperNode as an explicitly measured condition.
- Map server-observed `Message.metadata.src_node_id` through the run's deployment/partition mapping to a manifest-derived logical client ID. Reject unknown, duplicate, or remapped identities; do not trust client-reported IDs or Compose replica numbering. Reconfirm the exact metadata field against the pinned Flower API while implementing.
- Scope TDAW history by project `run_id` plus logical client ID. Record `flower_run_id` separately for orchestration reconciliation.
- Give PostgreSQL credentials only to the Rust control API. Give the local runner/ServerApp only its unique artifact path; training nodes get neither. The control API submits/cancels runs against the SuperLink and never receives the Docker Engine socket.
- Flower SecAgg+ uses a server workflow plus a client mod and reveals only the aggregate. It is a distinct experiment mode.

Official references:

- https://flower.ai/docs/framework/explanation-flower-strategy-abstraction.html
- https://flower.ai/docs/framework/main/en/how-to-use-strategies.html
- https://flower.ai/docs/framework/tutorial-quickstart-pytorch.html
- https://flower.ai/docs/framework/docker/tutorial-quickstart-docker-compose.html
- https://flower.ai/docs/framework/docker/run-as-subprocess.html
- https://flower.ai/docs/framework/docker/tutorial-deploy-on-multiple-machines.html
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
