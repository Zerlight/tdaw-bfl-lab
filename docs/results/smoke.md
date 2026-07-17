# Five-round smoke result

Status: **not yet executed under the pinned toolchain**.

After `mise run run-smoke` succeeds, record:

- run directory and summary hash;
- final and best test accuracy;
- malicious client's per-round anomaly, trust, accepted state, and weight;
- honest clients' total weight;
- any fallback or clipping event;
- Rust bridge/fingerprint/scoring/aggregation timing;
- whether rerunning with the same seed preserves client/malicious selection;
- any deviation from expected behavior.

Expected qualitative check: after directional history and validation evidence become available, the configured sign-flip client should receive substantially less aggregation weight than comparable honest clients. This is a smoke expectation, not a publication claim.
