# TDAW algorithm specification

## 1. Inputs and notation

At round `t`, selected client `i` returns a model delta:

\[
\Delta_i^t = \theta_i^t - \theta^t,
\]

where `theta^t` is the global model before local training. Let `n_i` be the number of local examples used. The server may also compute the loss change on a small calibration set:

\[
q_i^t = L_{val}(\theta^t + \Delta_i^t) - L_{val}(\theta^t).
\]

Positive `q_i^t` means the candidate update worsens server validation loss.

The name **temporal difference** in this repository means a difference between consecutive anomaly scores. It is not reinforcement-learning temporal-difference learning.

## 2. Fingerprint

The initial fingerprint is deliberately small and interpretable:

\[
f_i^t = [
\log(\lVert\Delta_i^t\rVert_2 + \epsilon),
\operatorname{mean}|\Delta_i^t|,
\max|\Delta_i^t|,
\cos(\Delta_i^t, r^t),
\operatorname{signagree}(\Delta_i^t, r^t),
\operatorname{drift}(f_i^t, f_i^{t-1}),
q_i^t
].
\]

`r^t` is a trusted or robust direction reference. Preferred choices, in order:

1. previous accepted aggregate delta;
2. server-root update computed on the calibration data;
3. no directional feature in round 1;
4. a current-round coordinate median only as a bootstrap ablation.

Without a server-root reference or candidate validation, a same-norm sign flip may be weakly observable in round 1. The default smoke profile therefore enables server validation; an attack-free warm-up or root-direction bootstrap is an explicit alternative experiment.

Temporal drift always compares the log norm, mean absolute value, and maximum absolute value. Optional direction, sign-agreement, and validation components contribute only when that component is present in both the current and previous fingerprints. Missing optional evidence is omitted rather than treated as zero, so a reference or validation signal becoming available does not itself create artificial drift.

Hard gates run before soft scoring:

- reject any update with NaN/Inf;
- reject dimension mismatch;
- reject absurd absolute norm above a configured safety cap;
- optionally reject exact-zero updates after
  `min_rounds_before_zero_reject` prior observations.

Hard-gated updates are excluded from round statistics and soft scoring, cannot be restored by the fallback policy, and do not advance `ClientHistory` in the Rust core. Their decisions use zero component scores, `anomaly_score = 1` as a hard-rejection sentinel, zero innovation, unchanged trust, and an authoritative hard-gate reason code.

### Optional layerwise extension

For the MLP, record norm ratios per parameter tensor or layer. Do not use a full per-coordinate fingerprint. A layerwise extension is useful as a LEGATO-inspired ablation, but it is not priority P0.

## 3. Robust round normalization

For a scalar feature `x_i`, compute:

\[
\tilde{x} = \operatorname{median}_i(x_i),
\qquad
\operatorname{MAD}(x) = 1.4826\,\operatorname{median}_i |x_i-\tilde{x}| + \epsilon,
\]

\[
z_i = \frac{x_i-\tilde{x}}{\operatorname{MAD}(x)}.
\]

Median/MAD prevents one extreme client from setting the scale. Direction, sign, temporal drift, and validation features are mapped to `[0,1]` through monotonic threshold functions.

## 4. Current anomaly score

Let component scores be:

- `a_norm`: excess robust z-score of log norm;
- `a_dir`: penalty for low cosine similarity;
- `a_sign`: penalty for low sign agreement;
- `a_time`: penalty for large fingerprint drift;
- `a_val`: penalty for positive validation-loss change.

Then:

\[
a_i^t = \operatorname{clip}_{[0,1]}
\left(
\frac{
\lambda_n a_{norm} +
\lambda_d a_{dir} +
\lambda_s a_{sign} +
\lambda_t a_{time} +
\lambda_v a_{val}
}{
\lambda_n+\lambda_d+\lambda_s+\lambda_t+\lambda_v
}
\right).
\]

Every component and threshold must be included in the event output so the result remains explainable.

## 5. Temporal-difference trust

Define anomaly innovation:

\[
d_i^t = a_i^t - a_i^{t-1}.
\]

Update trust with asymmetric hysteresis:

\[
T_i^t = \operatorname{clip}_{[0,1]}\left(
\rho T_i^{t-1}
+ (1-\rho)(1-a_i^t)
- \eta [d_i^t]_+
+ \kappa [-d_i^t]_+
\right),
\]

where:

- `rho` controls memory;
- `eta` is the worsening penalty;
- `kappa` is the recovery bonus;
- `eta` and `kappa` must be finite and non-negative;
- require `eta > kappa` for fast punishment and slower restoration when the innovation term is enabled; `eta = kappa = 0` explicitly disables innovation for the fingerprint-only and EMA ablations.

New clients begin at `initial_trust` in `[0, 1]`, not perfect trust. A minimum number of observations can be required before hard rejection based only on history.

In the MVP, a client's history advances only when that client participates. Thus `d_i^t` means the change since its **last observed update**, not necessarily the immediately preceding global round. Time-gap decay or staleness correction is a useful ablation but is not part of priority P0.

## 6. Weight logits and rejection

A soft logit combines data volume, trust, and current anomaly:

\[
\ell_i^t = p\log(n_i+1) + \beta T_i^t - \mu a_i^t.
\]

For accepted clients:

\[
\hat{w}_i^t = \exp(\ell_i^t / \tau),
\qquad
w_i^t = \frac{\hat{w}_i^t}{\sum_j \hat{w}_j^t}.
\]

The implementation subtracts the maximum accepted scaled logit from every accepted scaled logit before exponentiation. This common shift is mathematically neutral for normalization and capped water-filling while preventing overflow; reported raw weights are therefore finite relative weights rather than the unscaled exponential values.

Apply a maximum client-weight cap through water-filling normalization. Reject when a hard gate fires or `a_i^t >= reject_threshold` after any configured warm-up.

If all clients would be rejected, use an explicit fallback policy and record it. The default research fallback retains the lowest-anomaly client for that round rather than silently returning a zero update.

## 7. Clipping and aggregation

Compute the median norm of accepted updates and a clipping radius:

\[
c^t = \gamma\,\operatorname{median}_{i:w_i>0}\lVert\Delta_i^t\rVert_2.
\]

Clip each accepted update:

\[
\bar{\Delta}_i^t = \Delta_i^t
\min\left(1, \frac{c^t}{\lVert\Delta_i^t\rVert_2+\epsilon}\right).
\]

Aggregate:

\[
\Delta^t = \sum_i w_i^t\bar{\Delta}_i^t,
\qquad
\theta^{t+1}=\theta^t+\Delta^t.
\]

## 8. Required baselines and ablations

Baselines:

- FedAvg by sample count;
- coordinate-wise median;
- coordinate-wise trimmed mean.

Ablations:

1. fingerprint features with no history;
2. anomaly EMA with no innovation term;
3. full temporal-difference hysteresis;
4. no server validation feature;
5. no direction/sign feature;
6. optional layerwise features.

Do not compare only against FedAvg. The main result should show whether temporal information adds value beyond a reasonable current-round robust rule.

## 9. Complexity

For `m` clients and update dimension `d`:

- fingerprint norm/direction/sign: `O(md)`;
- robust scalar statistics: `O(m log m)` for each small feature;
- temporal update and weighting: `O(m)`;
- clipped weighted mean: `O(md)`;
- coordinate median/trimmed mean: approximately `O(dm log m)`;
- Krum-style pairwise methods, if added, cost roughly `O(m^2 d)` and are not required.

The implementation must report:

- tensor conversion time;
- Rust fingerprint/scoring time;
- Rust aggregation time;
- server validation time;
- total round time.

## 10. Pseudocode

```text
for round t:
    selected = sample_clients(seed, t)
    updates = train_clients(global_model, selected)
    updates = inject_configured_attacks(updates)

    base_validation_loss = evaluate(global_model, server_validation)
    for client i:
        q_i = evaluate(global_model + update_i, validation) - base_validation_loss
        f_i = fingerprint(update_i, reference, previous_fingerprint_i, q_i)

    round_stats = robust_median_mad({f_i})
    for client i:
        anomaly_i = score(f_i, round_stats)
        innovation_i = anomaly_i - previous_anomaly_i
        trust_i = asymmetric_temporal_update(history_i, anomaly_i, innovation_i)
        accepted_i, raw_weight_i = reject_and_weight(client_i, anomaly_i, trust_i)

    weights = capped_normalize(raw_weights)
    clipped_updates = median_norm_clip(accepted_updates)
    aggregate = weighted_sum(clipped_updates, weights)
    global_model += aggregate

    persist fingerprints, component scores, trust, weights, timings, and evaluation
    reference = aggregate
```
