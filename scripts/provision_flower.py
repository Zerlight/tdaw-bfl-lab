#!/usr/bin/env python3
"""Provision local authenticated Flower credentials and identity maps."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

if __package__:
    from . import flower_identity_map, flower_provisioning
else:
    import flower_identity_map as _script_identity_map
    import flower_provisioning as _script_provisioning

    flower_identity_map = _script_identity_map
    flower_provisioning = _script_provisioning

REPO_ROOT = Path(__file__).resolve().parents[1]


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo-root", type=Path, default=REPO_ROOT)
    subparsers = parser.add_subparsers(dest="command", required=True)

    prepare = subparsers.add_parser(
        "prepare", help="generate local credentials and an isolated Flower CLI config"
    )
    prepare.add_argument("--force", action="store_true")
    prepare.add_argument(
        "--confirm-identity-state-reset",
        action="store_true",
        help="confirm the old registrations, maps, and SuperLink identity volume were reset",
    )

    materialize = subparsers.add_parser(
        "materialize-map",
        help="join registration JSON with topology and public-key hashes",
    )
    materialize.add_argument("--topology", type=Path)
    materialize.add_argument("--registrations", type=Path)
    materialize.add_argument("--public-keys", type=Path)
    materialize.add_argument("--output", type=Path)
    materialize.add_argument("--force", action="store_true")
    return parser


def main() -> int:
    """Run the provisioning CLI."""
    args = _parser().parse_args()
    try:
        if args.command == "prepare":
            result = flower_provisioning.prepare_local_environment(
                args.repo_root,
                force=args.force,
                identity_state_reset=args.confirm_identity_state_reset,
            )
        else:
            result = flower_identity_map.materialize_transport_map(
                args.repo_root,
                topology_path=args.topology,
                registration_dir=args.registrations,
                public_key_dir=args.public_keys,
                output_path=args.output,
                force=args.force,
            )
    except flower_provisioning.ProvisioningError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
