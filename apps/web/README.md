# TDAW experiment dashboard

A Next.js experiment cockpit for configuring, running, inspecting, and
comparing workshop experiments through the Rust control API.

## Current behavior

- Uses SWR for experiment lifecycle, live round snapshots, metrics, client
  decisions, curated samples, artifacts, health, and comparison data. One
  deduplicated SSE subscription invalidates the relevant SWR resources on the
  experiment detail page; polling remains the reconnect and safety fallback.
- Zod-validates every API payload before rendering it.
- Creates contract-valid draft experiments, starts/stops eligible runs, and
  revalidates lifecycle state after successful or failed mutations.
- Uses the deployment-readiness contract to cap Flower experiments at ten
  logical clients and disables start actions when the selected client count is
  not runnable. Draft creation remains available while infrastructure is down.
- Shows persisted failure codes/messages and bounded backend diagnostics for
  failed runs. Lifecycle errors render a sanitized backend log excerpt when the
  error envelope provides one.
- Starts Flower SecAgg+ runs with the official-example-aligned protocol profile,
  fixes that mode to FedAvg without server validation, and never requests or
  renders per-client evidence for aggregate-only runs.
- Keeps run history primary, reveals experiment setup on demand, and organizes
  each run into overview, client-evidence, and system panels. A round trace
  moves directly from progress to the selected client evidence.
- Summarizes the current round in a responsive logical-client grid. Visible
  Flower cards show only honest server-observed milestones until a reply makes
  client-reported timing available. SecAgg+ shows only aggregate status and
  participant count, without client identities or per-client timing.
- Shows live detail charts, round-scoped client evidence, optional curated MNIST
  samples, safe artifact metadata, and an aligned two-run comparison. Sparse
  chart series retain visible markers and all ECharts colors resolve to concrete
  canvas-safe values. SecAgg+ views expose only model utility, aggregate counts,
  protocol timings, and measured Flower record-byte overhead; older records
  never receive inferred protocol values.
- Uses TanStack Table only for the per-client evidence table and Apache ECharts
  for plots.
- Keeps wide evidence tables locally scrollable so list, detail, and comparison
  pages remain viewport-bound on narrow screens.

Browser requests use a same-origin Next.js rewrite because the local control API
does not expose cross-origin browser access. Set the server-only
`TDAW_API_BASE` environment variable to override the default
`http://127.0.0.1:8787` target. A missing curated `samples.json` is expected and
renders as an unavailable state; the API exposes artifact metadata, not file
downloads.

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
