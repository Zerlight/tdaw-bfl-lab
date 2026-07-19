# Threat model

## System assumptions

- A centralized server coordinates synchronous training rounds.
- The server software and server-held calibration set are trusted in the primary experiment.
- Clients may own heterogeneous MNIST label distributions.
- The simulator knows which clients are malicious for evaluation, but the weighting algorithm does not receive that ground-truth label.
- Individual model deltas are visible to the server in `local-research` and `flower-visible` modes.
- `local-research` runs logical clients in one trusted simulator process; `flower-visible` runs stable logical clients through long-lived SuperNodes. This operational separation does not change the server-visible-update trust model.
- A missing or unavailable training container is a dropout/infrastructure failure. It is not evidence that the client submitted a malicious update.

## Adversary

A configured fraction of participating clients may be Byzantine. A Byzantine client can return an arbitrary vector of the correct dimension and can manipulate its local training data. The initial matrix covers:

| Attack | Mechanism | Main detector signal |
|---|---|---|
| Sign flip/scaling | Return `-s * honest_delta` | cosine, sign agreement, norm |
| Gaussian/random update | Replace delta with random noise | norm, direction, validation |
| Label flip | Train on systematically relabeled examples | validation, direction, temporal drift |
| On-off attack | Alternate benign and malicious rounds | anomaly innovation and hysteresis |

A backdoor/targeted trigger attack is optional because it requires an attack-success-rate evaluation path and careful trigger construction.

## Capabilities not assumed in the first study

The attacker is not initially assumed to know:

- the exact server calibration examples;
- all detector thresholds;
- other clients' current updates before submitting its update;
- random seeds or the final client sample for the round.

A stretch adaptive attack may optimize against known fingerprint features. It must be labeled separately because simple detectors often degrade against adaptive attackers.

## Byzantine robustness claim discipline

The project may say:

- “evaluated under configured Byzantine/model-poisoning attacks”;
- “more robust than the selected baselines in these experiments”;
- “reduced malicious weight mass”;
- “history-aware weighting improved/worsened the measured trade-off.”

It must not say:

- “provably Byzantine robust” without a theorem and assumptions;
- “secure” merely because clients do not transmit raw data;
- “privacy preserving” in visible-update mode;
- “detects all malicious clients.”

## Privacy limitations

Model deltas and gradients can leak training information. The default mode intentionally exposes individual updates to support detection. Use MNIST only, keep the project offline, and do not substitute real private data.

Flower SecAgg+ protects individual updates from server inspection by revealing only an aggregate. That privacy property removes the evidence used by TDAW. A future privacy-and-robustness design would require secure validation, MPC, zero-knowledge constraints, trusted hardware, or another protocol that computes/checks weights without revealing updates. This is a research gap, not an implementation toggle.

SecAgg+ does not prove that a client's contribution is benign, correctly trained, or within a TDAW acceptance region. It also does not hide all protocol metadata: the server still observes selected nodes, failures/dropouts, masked messages, and the recovered aggregate. Client-reported scalar metrics are not trusted as security evidence. Recorded deployment runs still require TLS and authenticated SuperNodes; the local insecure profile is a plumbing check only.

Docker or OrbStack container boundaries do not provide secure aggregation, protect updates from the centralized server, or make untrusted code safe to run with host privileges. Only the Rust control API receives PostgreSQL credentials; the local runner/ServerApp receives only its unique artifact path, and training nodes receive neither. Under Flower `subprocess` isolation, trusted app processes share their parent service container's filesystem namespace, so this is a semantic control-plane boundary rather than per-run OS filesystem isolation. No application component receives the Docker Engine socket. The insecure local Flower profile is confined to the private Compose network and loopback-bound control endpoints and proves plumbing only; recorded runs require TLS plus unique-key SuperNode authentication/registration.

## Non-IID false positives

Honest clients with rare labels can legitimately produce updates that differ in direction and validation impact. Therefore:

- evaluate IID and multiple Dirichlet alpha values;
- report false-positive rate and per-label/client behavior;
- avoid a single aggressive hard threshold;
- use a warm-up and temporal state;
- retain sample-count-independent diagnostics;
- include current-round robust baselines designed for heterogeneity where feasible.

## Server validation assumption

The calibration subset is a root of trust similar in spirit to FLTrust/validation-based methods. It introduces bias and may not represent all client distributions. Record its size, class balance, and seed. Include a no-validation ablation.

## Bootstrap limitation

The previous accepted aggregate is unavailable in the first round. Unless a trusted server-root update or candidate-validation signal is used, a same-magnitude sign reversal can evade direction-based evidence during bootstrap. Report the chosen bootstrap policy and do not hide this warm-up limitation.
