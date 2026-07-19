# Workshop report outline

## 1. Introduction

- Problem: client updates can be faulty or adversarial.
- Challenge: current-round outlier rules confuse non-IID honest clients and can miss time-varying attackers.
- Question: can a compact temporal trust mechanism improve the trade-off?
- Contributions stated conservatively.

## 2. Background and related work

- Federated/collaborative learning and model deltas.
- Byzantine attacks and robust aggregation.
- Fingerprint/sign/direction methods.
- History-aware detection and reputation.
- Server validation/root-data methods.
- Privacy/secure-aggregation tension.

## 3. Threat model and assumptions

- Centralized trusted server.
- Visible individual updates in the primary mode.
- Attack classes and attacker knowledge.
- MNIST/non-IID limitations.
- Server calibration-data assumption.

## 4. Method

- Fingerprint definition.
- Median/MAD normalization.
- Anomaly components.
- Temporal innovation and asymmetric trust.
- Weight normalization, rejection, clipping, aggregation.
- Complexity.

## 5. System implementation

- Rust core and PyO3 bridge.
- PyTorch/Flower orchestration.
- Local vs Flower-visible vs SecAgg+ modes.
- Long-lived SuperLink/SuperNode deployment topology and SuperExec isolation profile.
- Experiment event/control/dashboard architecture.

## 6. Experimental setup

- Model/data/partition.
- Attacks and malicious fractions.
- Baselines/ablations.
- Seeds and tuning procedure.
- Utility, robustness, and cost metrics.
- Manifest-backed logical identity mapping, container image versions, resource limits, and startup/readiness accounting.

## 7. Results

- All-honest cost/accuracy.
- Attack robustness.
- Temporal ablation.
- Non-IID false positives.
- On-off behavior.
- Runtime/communication.
- Flower/SecAgg+ observability comparison.
- SecAgg+ stage-time and application-payload overhead, with transport framing excluded and no per-client robustness claims.

## 8. Discussion

- When temporal state helps.
- Failure cases and adaptive attackers.
- Calibration-set bias.
- Privacy vs robustness.
- Whether Rust materially changes server overhead at MNIST scale.

## 9. Limitations and future work

- No formal proof.
- Small dataset/model and few clients.
- Workshop-scale logical clients; containerized Flower nodes are not a production cross-device deployment.
- Visible-update privacy limitation.
- Secure scoring/MPC as future work.
- Better heterogeneity-aware and layerwise fingerprints.

## 10. Conclusion

Answer the research question directly and avoid universal robustness claims.
