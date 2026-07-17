# Security scope

This is a research prototype, not a production federated-learning service.

The default mode sends individual client model updates to the centralized server. It therefore does **not** provide secure aggregation or protection against an honest-but-curious server. Do not run the prototype on sensitive real-world data.

Report accidental secret exposure or dependency vulnerabilities privately to the workshop repository maintainers. Never commit API tokens, personal datasets, or model artifacts derived from private data.
