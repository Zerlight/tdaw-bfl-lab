# Experiment configurations

All committed experiments must be reproducible from one configuration file and one seed. Keep large sweep outputs out of Git.

- `smoke.toml`: five-round, five-client TDAW sign-flip sanity run.
- `fedavg-signflip.toml`: same workload with FedAvg.
- `tdaw-label-flip-noniid.toml`: longer label-flip/Dirichlet example.
- `tdaw-onoff-signflip.toml`: on/off attacker scenario for the temporal component.
- `tdaw-fingerprint-only-signflip.toml`: current-round ablation with no per-client temporal feature or trust memory.
- `tdaw-ema-signflip.toml`: trust-memory ablation without the anomaly-innovation penalty/recovery term.
- `tdaw-full-signflip.toml`: full innovation/hysteresis ablation matched to the fingerprint-only and EMA sign-flip configs.
- `flower-secaggplus-smoke.toml`: one-round, five-client aggregate-only FedAvg comparison using Flower SecAgg+ with the official example's integer share and quantization defaults.

For a fair comparison, copy a config and change only `run.name` and the intended independent variable. The partition manifest and malicious-client selection are deterministic from `run.seed`.

`data.num_clients` always means logical data partitions, not Docker container count. In Flower modes, each server-observed source node is resolved through the run's deployment/partition mapping to the same zero-padded logical ID used locally, such as `client-00`. The mapping is materialized with the run and must not depend on a container name, Compose ordinal, or client-reported identity.

The three `tdaw-*-signflip.toml` ablation configs use the same seed, workload, attack, validation, scoring, weighting, and clipping settings. Fingerprint-only uses `rho = 0`; EMA changes only `rho` to `0.8`; full changes only the innovation penalty/recovery coefficients to `0.25` and `0.05`. All three keep the temporal fingerprint component disabled and the soft-rejection warm-up at zero, so the comparison isolates current-round scoring, EMA memory, and innovation/hysteresis in sequence.

`flower-secaggplus-smoke.toml` must remain a separate `fedavg` profile with `server_validation = false`. Its `secaggplus.num_shares` and `reconstruction_threshold` are explicit integer counts; proportional values are rejected so Python, Rust, and the UI agree before submission. The selected-client count and quantization range must leave strict headroom below the modulus, and the resolved manifest must keep every sample weight positive after quantization. Secure mode never enables TDAW or treats client-reported metrics as evidence.

`mise run run-sweep` expands `configs/smoke.toml` into the paired `3 × 3` matrix of malicious fractions (`0`, `0.2`, `0.4`) and data levels (IID, Dirichlet `alpha = 1.0`, Dirichlet `alpha = 0.3`). It writes materialized per-case inputs and fully resolved runs plus checkpointed `summary.json` and `summary.csv` files under a timestamped `.data/sweeps/p1-coverage-*` directory. Each checkpoint file is replaced atomically, with JSON as the authority and CSV as its derived table. Each completed or failed child with a validated run directory also retains its captured `stdout.log` and `stderr.log`; the sweep root is reserved atomically and never overwritten.
