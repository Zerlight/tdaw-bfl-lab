# Dashboard specification

## Product goal

Provide a compact experiment cockpit for a workshop team. The UI should make it easy to launch a committed configuration, understand run progress, inspect client weights/fingerprints, view representative MNIST data, and compare results. It is not an infrastructure administration console.

## Technology constraints

- Next.js App Router and React.
- SWR for API fetching, polling, revalidation, and mutation.
- coss UI components initialized through its shadcn-compatible preset.
- TanStack Table is permitted; no TanStack Query, Router, Form, Virtual, or other TanStack package.
- Apache ECharts for plots.
- ESLint flat configuration; use the `eslint` CLI rather than the removed `next lint` command.
- Keep state local unless it is server state fetched through SWR.

## Pages

### `/`

Experiment list and quick-create form:

- name/config preset;
- mode;
- seed;
- client/round/training parameters;
- partition and Dirichlet alpha;
- attack and malicious fraction;
- aggregator and TDAW parameters;
- create/start/stop actions;
- status, latest accuracy, duration, and link to detail.

Mode selects the experiment runtime; it is not a container-count control. The dashboard must not expose SuperNode, SuperExec, Compose, or Docker lifecycle controls. Any future `flower_run_id` display is read-only diagnostic metadata and remains hidden until the public API contract explicitly adds it.

### `/experiments/[id]`

- lifecycle/status header;
- configuration summary;
- accuracy and loss chart;
- malicious weight mass and accepted-client chart;
- timing breakdown;
- current-round logical-client or aggregate-only activity overview;
- round selector;
- client decision table;
- selected-round Flower node phase comparison;
- selected-client detail/fingerprint panel;
- sample digit grid and label distribution;
- artifact links.

For `flower-secaggplus`, replace all client/detector/robustness panels with an aggregate-only explanation and protocol-cost views. Do not request or render client decisions, fingerprints, anomaly/trust/weight data, malicious weight mass, detector rates, or honest-oracle distance even if stale historical data contains those fields. Show global accuracy/loss, protocol participant/dropout counts, four SecAgg+ stage walls, total protocol wall, and the explicitly non-wire Flower record payload estimate.

For `flower-visible`, compare the fixed client-reported startup/setup, training, attack-injection, and application-serialization phases for the selected round, with total wall shown separately from its contained phases. Mark these values as untrusted operational telemetry that never feeds the detector. The Flower transport-and-scheduling residual may be shown across rounds only as a server-derived estimate that partly depends on the maximum untrusted client-reported total. Its label and help text must state that trust boundary and explain that it combines dispatch, queueing, SuperExec scheduling, transport, reply collection, and decoding rather than measuring pure network latency. Historical records with no node timings show an unavailable state; the UI never substitutes zeroes. SecAgg+ labels its aggregate masked-vector collection stage as containing training, masking, transfer, and waits rather than presenting fabricated per-client encryption timings.

The current-round activity overview sits after the federation trace and before
the detail tabs. It shows all configured logical clients up to the deployment
limit, de-emphasizes clients not selected in the current round, and uses text
plus a segmented milestone rail. Flower-visible cards expose only selection,
awaiting-reply, reported, and round-complete milestones. The server cannot see a
client's active startup, training, attack, serialization, or pure transfer phase,
so the dashboard never guesses one; detailed client-reported phases appear only
after the reply. Local-research cards describe logical clients rather than
containers. Aggregate-only SecAgg+ replaces the grid with selected-participant
count, overall round state, and a privacy explanation, with no identities or
per-client timings.

### `/compare?ids=a,b`

- aligned accuracy/loss curves;
- final metric cards;
- cost table;
- configuration diff;
- detector metric comparison.

When either comparison run is aggregate-only, frame the result as utility plus privacy/observability and systems-cost trade-offs. Do not place an unavailable SecAgg+ detector value beside a visible-update detector value as though they were comparable zeroes.

## Client table columns

Use TanStack Table only for this data grid:

- manifest-derived logical client ID (for example, `client-00`), never a Flower node/container identity;
- sample count;
- selected round;
- ground-truth attack label in simulator runs;
- accepted/rejected;
- anomaly score;
- innovation;
- trust;
- normalized weight;
- norm;
- cosine;
- sign agreement;
- validation loss delta;
- reason codes.

Default sorting should place rejected/high-anomaly clients first. Support column visibility and a simple client-ID/reason filter. Avoid server-side pagination until runs exceed a few thousand rows.

## Live updates and polling

The experiment detail page opens one SWR-managed SSE subscription while a run
is queued or running. SSE messages are bounded invalidation hints rather than a
second server-state cache: lifecycle changes revalidate the experiment and live
snapshot, event changes revalidate the live snapshot plus metrics and the
visible client round, and artifact changes revalidate artifact-backed views.
The browser coalesces bursts before revalidation. A reconnect immediately
refreshes current state; terminal status triggers one final refresh and closes
the stream.

Polling remains mandatory fallback and safety coverage. Suggested SWR intervals:

- running experiment status: 1000 ms;
- metrics series: 1500–2500 ms;
- selected-round client table: 1000–2000 ms;
- completed run: polling disabled.

While SSE is connected, active resources may relax to 10-second safety polling
and slow artifact resources to 30 seconds. Connecting or disconnected streams
use the faster intervals above. The UI identifies live, connecting, polling
fallback, and recorded states with visible text rather than color alone.

Use conditional keys to stop fetching when no experiment is selected. Back off or show a disconnected indicator after repeated failures.

## Digit/data display

The server may return a small curated set of sample images as PNG or compact arrays specifically authorized for visualization. Never expose an entire client dataset. In simulation mode, show:

- 1–3 samples per selected client;
- label histogram;
- partition size;
- whether samples are clean or transformed by a configured label/trigger attack.

## Accessibility and presentation

- Keyboard-accessible forms and tables.
- Text/status icon in addition to color.
- Tooltips explain anomaly, innovation, trust, and weight.
- Plot axes always include units and round numbers.
- Provide an explicit “simulator ground truth” badge for malicious labels; do not imply the detector knows them.

## Phase 6 implementation status

The dashboard consumes the Phase 5 control API through a same-origin Next.js
rewrite, validates every response with Zod, and uses SWR for lifecycle and
artifact-derived server state. The list, detail, and two-run comparison pages use
the committed coss source components; TanStack Table remains isolated to the
client-decision grid and ECharts owns experiment plots. Bounded metric and client
endpoints are followed through every page, active runs poll until terminal, and a
final revalidation captures the terminal response before polling stops.

Active detail pages also consume a strict live-round snapshot and one
deduplicated SWR subscription over server-sent events. The stream only drives
targeted SWR revalidation; it does not replace SWR or maintain a parallel copy of
experiment data. A responsive milestone grid updates server-observed round wait
locally between snapshots while preserving the client/server timing trust
boundary.

The public API currently exposes artifact metadata but no download route, and
does not expose authoritative run-duration timestamps. The UI therefore labels
artifact metadata and measured round timing explicitly rather than presenting
invented links or duration values. Curated samples remain optional and a missing
catalog is an expected empty state.

Visible Flower client decisions optionally carry fixed-shape, client-reported
task phase timings. The selected-round chart compares those bounded values and
the selected-client panel shows the exact phases. Flower orchestration residuals
remain separate from client phases and are explicitly described as mixed
transport/scheduling diagnostics. Aggregate-only SecAgg+ views continue to omit
all per-client records.

The runboard keeps existing experiments visible before the on-demand creation
form. Experiment detail uses Overview, Client evidence, and System tabs plus a
round trace so utility, client decisions, and runtime/provenance no longer form
one undifferentiated scroll. Aggregate-only runs omit the client tab. Shared
ECharts options use concrete canvas-safe colors, visible sparse-series markers,
explicit line/bar layering, and locally contained responsive chart canvases.
