# TDAW experiment dashboard

A Next.js dashboard scaffold for configuring and observing workshop experiments.

## Current behavior

- Uses SWR to poll the Rust control API's experiment list.
- Creates and queues experiment records through the scaffold API.
- Shows a complete demo run for metrics, client decisions, timing, and digit/data inspection while the priority P1 metrics endpoints are not implemented.
- Uses TanStack Table only for tabular state and Apache ECharts for plots.

## coss UI

The coss registry is initialized and its generated source components are committed under `components/ui`. Run `mise run coss-init` only when intentionally regenerating them, then review the source and license diff before committing. Do not mix multiple component systems.

## Commands

```bash
mise run bootstrap
mise run web
mise run web-lint
mise run web-typecheck
mise run web-build
```
