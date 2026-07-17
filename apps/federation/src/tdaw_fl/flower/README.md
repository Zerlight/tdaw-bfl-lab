# Flower adapter staging area

The local simulator is the P0 reference implementation. Port it to Flower only after the same deterministic synthetic round can be shown to produce an equivalent aggregate.

Planned files:

- `client_app.py`: Flower `ClientApp` wrapper around the shared PyTorch local-training function.
- `server_app.py`: Flower `ServerApp` composition and run configuration.
- `strategy.py`: visible-update custom strategy that converts individual client updates to a contiguous NumPy matrix and calls `tdaw_py.decide_and_aggregate`.
- `secaggplus.py`: separate aggregate-only comparison profile; it must disable per-client server-side fingerprinting.

Do not copy an old Flower tutorial API from memory. Generate a current official PyTorch quickstart on the target machine, then adapt its current `ClientApp`/`ServerApp` conventions while preserving this repository's algorithm and event contracts.
