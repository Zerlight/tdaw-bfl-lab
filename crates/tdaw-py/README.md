# tdaw-py

A deliberately thin PyO3 adapter. Algorithm policy belongs in `tdaw-core`.

Primary call:

```python
payload_json, aggregate, output_json_serialization_us = tdaw_py.decide_and_aggregate(
    client_ids,
    updates_2d_float64,
    sample_counts,
    reference_or_none,
    previous_fingerprints_json_or_none,
    histories_json_or_none,
    validation_loss_deltas_or_none,
    config_json_or_none,
)
```

The JSON payload contains fingerprints, decisions, next histories, clipping diagnostics, and timings. It never contains complete update vectors. The aggregate is returned as a NumPy array; the third return value isolates serialization of the Rust payload.

Use `tdaw_py.resolve_tdaw_config(config_json_or_none)` to expand a partial configuration through the versioned Rust defaults before persisting or executing it.
