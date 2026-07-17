# Web application rules

- Use Next.js App Router and React client components only where interaction requires them.
- Fetch server state with SWR. Do not add React Query, TanStack Query, TanStack Router, or TanStack Form.
- TanStack Table is the only permitted TanStack package.
- Use Apache ECharts for experiment plots.
- Initialize coss UI through `mise run coss-init`, review the generated files and license notices, then replace the temporary primitives under `components/ui` incrementally.
- Parse external API payloads with Zod before rendering them.
- Never request or display full model updates. The UI consumes only metrics, fingerprints, decisions, small digit samples, and lifecycle metadata.
- Keep polling simple until measured load justifies WebSockets.
