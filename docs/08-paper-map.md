# Literature map

This is a project-oriented reading list, not a complete systematic review. Read the starred papers first.

## Closest to the proposed idea

### ★ FLDetector — historical update consistency

**Zaixi Zhang, Xiaoyu Cao, Jinyuan Jia, Neil Zhenqiang Gong. KDD 2022.**

- Link: https://arxiv.org/abs/2207.09209
- Core idea: predict a client's current update from its historical updates and flag persistent inconsistency.
- Relevance: strongest evidence that cross-round client behavior is useful for model-poisoning detection.
- Difference from this project: FLDetector uses a more elaborate historical prediction process; TDAW proposes a compact fingerprint, robust round score, and asymmetric trust update that is easier to implement and ablate.
- Risk: an adaptive or naturally drifting honest client may look inconsistent.

### ★ SignGuard — magnitude, sign, and similarity fingerprints

**Jian Xu, Shao-Lun Huang, Linqi Song, Tian Lan. 2021.**

- Link: https://arxiv.org/abs/2109.05872
- Core idea: combine magnitude, sign, and similarity statistics to filter malicious updates.
- Relevance: directly motivates the proposed low-dimensional fingerprint.
- Difference: TDAW adds cross-round state, validation evidence, soft weights, and hysteresis.

### ★ FLTrust — server root data and directional trust

**Xiaoyu Cao, Minghong Fang, Jia Liu, Neil Zhenqiang Gong. NDSS 2021.**

- Link: https://www.ndss-symposium.org/ndss-paper/fltrust-byzantine-robust-federated-learning-via-trust-bootstrapping/
- DOI: 10.14722/ndss.2021.24434
- Core idea: compute a trusted server update from a small clean root dataset, score client directions by cosine similarity, normalize magnitudes, and take a trust-weighted average.
- Relevance: justifies a small server calibration set, direction reference, and norm control.
- Difference: TDAW tracks temporal change and can use candidate validation loss in addition to a root direction.
- Assumption to expose: clean representative server data.

### ★ FoolsGold — historical similarity and Sybil behavior

**Clement Fung, Chris J. M. Yoon, Ivan Beschastnikh. 2018.**

- Link: https://arxiv.org/abs/1808.04866
- Core idea: downweight clients whose historical updates are overly similar, targeting coordinated Sybils.
- Relevance: demonstrates a practical history-based weighting/reputation mechanism.
- Difference: TDAW primarily compares a client to its own history and a robust/reference direction; it does not initially model pairwise Sybil similarity.

### Byzantine-robust FL through spatial-temporal analysis

**Zhuohang Li, Luyang Liu, Jiaxin Zhang, Jian Liu. ICPADS 2021.**

- Link: https://research.google/pubs/byzantine-robust-federated-learning-through-spatial-temporal-analysis-of-local-model-updates/
- Core idea: use geometric clustering plus momentum-based temporal speculation for time-varying malicious behavior.
- Relevance: particularly close in spirit and important when assessing novelty.
- Action: compare its temporal mechanism carefully before claiming a new temporal concept.

## Adaptive/validation weighting

### FedVal

**Viktor Valadi et al. 2023.**

- Link: https://arxiv.org/abs/2306.04040
- Core idea: server-side validation scoring determines aggregation balance and can address robustness/fairness.
- Relevance: motivates the optional validation-loss component and highlights the “different good vs different bad” problem under heterogeneity.

### Zeno++

**Cong Xie, Sanmi Koyejo, Indranil Gupta. 2019.**

- Link: https://arxiv.org/abs/1903.07020
- Core idea: score candidate updates by estimated descent on a server-side objective.
- Relevance: a simple precedent for validation-based accept/reject scoring.
- Caveat: originally asynchronous SGD rather than the exact cross-device FL setting.

### Auto-weighted Robust Federated Learning

**Shenghui Li, Edith Ngai, Fanghua Ye, Thiemo Voigt. 2021.**

- Link: https://arxiv.org/abs/2101.05880
- Core idea: jointly learn client weights and the global model using client-loss information.
- Relevance: shows that auto-weighting itself is established; contribution must be the fingerprint/history design and evaluation rather than “using weights.”

## Robust aggregation under heterogeneity

### ★ GAS — Gradient Splitting

**Yuchen Liu et al. ICML 2023.**

- Link: https://proceedings.mlr.press/v202/liu23d.html
- Core idea: split high-dimensional gradients so existing robust aggregation rules work better under non-IID data and the curse of dimensionality.
- Relevance: supports lightweight grouped/layerwise fingerprints and reminds the team that full-vector distances can fail under heterogeneity.

### LEGATO

**Kamala Varma, Yi Zhou, Nathalie Baracaldo, Ali Anwar. IEEE CLOUD 2021.**

- Link: https://arxiv.org/abs/2107.12490
- Core idea: layerwise dynamic reweighting based on layer-specific robustness, with an efficiency motivation.
- Relevance: optional layerwise fingerprint ablation and cost comparison.

### Fixing by Mixing / NNM

**Youssef Allouah et al. AISTATS 2023.**

- Link: https://proceedings.mlr.press/v206/allouah23a.html
- Core idea: nearest-neighbor mixing adapts Byzantine methods to heterogeneous data.
- Relevance: theoretical and empirical reminder that honest non-IID outliers are difficult to distinguish from Byzantine clients.

### Byzantine-Robust Federated Learning with Optimal Statistical Rates

**Banghua Zhu et al. AISTATS 2023.**

- Link: https://proceedings.mlr.press/v206/zhu23b.html
- Relevance: reference for stronger robust-statistics baselines and the gap between empirical workshop defenses and provable methods.

## Privacy/robustness tension

### Flower SecAgg/SecAgg+

- Docs: https://flower.ai/docs/framework/explanation-ref-secure-aggregation-protocols.html
- Example: https://flower.ai/docs/examples/flower-secure-aggregation.html
- Relevance: Flower can supply secure summation out of the box, but the server cannot inspect individual updates; per-client TDAW does not fit unchanged.

### BREA — Byzantine-Resilient Secure Federated Learning

- Link: https://arxiv.org/abs/2007.11115
- Core idea: combine secure aggregation with verifiable/outlier-resistant computation.
- Relevance: an example of the cryptographic complexity required to obtain both update privacy and robustness.

### RoFL — Robustness of Secure Federated Learning

- Link: https://www.usenix.org/conference/usenixsecurity22/presentation/burkhart
- Core idea: enforce constraints on encrypted client updates, using cryptographic proofs/secure protocols.
- Relevance: demonstrates that secure robustness needs protocol-level design rather than a normal server callback.

### SLVR — Securely Leveraging Client Validation

- Link: https://arxiv.org/abs/2502.08968
- Core idea: secure multi-party computation for validation-based robust FL without exposing updates.
- Relevance: a modern pointer for future work; likely beyond workshop implementation scope.

## Privacy warning for visible updates

- Reconstructing Training Data from Model Gradient, Provably: https://proceedings.mlr.press/v206/wang23g.html
- Cocktail Party Attack: https://proceedings.mlr.press/v202/kariyappa23a.html

These papers support a precise limitation: sharing updates rather than raw data is not, by itself, a privacy guarantee.

## Suggested reading order

1. FLTrust.
2. SignGuard.
3. FLDetector.
4. Spatial-temporal analysis.
5. FedVal or Zeno++.
6. GAS and LEGATO.
7. FoolsGold.
8. Flower SecAgg+ docs.
9. One secure robustness paper such as BREA/RoFL/SLVR.

## Novelty assessment to use in the report

A careful wording is:

> We study a lightweight combination of interpretable update fingerprints, robust round normalization, and an asymmetric temporal-difference trust rule. Individual ingredients have strong precedents; our workshop contribution is the integrated design, Rust implementation, controlled ablations, and systems/robustness trade-off evaluation in a Flower-compatible prototype.

Do not claim that history-aware Byzantine detection, gradient fingerprints, adaptive weighting, or server validation are individually new.
