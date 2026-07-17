# ADR-0002: Rust algorithm core with Python training adapter

- Status: Accepted
- Date: 2026-07-17

## Context

The team wants Rust for custom algorithms but PyTorch and Flower are Python-first. Reimplementing training/runtime infrastructure in Rust would dominate the workshop schedule.

## Decision

Implement fingerprints, robust statistics, temporal state, weighting, clipping, and aggregation in a pure Rust crate. Expose a thin PyO3/maturin adapter to Python. Keep PyTorch/Flower orchestration in Python.

## Consequences

- Algorithm behavior has one authoritative implementation.
- Rust can be unit tested and benchmarked independently.
- Tensor conversion overhead must be measured separately.
- The Python bridge must remain policy-free.
