"""Manifest-backed Flower transport identity resolution."""

from __future__ import annotations

from collections.abc import Iterable
from dataclasses import dataclass


class IdentityResolutionError(ValueError):
    """Raised when a Flower node cannot be bound to one manifest client."""


@dataclass(frozen=True)
class ManifestClientIdentity:
    """One run-scoped binding from an observed node to a logical client."""

    observed_node_id: int
    partition_id: int
    client_id: str


class RunIdentityResolver:
    """Resolve server-observed Flower node IDs through an immutable run manifest."""

    def __init__(self, identities: Iterable[ManifestClientIdentity]) -> None:
        by_node: dict[int, ManifestClientIdentity] = {}
        by_partition: dict[int, int] = {}
        by_client: dict[str, int] = {}

        for identity in identities:
            _validate_identity(identity)
            if identity.observed_node_id in by_node:
                raise IdentityResolutionError(
                    f"duplicate observed node ID in identity manifest: {identity.observed_node_id}"
                )
            if identity.partition_id in by_partition:
                previous_node = by_partition[identity.partition_id]
                raise IdentityResolutionError(
                    f"partition {identity.partition_id} is remapped from observed node "
                    f"{previous_node} to {identity.observed_node_id}"
                )
            if identity.client_id in by_client:
                previous_node = by_client[identity.client_id]
                raise IdentityResolutionError(
                    f"client {identity.client_id!r} is remapped from observed node "
                    f"{previous_node} to {identity.observed_node_id}"
                )

            by_node[identity.observed_node_id] = identity
            by_partition[identity.partition_id] = identity.observed_node_id
            by_client[identity.client_id] = identity.observed_node_id

        if not by_node:
            raise IdentityResolutionError("identity manifest must contain at least one node")

        self._by_node = by_node

    @property
    def observed_node_ids(self) -> tuple[int, ...]:
        """Return every observed node ID declared by the run manifest."""
        return tuple(sorted(self._by_node))

    def resolve(self, observed_node_id: int) -> ManifestClientIdentity:
        """Resolve one server-observed node ID or fail closed."""
        _validate_observed_node_id(observed_node_id)
        try:
            return self._by_node[observed_node_id]
        except KeyError as error:
            raise IdentityResolutionError(
                f"unknown observed Flower node ID: {observed_node_id}"
            ) from error

    def resolve_round(self, observed_node_ids: Iterable[int]) -> list[ManifestClientIdentity]:
        """Resolve one round while rejecting duplicate transport identities."""
        resolved: list[ManifestClientIdentity] = []
        seen: set[int] = set()
        for observed_node_id in observed_node_ids:
            if observed_node_id in seen:
                raise IdentityResolutionError(
                    f"duplicate reply from observed Flower node ID: {observed_node_id}"
                )
            seen.add(observed_node_id)
            resolved.append(self.resolve(observed_node_id))
        return resolved


def _validate_identity(identity: ManifestClientIdentity) -> None:
    _validate_observed_node_id(identity.observed_node_id)
    if isinstance(identity.partition_id, bool) or not isinstance(identity.partition_id, int):
        raise IdentityResolutionError("partition ID must be an integer")
    if identity.partition_id < 0:
        raise IdentityResolutionError("partition ID must be non-negative")
    if not isinstance(identity.client_id, str) or not identity.client_id:
        raise IdentityResolutionError("client ID must be a non-empty string")

    expected_client_id = f"client-{identity.partition_id:02d}"
    if identity.client_id != expected_client_id:
        raise IdentityResolutionError(
            f"partition {identity.partition_id} must map to manifest client "
            f"{expected_client_id!r}, got {identity.client_id!r}"
        )


def _validate_observed_node_id(observed_node_id: int) -> None:
    if isinstance(observed_node_id, bool) or not isinstance(observed_node_id, int):
        raise IdentityResolutionError("observed node ID must be an integer")
    if observed_node_id < 0:
        raise IdentityResolutionError("observed node ID must be non-negative")
