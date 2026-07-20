# Experiment configurations

All committed experiments must be reproducible from one configuration file and one seed. Keep large sweep outputs out of Git.

- `smoke.toml`: five-round, five-client TDAW sign-flip sanity run.
- `fedavg-signflip.toml`: same workload with FedAvg.
- `tdaw-label-flip-noniid.toml`: longer label-flip/Dirichlet example.
- `tdaw-onoff-signflip.toml`: on/off attacker scenario for the temporal component.
- `tdaw-fingerprint-only-signflip.toml`: current-round ablation with no per-client temporal feature or trust memory.
- `tdaw-ema-signflip.toml`: trust-memory ablation without the anomaly-innovation penalty/recovery term.
- `tdaw-full-signflip.toml`: full innovation/hysteresis ablation matched to the fingerprint-only and EMA sign-flip configs.
- `final-temporal-matrix.json`: frozen four-condition, three-seed definition for the final 12-run temporal ablation.
- `final-temporal-{fedavg,fingerprint-only,ema,full}.toml`: matched 20-round on-off sign-flip conditions referenced by the frozen matrix.
- `flower-visible-smoke.toml`: one-round, five-client visible-update TDAW deployment acceptance case.
- `flower-visible-fedavg-smoke.toml`: one-round plain visible FedAvg baseline paired with the SecAgg+ case.
- `flower-secaggplus-smoke.toml`: paired one-round, five-client aggregate-only FedAvg comparison using Flower SecAgg+ with the official example's integer share and quantization defaults.

For a fair comparison, copy a config and change only `run.name` and the intended independent variable. The partition manifest and malicious-client selection are deterministic from `run.seed`.

`data.num_clients` always means logical data partitions, not a request to create Docker containers. Local research runs may use any schema-valid count. Flower runs use 2 through 10 logical clients (`flower-secaggplus` requires at least 3) from one fixed, authenticated 10-SuperNode fleet. A run with `N` clients binds the canonical prefix `client-00` through `client-(N-1)` to the corresponding provisioned nodes; extra fleet nodes remain online but do not participate. Each server-observed source node is resolved through the run's deployment/partition mapping, which must not depend on a Compose ordinal or client-reported identity.

The three `tdaw-*-signflip.toml` ablation configs use the same seed, workload, attack, validation, scoring, weighting, and clipping settings. Fingerprint-only uses `rho = 0`; EMA changes only `rho` to `0.8`; full changes only the innovation penalty/recovery coefficients to `0.25` and `0.05`. All three keep the temporal fingerprint component disabled and the soft-rejection warm-up at zero, so the comparison isolates current-round scoring, EMA memory, and innovation/hysteresis in sequence.

The final matrix deliberately avoids another Cartesian sweep. It fixes one IID, 10-client,
20-round on-off sign-flip workload and crosses FedAvg plus the same three TDAW variants with seeds
`20260721`, `20260722`, and `20260723` (12 runs). The reference execution completed all 12 cells
with zero failures at Git commit `ba301b469925b1192ea71a93c6dc08d4b179535d`; its
experiment-source fingerprint is
`1244683830a30ab1f58aff44e8b9ec078593fba5402a5ea445064a87e064b85d`, and generated results are
committed under [`docs/results/final-temporal`](../docs/results/final-temporal/tables.md).

`mise run run-final-matrix` materializes every seed/config pair beneath one exclusive timestamped
directory and atomically checkpoints completed and failed cells after each run. If interrupted,
pass the printed directory back with `--matrix-dir <path> --resume`; recorded failures remain in
the checkpoint instead of being silently retried or dropped. Analyze a completed directory with
`mise run analyze-final-matrix -- <matrix-directory>`. The analyzer re-verifies every artifact and
event stream, enforces paired partitions/attackers and one shared Git commit, and emits CSV,
Markdown, and SVG outputs with sample standard deviations and two-sided Student-t 95% confidence
intervals across the three seeds. The manifest also declares the narrow Git path scope that can
affect the experiment. The runner requires that scope committed and clean at startup and around
every case, records its deterministic tree fingerprint, and allows unrelated workspace changes to
remain visible through the separate global dirty flag.

`flower-secaggplus-smoke.toml` must remain a separate `fedavg` profile with `server_validation = false`. Its `secaggplus.num_shares` and `reconstruction_threshold` are explicit integer counts; proportional values are rejected so Python, Rust, and the UI agree before submission. The selected-client count and quantization range must leave strict headroom below the modulus, and the resolved manifest must keep every sample weight positive after quantization. Secure mode never enables TDAW or treats client-reported metrics as evidence. The authenticated visible TDAW, paired visible FedAvg/SecAgg+, and external-process acceptances are recorded in [`docs/results/flower-deployment.md`](../docs/results/flower-deployment.md); they are one-round deployment checks, and SecAgg+ communication counts Flower record payloads with transport framing excluded rather than wire bytes.

The earlier P1 coverage sweep is separate historical evidence, not part of the final temporal matrix. `mise run run-sweep` expands `configs/smoke.toml` into the paired `3 × 3` matrix of malicious fractions (`0`, `0.2`, `0.4`) and data levels (IID, Dirichlet `alpha = 1.0`, Dirichlet `alpha = 0.3`). It writes materialized per-case inputs and fully resolved runs plus checkpointed `summary.json` and `summary.csv` files under a timestamped `.data/sweeps/p1-coverage-*` directory. Each checkpoint file is replaced atomically, with JSON as the authority and CSV as its derived table. Each completed or failed child with a validated run directory also retains its captured `stdout.log` and `stderr.log`; the sweep root is reserved atomically and never overwritten.
