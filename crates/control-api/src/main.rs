use std::env;
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use control_api::api::{ControlPlane, ControlPlaneSettings, build_router};
use control_api::execution::{FlowerCliClient, FlowerCliProgram, LocalRunnerProgram};
use control_api::registration::{
    FlowerIsolationMode, FlowerRegistrationSettings, FlowerRegistrationWriter,
};
use control_api::store::PostgresStore;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("control_api=info,tower_http=info")),
        )
        .init();

    let repository_root = absolute_path(env_path("TDAW_REPO_ROOT", "."))?;
    let data_root = absolute_path(env_path("TDAW_DATA_DIR", ".data"))?;
    let database_url = env::var("TDAW_DATABASE_URL")
        .or_else(|_| env::var("DATABASE_URL"))
        .map_err(
            |_| "TDAW_DATABASE_URL must contain the control API's PostgreSQL connection string",
        )?;
    let store = PostgresStore::connect(&database_url, 5).await?;

    let local_runner_path = env_path(
        "TDAW_LOCAL_RUNNER",
        repository_root.join("apps/federation/.venv/bin/tdaw-local"),
    );
    let event_schema = repository_root.join("schemas/event.schema.json");
    let local_runner = LocalRunnerProgram::new(
        local_runner_path.into_os_string(),
        [
            OsString::from("--event-schema"),
            event_schema.into_os_string(),
        ],
    )?
    .with_working_directory(&repository_root);

    let flwr_executable = env_path(
        "TDAW_FLWR_EXECUTABLE",
        repository_root.join("apps/federation/.venv/bin/flwr"),
    );
    let flwr_home = env::var_os("TDAW_FLWR_HOME")
        .or_else(|| env::var_os("FLWR_HOME"))
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".flwr")))
        .ok_or("TDAW_FLWR_HOME or HOME must identify the Flower CLI configuration directory")?;
    let flower_program = FlowerCliProgram::new(
        flwr_executable.into_os_string(),
        repository_root.join("apps/federation"),
        env::var_os("TDAW_FLOWER_SUPERLINK").unwrap_or_else(|| OsString::from("tdaw-local")),
        absolute_path(flwr_home)?,
    )?;
    let flower = Arc::new(FlowerCliClient::new(
        flower_program,
        Duration::from_secs(120),
    ));

    let registry_directory = data_root.join("flower/run-registry");
    std::fs::create_dir_all(&registry_directory)?;
    let flower_isolation_mode = env::var("TDAW_FLOWER_ISOLATION_MODE")
        .unwrap_or_else(|_| "subprocess".to_owned())
        .parse::<FlowerIsolationMode>()?;
    let registration = FlowerRegistrationWriter::new(FlowerRegistrationSettings {
        registry_directory,
        transport_map_path: absolute_path(env_path(
            "TDAW_FLOWER_TRANSPORT_MAP",
            data_root
                .join("flower")
                .join(flower_isolation_mode.transport_map_file_name()),
        ))?,
        deployment_evidence_path: absolute_path(env_path(
            "TDAW_FLOWER_DEPLOYMENT_EVIDENCE",
            data_root
                .join("flower")
                .join(flower_isolation_mode.deployment_evidence_file_name()),
        ))?,
        container_artifact_root: PathBuf::from("/app/artifacts"),
        flower_version: "1.32.1".to_owned(),
        isolation_mode: flower_isolation_mode,
    })?;
    let flower_control_directory = data_root.join("flower/control");

    let control = ControlPlane::new(
        store,
        ControlPlaneSettings {
            data_root,
            local_runner,
            flower_control_directory,
            stop_timeout: Duration::from_secs(10),
            reconciliation_interval: Duration::from_secs(2),
            update_poll_interval: Duration::from_millis(500),
            max_update_streams: 32,
        },
        flower,
        registration,
    )?;
    control.initialize_store().await?;
    control.reconcile_startup().await?;
    let reconciler = control.spawn_reconciler();
    let app = build_router(control.clone());

    let address: SocketAddr = env::var("TDAW_API_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8787".to_owned())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    info!(%address, "TDAW control API listening");
    let server_result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await;
    control.drain_pending_lifecycle_work().await;
    reconciler.abort();
    server_result?;
    Ok(())
}

fn env_path(key: &str, default: impl AsRef<Path>) -> PathBuf {
    env::var_os(key)
        .map(PathBuf::from)
        .unwrap_or_else(|| default.as_ref().to_owned())
}

fn absolute_path(path: PathBuf) -> Result<PathBuf, std::io::Error> {
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(env::current_dir()?.join(path))
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl-C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}
