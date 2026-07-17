# control-api instructions

The current code is a lifecycle scaffold. The target is a local-only Axum API with PostgreSQL/SQLx persistence, a PostgreSQL container run through Docker Compose or OrbStack, and execution-mode-aware run supervision.

- Never build a shell command from user-provided strings. Use executable plus argument arrays.
- For `local-research`, supervise exactly one simulator subprocess per experiment.
- For Flower modes, submit/cancel a run against the already-running SuperLink and persist its `flower_run_id` separately from the project UUID `run_id`. Do not create client containers from the API.
- Never mount or otherwise expose the Docker Engine socket to the control API.
- The control API is the only component that receives PostgreSQL credentials. Pass a unique artifact path—not a database URL—to the local runner/ServerApp boundary.
- Store each run in a unique directory under `TDAW_DATA_DIR`.
- Validate experiment input against the shared contract before spawning.
- Persist status transitions and process exit information.
- Do not return full model updates through the API.
- Restrict CORS before any non-local deployment.
- Add integration tests with an isolated temporary PostgreSQL database, a stub local child process, and a stub Flower run-submission boundary.
- Keep OpenAPI and `docs/05-api-and-event-contracts.md` synchronized.
