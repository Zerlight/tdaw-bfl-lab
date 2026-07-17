# control-api instructions

The current code is a lifecycle scaffold. The target is a local-only Axum API with SQLite/SQLx persistence and safe subprocess supervision.

- Never build a shell command from user-provided strings. Use executable plus argument arrays.
- Store each run in a unique directory under `TDAW_DATA_DIR`.
- Validate experiment input against the shared contract before spawning.
- Persist status transitions and process exit information.
- Do not return full model updates through the API.
- Restrict CORS before any non-local deployment.
- Add integration tests with a temporary database and stub child process.
- Keep OpenAPI and `docs/05-api-and-event-contracts.md` synchronized.
