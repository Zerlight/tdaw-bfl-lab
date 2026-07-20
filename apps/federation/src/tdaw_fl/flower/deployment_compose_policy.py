"""Validate resolved Compose policy for an authenticated Flower federation."""

from __future__ import annotations

from typing import cast

NUM_PARTITIONS = 10
SUPERLINK_IMAGE = "tdaw/flower-superlink:1.32.1"
SUPERNODE_IMAGE = "tdaw/flower-supernode:1.32.1"
SERVER_SUPEREXEC_SERVICE = "superexec-serverapp"
SERVER_SUPEREXEC_IMAGE = "tdaw/flower-superexec-server:1.32.1"
CLIENT_SUPEREXEC_IMAGE = "tdaw/flower-superexec-client:1.32.1"


class DeploymentReadinessError(ValueError):
    """Raised when deployment inputs do not describe one ready federation."""


def validate_compose(value: dict[str, object], isolation: str) -> None:
    services = _object(value.get("services"), "compose.services")
    expected_services = {"superlink"} | {
        f"supernode-{index:02d}" for index in range(NUM_PARTITIONS)
    }
    if isolation == "process":
        expected_services |= {SERVER_SUPEREXEC_SERVICE} | {
            f"superexec-clientapp-{index:02d}" for index in range(NUM_PARTITIONS)
        }
    if set(services) != expected_services:
        raise DeploymentReadinessError(
            f"resolved Compose services must be exactly {sorted(expected_services)}"
        )

    typed_services = {
        name: _object(service, f"compose.services.{name}") for name, service in services.items()
    }
    _require_image(typed_services["superlink"], "superlink", SUPERLINK_IMAGE)
    for index in range(NUM_PARTITIONS):
        service_name = f"supernode-{index:02d}"
        _require_image(typed_services[service_name], service_name, SUPERNODE_IMAGE)
    if isolation == "subprocess":
        _validate_subprocess_compose(typed_services)
    else:
        _validate_process_compose(typed_services)


def _validate_subprocess_compose(typed_services: dict[str, dict[str, object]]) -> None:
    superlink = typed_services["superlink"]
    _require_exact_arguments(
        superlink,
        "superlink",
        {
            "--isolation=subprocess",
            "--database=/app/state/state.db",
            "--disable-runtime-dependency-installation",
            "--health-server-address=0.0.0.0:8080",
            "--ssl-ca-certfile=/run/secrets/flower-ca",
            "--ssl-certfile=/run/secrets/flower-server-cert",
            "--ssl-keyfile=/run/secrets/flower-server-key",
            "--enable-supernode-auth",
        },
    )
    _require_exact_secrets(
        superlink,
        "superlink",
        {
            ("flower-ca", "/run/secrets/flower-ca"),
            ("flower-server-cert", "/run/secrets/flower-server-cert"),
            ("flower-server-key", "/run/secrets/flower-server-key"),
        },
    )
    superlink_environment = _string_mapping(
        superlink.get("environment"), "compose.services.superlink.environment"
    )
    if superlink_environment.get("TDAW_FLOWER_RUN_REGISTRY") != "/app/run-registry":
        raise DeploymentReadinessError(
            "SuperLink must expose the server-only run registry at /app/run-registry"
        )
    _reject_forbidden_environment("superlink", superlink_environment)

    superlink_volumes = _volumes_by_target(superlink, "superlink")
    _reject_docker_socket_volumes("superlink", superlink_volumes)
    _require_server_mount(superlink_volumes, "/app/artifacts", read_only=False)
    _require_server_mount(superlink_volumes, "/app/run-registry", read_only=True)

    for index in range(NUM_PARTITIONS):
        service_name = f"supernode-{index:02d}"
        service = typed_services[service_name]
        _require_exact_arguments(
            service,
            service_name,
            {
                "--superlink=superlink:9092",
                f"--node-config=partition-id={index} num-partitions={NUM_PARTITIONS}",
                "--isolation=subprocess",
                "--health-server-address=0.0.0.0:8080",
                "--root-certificates=/run/secrets/flower-ca",
                f"--auth-supernode-private-key=/run/secrets/{service_name}-key",
            },
        )
        _require_exact_secrets(
            service,
            service_name,
            {
                ("flower-ca", "/run/secrets/flower-ca"),
                (f"{service_name}-key", f"/run/secrets/{service_name}-key"),
            },
        )
        environment = _string_mapping(
            service.get("environment"), f"compose.services.{service_name}.environment"
        )
        _reject_forbidden_environment(service_name, environment)
        _reject_server_resource_environment(service_name, environment)

        volumes = _volumes_by_target(service, service_name)
        _reject_docker_socket_volumes(service_name, volumes)
        _require_only_mnist_mount(service_name, volumes)


def _validate_process_compose(typed_services: dict[str, dict[str, object]]) -> None:
    superlink = typed_services["superlink"]
    _require_exact_arguments(
        superlink,
        "superlink",
        {
            "--isolation=process",
            "--database=/app/state/state.db",
            "--disable-runtime-dependency-installation",
            "--serverappio-api-address=0.0.0.0:9091",
            "--health-server-address=0.0.0.0:8080",
            "--ssl-ca-certfile=/run/secrets/flower-ca",
            "--ssl-certfile=/run/secrets/flower-server-cert",
            "--ssl-keyfile=/run/secrets/flower-server-key",
            "--enable-supernode-auth",
            "--appio-ssl-ca-certfile=/run/secrets/flower-ca",
            "--appio-ssl-certfile=/run/secrets/flower-server-cert",
            "--appio-ssl-keyfile=/run/secrets/flower-server-key",
            "--superexec-auth-secret-file=/run/secrets/server-superexec-auth",
        },
    )
    _require_exact_secrets(
        superlink,
        "superlink",
        {
            ("flower-ca", "/run/secrets/flower-ca"),
            ("flower-server-cert", "/run/secrets/flower-server-cert"),
            ("flower-server-key", "/run/secrets/flower-server-key"),
            ("server-superexec-auth", "/run/secrets/server-superexec-auth"),
        },
    )
    superlink_environment = _string_mapping(
        superlink.get("environment"), "compose.services.superlink.environment"
    )
    _reject_forbidden_environment("superlink", superlink_environment)
    _reject_server_resource_environment("superlink", superlink_environment)
    superlink_volumes = _volumes_by_target(superlink, "superlink")
    _reject_docker_socket_volumes("superlink", superlink_volumes)
    if set(superlink_volumes) != {"/app/state"}:
        raise DeploymentReadinessError("process-mode SuperLink must mount only Flower state")
    state = superlink_volumes["/app/state"]
    if state.get("type") != "volume" or state.get("source") != "superlink-state":
        raise DeploymentReadinessError(
            "process-mode SuperLink state must use the superlink-state volume"
        )

    server_superexec = typed_services[SERVER_SUPEREXEC_SERVICE]
    _require_image(server_superexec, SERVER_SUPEREXEC_SERVICE, SERVER_SUPEREXEC_IMAGE)
    _require_exact_arguments(
        server_superexec,
        SERVER_SUPEREXEC_SERVICE,
        {
            "--plugin-type=serverapp",
            "--appio-api-address=superlink:9091",
            "--root-certificates=/run/secrets/flower-ca",
            "--superexec-auth-secret-file=/run/secrets/server-superexec-auth",
            "--health-server-address=0.0.0.0:8080",
        },
    )
    _require_exact_secrets(
        server_superexec,
        SERVER_SUPEREXEC_SERVICE,
        {
            ("flower-ca", "/run/secrets/flower-ca"),
            ("server-superexec-auth", "/run/secrets/server-superexec-auth"),
        },
    )
    _require_healthy_dependency(server_superexec, SERVER_SUPEREXEC_SERVICE, "superlink")
    server_environment = _string_mapping(
        server_superexec.get("environment"),
        f"compose.services.{SERVER_SUPEREXEC_SERVICE}.environment",
    )
    if server_environment.get("TDAW_FLOWER_RUN_REGISTRY") != "/app/run-registry":
        raise DeploymentReadinessError(
            "server SuperExec must expose the run registry at /app/run-registry"
        )
    _reject_forbidden_environment(SERVER_SUPEREXEC_SERVICE, server_environment)
    server_volumes = _volumes_by_target(server_superexec, SERVER_SUPEREXEC_SERVICE)
    _reject_docker_socket_volumes(SERVER_SUPEREXEC_SERVICE, server_volumes)
    if set(server_volumes) != {
        "/app/artifacts",
        "/app/run-registry",
        "/app/.data/mnist",
    }:
        raise DeploymentReadinessError(
            "server SuperExec must mount only artifacts, run registry, and MNIST"
        )
    _require_server_mount(
        server_volumes,
        "/app/artifacts",
        read_only=False,
        service_name=SERVER_SUPEREXEC_SERVICE,
    )
    _require_server_mount(
        server_volumes,
        "/app/run-registry",
        read_only=True,
        service_name=SERVER_SUPEREXEC_SERVICE,
    )
    _require_read_only_mnist_mount(SERVER_SUPEREXEC_SERVICE, server_volumes)

    for index in range(NUM_PARTITIONS):
        supernode_name = f"supernode-{index:02d}"
        supernode = typed_services[supernode_name]
        _require_exact_arguments(
            supernode,
            supernode_name,
            {
                "--superlink=superlink:9092",
                f"--node-config=partition-id={index} num-partitions={NUM_PARTITIONS}",
                "--isolation=process",
                "--clientappio-api-address=0.0.0.0:9094",
                "--health-server-address=0.0.0.0:8080",
                "--root-certificates=/run/secrets/flower-ca",
                f"--auth-supernode-private-key=/run/secrets/{supernode_name}-key",
                "--appio-ssl-ca-certfile=/run/secrets/flower-ca",
                f"--appio-ssl-certfile=/run/secrets/{supernode_name}-appio-cert",
                f"--appio-ssl-keyfile=/run/secrets/{supernode_name}-appio-key",
                f"--superexec-auth-secret-file=/run/secrets/{supernode_name}-superexec-auth",
            },
        )
        _require_exact_secrets(
            supernode,
            supernode_name,
            {
                ("flower-ca", "/run/secrets/flower-ca"),
                (f"{supernode_name}-key", f"/run/secrets/{supernode_name}-key"),
                (
                    f"{supernode_name}-appio-cert",
                    f"/run/secrets/{supernode_name}-appio-cert",
                ),
                (
                    f"{supernode_name}-appio-key",
                    f"/run/secrets/{supernode_name}-appio-key",
                ),
                (
                    f"{supernode_name}-superexec-auth",
                    f"/run/secrets/{supernode_name}-superexec-auth",
                ),
            },
        )
        supernode_environment = _string_mapping(
            supernode.get("environment"),
            f"compose.services.{supernode_name}.environment",
        )
        _reject_forbidden_environment(supernode_name, supernode_environment)
        _reject_server_resource_environment(supernode_name, supernode_environment)
        supernode_volumes = _optional_volumes_by_target(supernode, supernode_name)
        _reject_docker_socket_volumes(supernode_name, supernode_volumes)
        if supernode_volumes:
            raise DeploymentReadinessError(
                f"{supernode_name} must not mount application data in process mode"
            )

        superexec_name = f"superexec-clientapp-{index:02d}"
        superexec = typed_services[superexec_name]
        _require_image(superexec, superexec_name, CLIENT_SUPEREXEC_IMAGE)
        _require_exact_arguments(
            superexec,
            superexec_name,
            {
                "--plugin-type=clientapp",
                f"--appio-api-address={supernode_name}:9094",
                "--root-certificates=/run/secrets/flower-ca",
                f"--superexec-auth-secret-file=/run/secrets/{supernode_name}-superexec-auth",
                "--health-server-address=0.0.0.0:8080",
            },
        )
        _require_exact_secrets(
            superexec,
            superexec_name,
            {
                ("flower-ca", "/run/secrets/flower-ca"),
                (
                    f"{supernode_name}-superexec-auth",
                    f"/run/secrets/{supernode_name}-superexec-auth",
                ),
            },
        )
        _require_healthy_dependency(superexec, superexec_name, supernode_name)
        superexec_environment = _string_mapping(
            superexec.get("environment"),
            f"compose.services.{superexec_name}.environment",
        )
        _reject_forbidden_environment(superexec_name, superexec_environment)
        _reject_server_resource_environment(superexec_name, superexec_environment)
        superexec_volumes = _volumes_by_target(superexec, superexec_name)
        _reject_docker_socket_volumes(superexec_name, superexec_volumes)
        _require_only_mnist_mount(superexec_name, superexec_volumes)


def _require_exact_arguments(
    service: dict[str, object], service_name: str, expected: set[str]
) -> None:
    raw_command = service.get("command")
    if not isinstance(raw_command, list) or not all(
        isinstance(argument, str) for argument in raw_command
    ):
        raise DeploymentReadinessError(f"{service_name} command must be an argument array")
    command = cast(list[str], raw_command)
    if len(command) != len(expected) or set(command) != expected or "--insecure" in command:
        raise DeploymentReadinessError(
            f"{service_name} command does not match the authenticated deployment profile"
        )


def _require_image(service: dict[str, object], service_name: str, expected: str) -> None:
    if service.get("image") != expected:
        raise DeploymentReadinessError(f"{service_name} must use pinned image {expected!r}")


def _require_healthy_dependency(
    service: dict[str, object], service_name: str, expected: str
) -> None:
    dependencies = _object(service.get("depends_on"), f"compose.services.{service_name}.depends_on")
    if set(dependencies) != {expected}:
        raise DeploymentReadinessError(f"{service_name} must depend only on healthy {expected}")
    dependency = _object(dependencies[expected], f"{service_name} dependency {expected}")
    if dependency.get("condition") != "service_healthy":
        raise DeploymentReadinessError(f"{service_name} must depend on healthy {expected}")


def _require_exact_secrets(
    service: dict[str, object], service_name: str, expected: set[tuple[str, str]]
) -> None:
    secrets = _object_list(service.get("secrets"), f"compose.services.{service_name}.secrets")
    actual = {
        (
            _string(secret.get("source"), f"{service_name} secret source"),
            _string(secret.get("target"), f"{service_name} secret target"),
        )
        for secret in secrets
    }
    if len(secrets) != len(expected) or actual != expected:
        raise DeploymentReadinessError(f"{service_name} secret bindings do not match policy")


def _volumes_by_target(
    service: dict[str, object], service_name: str
) -> dict[str, dict[str, object]]:
    volumes = _object_list(service.get("volumes"), f"compose.services.{service_name}.volumes")
    by_target: dict[str, dict[str, object]] = {}
    for volume in volumes:
        target = _string(volume.get("target"), f"{service_name} volume target")
        if target in by_target:
            raise DeploymentReadinessError(f"{service_name} contains duplicate volume targets")
        by_target[target] = volume
    return by_target


def _optional_volumes_by_target(
    service: dict[str, object], service_name: str
) -> dict[str, dict[str, object]]:
    if service.get("volumes") is None:
        return {}
    return _volumes_by_target(service, service_name)


def _require_server_mount(
    volumes: dict[str, dict[str, object]],
    target: str,
    *,
    read_only: bool,
    service_name: str = "SuperLink",
) -> None:
    volume = volumes.get(target)
    if volume is None or volume.get("type") != "bind":
        raise DeploymentReadinessError(f"{service_name} must bind-mount {target}")
    actual_read_only = volume.get("read_only") is True
    if actual_read_only is not read_only:
        mode = "read-only" if read_only else "writable"
        raise DeploymentReadinessError(f"{service_name} mount {target} must be {mode}")


def _require_only_mnist_mount(service_name: str, volumes: dict[str, dict[str, object]]) -> None:
    if set(volumes) != {"/app/.data/mnist"}:
        raise DeploymentReadinessError(f"{service_name} must mount only the read-only MNIST cache")
    _require_read_only_mnist_mount(service_name, volumes)


def _require_read_only_mnist_mount(
    service_name: str, volumes: dict[str, dict[str, object]]
) -> None:
    mnist = volumes["/app/.data/mnist"]
    if mnist.get("type") != "bind" or mnist.get("read_only") is not True:
        raise DeploymentReadinessError(f"{service_name} MNIST cache must be a read-only bind")
    source = mnist.get("source")
    if not isinstance(source, str) or any(
        fragment in source.lower() for fragment in ("run-registry", "artifacts", "docker.sock")
    ):
        raise DeploymentReadinessError(
            f"{service_name} volume source exposes a server-only resource"
        )


def _reject_server_resource_environment(service_name: str, environment: dict[str, str]) -> None:
    flattened = " ".join(f"{key}={entry}" for key, entry in environment.items()).lower()
    if any(fragment in flattened for fragment in ("run-registry", "/artifacts", "docker.sock")):
        raise DeploymentReadinessError(f"{service_name} environment exposes server-only resources")


def _reject_forbidden_environment(service_name: str, environment: dict[str, str]) -> None:
    for key, value in environment.items():
        normalized_key = key.upper()
        normalized_value = value.lower()
        if (
            normalized_key.startswith("PG")
            or normalized_key.startswith("SQLX_")
            or normalized_key == "DATABASE_URL"
            or "POSTGRES" in normalized_key
            or "postgres://" in normalized_value
            or "postgresql://" in normalized_value
        ):
            raise DeploymentReadinessError(
                f"{service_name} must not receive PostgreSQL credentials"
            )
        if normalized_key == "DOCKER_HOST" or "docker.sock" in normalized_value:
            raise DeploymentReadinessError(f"{service_name} must not receive Docker Engine access")


def _reject_docker_socket_volumes(service_name: str, volumes: dict[str, dict[str, object]]) -> None:
    for target, volume in volumes.items():
        source = volume.get("source")
        if "docker.sock" in target.lower() or (
            isinstance(source, str) and "docker.sock" in source.lower()
        ):
            raise DeploymentReadinessError(
                f"{service_name} must not mount the Docker Engine socket"
            )


def _object(value: object, label: str) -> dict[str, object]:
    if not isinstance(value, dict) or not all(isinstance(key, str) for key in value):
        raise DeploymentReadinessError(f"{label} must be a JSON object")
    return cast(dict[str, object], value)


def _object_list(value: object, label: str) -> list[dict[str, object]]:
    if not isinstance(value, list):
        raise DeploymentReadinessError(f"{label} must be a JSON array")
    return [_object(entry, f"{label}[{index}]") for index, entry in enumerate(value)]


def _string_mapping(value: object, label: str) -> dict[str, str]:
    mapping = _object(value, label)
    if not all(isinstance(entry, str) for entry in mapping.values()):
        raise DeploymentReadinessError(f"{label} values must be strings")
    return cast(dict[str, str], mapping)


def _string(value: object, label: str) -> str:
    if not isinstance(value, str) or not value:
        raise DeploymentReadinessError(f"{label} must be a non-empty string")
    return value
