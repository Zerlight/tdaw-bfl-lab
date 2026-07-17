# Experiment configurations

All committed experiments must be reproducible from one configuration file and one seed. Keep large sweep outputs out of Git.

- `smoke.toml`: five-round, five-client TDAW sign-flip sanity run.
- `fedavg-signflip.toml`: same workload with FedAvg.
- `tdaw-label-flip-noniid.toml`: longer label-flip/Dirichlet example.
- `tdaw-onoff-signflip.toml`: on/off attacker scenario for the temporal component.
- `tdaw-fingerprint-only-signflip.toml`: current-round ablation with no per-client temporal feature or trust memory.
- `tdaw-ema-signflip.toml`: trust-memory ablation without the anomaly-innovation penalty/recovery term.

For a fair comparison, copy a config and change only `run.name` and the intended independent variable. The partition manifest and malicious-client selection are deterministic from `run.seed`.
