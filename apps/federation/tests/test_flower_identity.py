from __future__ import annotations

import pytest

from tdaw_fl.flower.identity import (
    IdentityResolutionError,
    ManifestClientIdentity,
    RunIdentityResolver,
)


def _identity(node_id: int, partition_id: int) -> ManifestClientIdentity:
    return ManifestClientIdentity(
        observed_node_id=node_id,
        partition_id=partition_id,
        client_id=f"client-{partition_id:02d}",
    )


def test_resolves_manifest_identity_and_preserves_reply_order() -> None:
    resolver = RunIdentityResolver([_identity(91, 1), _identity(37, 0)])

    assert resolver.observed_node_ids == (37, 91)
    assert resolver.resolve(91) == _identity(91, 1)
    assert resolver.resolve_round([91, 37]) == [_identity(91, 1), _identity(37, 0)]


def test_unknown_node_fails_closed() -> None:
    resolver = RunIdentityResolver([_identity(37, 0)])

    with pytest.raises(IdentityResolutionError, match="unknown observed Flower node ID: 91"):
        resolver.resolve(91)


def test_duplicate_round_reply_is_rejected() -> None:
    resolver = RunIdentityResolver([_identity(37, 0)])

    with pytest.raises(
        IdentityResolutionError,
        match="duplicate reply from observed Flower node ID: 37",
    ):
        resolver.resolve_round([37, 37])


@pytest.mark.parametrize(
    ("identities", "message"),
    [
        ([_identity(37, 0), _identity(37, 1)], "duplicate observed node ID"),
        ([_identity(37, 0), _identity(91, 0)], "partition 0 is remapped"),
        (
            [
                _identity(37, 0),
                ManifestClientIdentity(91, 1, "client-00"),
            ],
            "partition 1 must map to manifest client",
        ),
    ],
)
def test_invalid_or_remapped_manifest_identity_is_rejected(
    identities: list[ManifestClientIdentity], message: str
) -> None:
    with pytest.raises(IdentityResolutionError, match=message):
        RunIdentityResolver(identities)
