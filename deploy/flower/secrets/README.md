# Local Flower credentials

This directory is ignored except for this file. Never commit credentials or locally issued certificates.

The authenticated Compose overlay expects:

- `ca.crt`, `server.pem`, and `server.key` for SuperLink TLS;
- one unencrypted OpenSSH P-384 private key named `supernode-00` through `supernode-04`;
- the matching `.pub` files on the host for `flwr supernode register`.

The server certificate must be valid for every address used by the containers and CLI, including the `superlink` Compose DNS name. See the deployment README before generating or mounting credentials.
