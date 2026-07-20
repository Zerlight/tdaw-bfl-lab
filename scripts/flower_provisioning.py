"""Credential and local CLI-home provisioning for authenticated Flower runs."""

from __future__ import annotations

import hashlib
import json
import os
import secrets
import shlex
import shutil
import subprocess
import tempfile
from collections.abc import Sequence
from pathlib import Path

SCHEMA_VERSION = "1.0.0"
FLOWER_VERSION = "1.32.1"
TOPOLOGY_MANIFEST = "deploy/flower/topology.json"
PROCESS_TOPOLOGY_MANIFEST = "deploy/flower/topology.process.json"
NODE_COUNT = 10

NODE_NAMES = tuple(f"supernode-{index:02d}" for index in range(NODE_COUNT))
SUPEREXEC_SECRET_NAMES = ("server-superexec-auth",) + tuple(
    f"{node}-superexec-auth" for node in NODE_NAMES
)


class ProvisioningError(RuntimeError):
    """Raised when local Flower provisioning input or output is invalid."""


def credential_filenames() -> tuple[str, ...]:
    """Return every generated credential filename."""
    names = ["ca.crt", "ca.key", "server.pem", "server.key"]
    for node in NODE_NAMES:
        names.extend(
            (
                node,
                f"{node}.pub",
                f"{node}-appio.pem",
                f"{node}-appio.key",
            )
        )
    names.extend(SUPEREXEC_SECRET_NAMES)
    return tuple(names)


def ensure_outputs_available(paths: Sequence[Path], *, force: bool) -> None:
    """Reject existing outputs unless destructive replacement was requested."""
    existing = sorted(str(path) for path in paths if path.exists())
    if existing and not force:
        joined = "\n  ".join(existing)
        raise ProvisioningError(
            "refusing to overwrite existing provisioning outputs; "
            f"rerun with --force only if replacement is intended:\n  {joined}"
        )


def ensure_identity_rotation_safe(
    repo_root: Path, *, force: bool, identity_state_reset: bool
) -> None:
    """Require an explicit, coordinated identity reset before key rotation."""
    if not force:
        if identity_state_reset:
            raise ProvisioningError(
                "--confirm-identity-state-reset is valid only together with --force"
            )
        return
    if not identity_state_reset:
        raise ProvisioningError(
            "credential rotation also invalidates registered SuperNode identities; first stop "
            "the federation, archive and remove .data/flower/registrations plus both transport "
            "maps, remove the tdaw-flower-visible_superlink-state Docker volume, then rerun "
            "with --force --confirm-identity-state-reset"
        )

    flower_data = repo_root.resolve() / ".data/flower"
    registration_dir = flower_data / "registrations"
    identity_artifacts = [
        flower_data / "transport-node-map.json",
        flower_data / "transport-node-map.process.json",
        *sorted(registration_dir.glob("*.json")),
    ]
    existing = [path for path in identity_artifacts if path.exists()]
    if existing:
        joined = "\n  ".join(str(path) for path in existing)
        raise ProvisioningError(
            "credential rotation requires the old registration/map artifacts to be archived "
            f"and removed after the SuperLink identity volume is reset:\n  {joined}"
        )


def render_flower_config(ca_certificate: Path) -> str:
    """Render the isolated Flower CLI connection configuration."""
    absolute_ca = ca_certificate.resolve()
    return (
        "[superlink]\n"
        'default = "tdaw-local"\n\n'
        "[superlink.tdaw-local]\n"
        'address = "127.0.0.1:9093"\n'
        f"root-certificates = {json.dumps(str(absolute_ca))}\n"
    )


def prepare_local_environment(
    repo_root: Path, *, force: bool, identity_state_reset: bool = False
) -> dict[str, object]:
    """Generate local credentials and an isolated Flower CLI home."""
    repo_root = repo_root.resolve()
    ensure_identity_rotation_safe(
        repo_root, force=force, identity_state_reset=identity_state_reset
    )
    secrets_dir = repo_root / "deploy/flower/secrets"
    flwr_home = repo_root / ".data/flower/flwr-home"
    config_path = flwr_home / "config.toml"
    credential_paths = [secrets_dir / name for name in credential_filenames()]
    ensure_outputs_available([*credential_paths, config_path], force=force)

    openssl = _required_executable("openssl")
    ssh_keygen = _required_executable("ssh-keygen")
    secrets_dir.mkdir(parents=True, exist_ok=True)
    flwr_home.mkdir(parents=True, exist_ok=True)
    flwr_home.chmod(0o700)

    with tempfile.TemporaryDirectory(
        prefix=".provision-", dir=secrets_dir
    ) as temporary:
        staging = Path(temporary)
        _generate_ca(openssl, staging)
        _generate_tls_certificate(
            openssl,
            staging,
            basename="server",
            common_name="superlink",
            subject_alt_names=("DNS:superlink", "IP:127.0.0.1"),
            serial=1000,
        )
        for index, node in enumerate(NODE_NAMES, start=1):
            _generate_tls_certificate(
                openssl,
                staging,
                basename=f"{node}-appio",
                common_name=node,
                subject_alt_names=(f"DNS:{node}",),
                serial=1000 + index,
            )
            _run(
                [
                    ssh_keygen,
                    "-q",
                    "-t",
                    "ecdsa",
                    "-b",
                    "384",
                    "-N",
                    "",
                    "-C",
                    f"tdaw-{node}-local",
                    "-f",
                    str(staging / node),
                ]
            )

        generated_secrets = [secrets.token_bytes(32) for _ in SUPEREXEC_SECRET_NAMES]
        if len(set(generated_secrets)) != len(SUPEREXEC_SECRET_NAMES):
            raise ProvisioningError(
                "generated SuperExec authentication secrets are not unique"
            )
        for name, value in zip(SUPEREXEC_SECRET_NAMES, generated_secrets, strict=True):
            (staging / name).write_bytes(value)

        _validate_staged_credentials(staging)
        _publish_credentials(staging, secrets_dir)

    _write_text_atomic(
        config_path, render_flower_config(secrets_dir / "ca.crt"), force=force
    )

    public_key_hashes = {
        node: hashlib.sha256((secrets_dir / f"{node}.pub").read_bytes()).hexdigest()
        for node in NODE_NAMES
    }
    return {
        "schema_version": SCHEMA_VERSION,
        "secrets_dir": str(secrets_dir),
        "flwr_home": str(flwr_home),
        "config_path": str(config_path),
        "ca_certificate_sha256": _file_sha256(secrets_dir / "ca.crt"),
        "server_certificate_sha256": _file_sha256(secrets_dir / "server.pem"),
        "appio_certificate_sha256": {
            node: _file_sha256(secrets_dir / f"{node}-appio.pem") for node in NODE_NAMES
        },
        "auth_public_key_sha256": public_key_hashes,
        "next_commands": _registration_commands(repo_root, flwr_home),
    }


def _generate_ca(openssl: str, staging: Path) -> None:
    _generate_ec_key(openssl, staging / "ca.key")
    _run(
        [
            openssl,
            "req",
            "-x509",
            "-new",
            "-sha384",
            "-key",
            str(staging / "ca.key"),
            "-days",
            "3650",
            "-out",
            str(staging / "ca.crt"),
            "-subj",
            "/CN=TDAW Local Flower CA",
            "-addext",
            "basicConstraints=critical,CA:TRUE",
            "-addext",
            "keyUsage=critical,keyCertSign,cRLSign",
            "-addext",
            "subjectKeyIdentifier=hash",
        ]
    )


def _generate_tls_certificate(
    openssl: str,
    staging: Path,
    *,
    basename: str,
    common_name: str,
    subject_alt_names: Sequence[str],
    serial: int,
) -> None:
    key_path = staging / f"{basename}.key"
    certificate_path = staging / f"{basename}.pem"
    request_path = staging / f"{basename}.csr"
    extensions_path = staging / f"{basename}.extensions.cnf"
    _generate_ec_key(openssl, key_path)
    _run(
        [
            openssl,
            "req",
            "-new",
            "-sha384",
            "-key",
            str(key_path),
            "-out",
            str(request_path),
            "-subj",
            f"/CN={common_name}",
        ]
    )
    extensions_path.write_text(
        "[server_cert]\n"
        "basicConstraints=critical,CA:FALSE\n"
        "keyUsage=critical,digitalSignature,keyAgreement\n"
        "extendedKeyUsage=serverAuth\n"
        "subjectKeyIdentifier=hash\n"
        "authorityKeyIdentifier=keyid:always\n"
        f"subjectAltName={','.join(subject_alt_names)}\n",
        encoding="utf-8",
    )
    _run(
        [
            openssl,
            "x509",
            "-req",
            "-sha384",
            "-in",
            str(request_path),
            "-CA",
            str(staging / "ca.crt"),
            "-CAkey",
            str(staging / "ca.key"),
            "-set_serial",
            str(serial),
            "-days",
            "825",
            "-extensions",
            "server_cert",
            "-extfile",
            str(extensions_path),
            "-out",
            str(certificate_path),
        ]
    )


def _generate_ec_key(openssl: str, output_path: Path) -> None:
    _run(
        [
            openssl,
            "genpkey",
            "-algorithm",
            "EC",
            "-pkeyopt",
            "ec_paramgen_curve:P-384",
            "-out",
            str(output_path),
        ]
    )


def _validate_staged_credentials(staging: Path) -> None:
    missing = [
        name for name in credential_filenames() if not (staging / name).is_file()
    ]
    empty = [
        name
        for name in credential_filenames()
        if (staging / name).is_file() and (staging / name).stat().st_size == 0
    ]
    if missing or empty:
        raise ProvisioningError(
            f"credential generation was incomplete: missing={missing}, empty={empty}"
        )
    public_keys = [(staging / f"{node}.pub").read_bytes() for node in NODE_NAMES]
    if len(set(public_keys)) != NODE_COUNT:
        raise ProvisioningError("generated SuperNode public keys are not unique")
    hmac_secrets = [(staging / name).read_bytes() for name in SUPEREXEC_SECRET_NAMES]
    if len(set(hmac_secrets)) != len(SUPEREXEC_SECRET_NAMES):
        raise ProvisioningError(
            "generated SuperExec authentication secrets are not unique"
        )


def _publish_credentials(staging: Path, secrets_dir: Path) -> None:
    public_suffixes = (".crt", ".pem", ".pub")
    for name in credential_filenames():
        destination = secrets_dir / name
        os.replace(staging / name, destination)
        destination.chmod(0o644 if name.endswith(public_suffixes) else 0o600)


def _required_executable(name: str) -> str:
    executable = shutil.which(name)
    if executable is None:
        raise ProvisioningError(
            f"required executable is not installed or not on PATH: {name}"
        )
    return executable


def _run(command: Sequence[str]) -> None:
    result = subprocess.run(command, check=False, capture_output=True, text=True)
    if result.returncode != 0:
        detail = (
            result.stderr.strip() or result.stdout.strip() or "no diagnostic output"
        )
        raise ProvisioningError(f"command failed ({shlex.join(command)}): {detail}")


def _write_text_atomic(path: Path, content: str, *, force: bool) -> None:
    ensure_outputs_available([path], force=force)
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary_name = tempfile.mkstemp(
        prefix=f".{path.name}.", dir=path.parent
    )
    temporary_path = Path(temporary_name)
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as file:
            file.write(content)
            file.flush()
            os.fsync(file.fileno())
        os.replace(temporary_path, path)
        path.chmod(0o600)
    finally:
        temporary_path.unlink(missing_ok=True)


def _file_sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def _registration_commands(repo_root: Path, flwr_home: Path) -> list[str]:
    quote = shlex.quote
    registrations = repo_root / ".data/flower/registrations"
    project = repo_root / "apps/federation"
    compose_files = (
        f"-f {quote(str(repo_root / 'deploy/flower/compose.yaml'))} "
        f"-f {quote(str(repo_root / 'deploy/flower/compose.auth.yaml'))}"
    )
    commands = [
        f"cd {quote(str(repo_root))}",
        f"export FLWR_HOME={quote(str(flwr_home))}",
        'export TDAW_GIT_COMMIT="$(git rev-parse HEAD)"',
        'if test -z "$(git status --porcelain)"; then export TDAW_GIT_DIRTY=false; '
        "else export TDAW_GIT_DIRTY=true; fi",
        f"docker compose {compose_files} up --build --detach --wait "
        "--wait-timeout 300 superlink",
        f"mkdir -p {quote(str(registrations))}",
    ]
    for index, node in enumerate(NODE_NAMES):
        public_key = repo_root / f"deploy/flower/secrets/{node}.pub"
        response = registrations / f"client-{index:02d}.json"
        commands.append(
            f"uv run --project {quote(str(project))} --locked flwr supernode register "
            f"{quote(str(public_key))} tdaw-local --format json > {quote(str(response))}"
        )
    commands.append("mise run flower-materialize-map")
    return commands
