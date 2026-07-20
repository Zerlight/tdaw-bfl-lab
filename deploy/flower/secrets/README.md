# Local Flower credentials

This directory is ignored except for this file. Never commit credentials or locally issued certificates.

The authenticated Compose overlay expects:

- `ca.crt`, `ca.key`, `server.pem`, and `server.key` for the local CA and SuperLink TLS;
- one unencrypted OpenSSH P-384 private key named `supernode-00` through `supernode-04`;
- the matching `.pub` files on the host for `flwr supernode register`.
- `supernode-00-appio.pem`/`.key` through `supernode-04-appio.pem`/`.key` for the optional external AppIO servers;
- six raw HMAC files: `server-superexec-auth` and `supernode-00-superexec-auth` through `supernode-04-superexec-auth`.

Run `mise run flower-provision` from the repository root. The helper refuses to overwrite any credential unless `--force` is explicitly provided. The server certificate covers `superlink` and `127.0.0.1`; each AppIO certificate covers its matching SuperNode DNS name. See the deployment README before generating or mounting credentials.
