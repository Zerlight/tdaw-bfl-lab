# Local control-plane PostgreSQL

This Compose project runs the control API's metadata database on Docker Engine or
OrbStack. PostgreSQL binds only to host loopback, stores data in the named
`postgres-data` volume, and reports healthy only after `pg_isready` succeeds.
Run artifacts remain under `TDAW_DATA_DIR`; they are not stored in this volume.

Start the database and wait for readiness:

```bash
docker compose -f deploy/control/compose.yaml up --detach --wait
```

The local-only defaults match this API connection string:

```text
postgresql://tdaw:tdaw-local-only@127.0.0.1:5432/tdaw
```

Override `TDAW_POSTGRES_PASSWORD` and `TDAW_POSTGRES_PORT` before the first start
when the defaults are unsuitable. PostgreSQL initialization variables do not
change an existing named volume. The `mise run api` and
`mise run test-api-integration` tasks derive their connection URL from those
same variables. Set `TDAW_DATABASE_URL` explicitly when a password needs URL
escaping or when connecting to another PostgreSQL instance.

Stop PostgreSQL without deleting metadata:

```bash
docker compose -f deploy/control/compose.yaml down
```

To delete this volume together with every other generated project artifact and
dependency, stop locally running project processes and use the confirmed
repository-wide `mise run purge` task.

Use `mise run purge-experiments` instead when only experiment metadata, run
artifacts, sweep outputs, final matrices, and per-run Flower control records need
to be reset. It preserves downloaded data, Flower identity state, dependencies,
caches, and build outputs.
