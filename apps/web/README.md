# TDAW experiment dashboard

A Next.js dashboard scaffold for configuring and observing workshop experiments.

## Current behavior

- Uses SWR to poll the Rust control API's experiment list.
- Creates and queues experiment records through the scaffold API.
- Shows a complete demo run for metrics, client decisions, timing, and digit/data inspection while the P1 metrics endpoints are not implemented.
- Uses TanStack Table only for tabular state and Apache ECharts for plots.

## coss UI

Run `mise run coss-init` after installing dependencies. The repository intentionally starts with very small temporary UI primitives so the coss registry generator can be run in the actual development environment and its generated diff can be reviewed rather than guessed. Replace primitives incrementally; do not mix multiple component systems.

## Commands

```bash
pnpm --dir apps/web install
pnpm --dir apps/web dev
pnpm --dir apps/web lint
pnpm --dir apps/web typecheck
```
