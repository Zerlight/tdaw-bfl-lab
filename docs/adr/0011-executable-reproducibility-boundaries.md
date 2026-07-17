# ADR-0011: enforce executable reproducibility boundaries

## Status

Accepted.

## Context

The local runner persisted resolved configuration and versioned events, but Python-owned
configuration typos could be dropped silently and the smoke task did not verify its completed
artifact set against the event schema. JSON serialization also allowed non-standard non-finite
numbers. These gaps could make an apparently completed run impossible to reproduce or consume
reliably.

## Decision

- Reject unknown Python-owned configuration keys and invalid scalar values at load time.
- Continue resolving TDAW defaults in Rust, but reject provided TDAW keys that the authoritative
  Rust resolver does not retain.
- Serialize artifacts and events as standards-compliant JSON with non-finite values rejected.
- Treat `jsonschema` as a direct federation dependency and validate every smoke event with Draft
  2020-12 format checking.
- Verify the six required successful-run artifacts and their run ID, configuration hash, partition
  hash, and malicious-client IDs after every committed smoke run.

## Consequences

Invalid or misspelled configurations now fail before training instead of silently using defaults.
The smoke command fails when its artifacts or events disagree with their contracts. Historical
artifacts remain readable because the event schema continues to accept both supported major
versions.
