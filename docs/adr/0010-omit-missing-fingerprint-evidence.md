# ADR-0010: Omit missing optional evidence from temporal drift

- Status: Accepted
- Date: 2026-07-17

## Context

Direction, sign-agreement, and validation-loss fingerprint components are optional. They can be absent during bootstrap or in an ablation. Treating absence as the numeric value zero creates drift when a reference or validation signal first becomes available, even if the client update itself is unchanged.

## Decision

Always compare the log norm, mean absolute value, and maximum absolute value when computing temporal fingerprint drift. Compare each optional direction, sign-agreement, or validation component only when it is present in both the current and previous fingerprints. Do not substitute a numeric value for missing evidence.

## Consequences

- Bootstrap and feature availability changes do not manufacture anomaly evidence.
- Ablations that omit a feature remain isolated from that feature's temporal contribution.
- Historical runs produced by the previous missing-as-zero behavior can have different drift and trust trajectories.
- The event and configuration schemas do not change.
