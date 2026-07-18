# ADR-0012: license first-party repository content under MIT

- Status: Accepted
- Date: 2026-07-18

## Context

The repository had temporary dual-license metadata but no full license text. Flower FAB format 1 also requires the application metadata to reference a license file in the application root.

## Decision

License first-party source code and documentation under the MIT License. Keep the complete text in the repository root and an identical copy in `apps/federation` for Flower packaging. Third-party code and dependencies retain their own terms.

## Consequences

- Rust workspace metadata and the Flower application declare MIT consistently.
- Flower can package the application without weakening its FAB format.
- Redistributions must preserve the MIT notice and any applicable third-party notices.
