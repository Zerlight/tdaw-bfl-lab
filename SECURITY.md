# Security scope

This is a research prototype, not a production federated-learning service.

The default mode sends individual client model updates to the centralized server. It therefore does **not** provide secure aggregation or protection against an honest-but-curious server. Do not run the prototype on sensitive real-world data.

Report accidental secret exposure or dependency vulnerabilities privately to the workshop repository maintainers. Never commit API tokens, personal datasets, or model artifacts derived from private data.

The planned local PostgreSQL service must bind only to the loopback interface. Any committed development credentials are for the disposable local Docker Compose/OrbStack environment only and must not be reused for shared or production databases.

Only the Rust control API may receive PostgreSQL credentials. A local runner or ServerApp receives only its unique run-artifact path. Training-node containers receive neither, and no application container receives the Docker Engine socket. Mounting the Docker socket would give the control API broad host-level control, so Flower infrastructure starts outside the API and the API only submits or cancels runs. Local insecure Flower transport is acceptable only on the loopback/private Compose network; multi-machine deployment requires TLS plus SuperNode authentication/registration.

Container separation is an operational boundary, not a privacy or Byzantine-security guarantee. `flower-visible` still reveals individual model deltas to the server, and an unavailable container is a dropout rather than evidence that the client submitted a malicious update.
