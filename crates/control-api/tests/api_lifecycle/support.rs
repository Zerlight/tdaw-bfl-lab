use std::error::Error;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use sysinfo::{Pid, System};
use tokio::time::timeout;
use tower::ServiceExt;
use uuid::Uuid;

const OPENAPI: &str = include_str!("../../../../schemas/openapi.yaml");

pub(super) fn config(mode: &str) -> Value {
    let mut config = json!({
        "run": {"name": "api integration", "seed": 7, "output_dir": ".data/runs"},
        "model": {"kind": "mlp_mnist", "hidden_dim": 8},
        "data": {
            "root": ".data/mnist",
            "num_clients": 2,
            "partition": "iid",
            "dirichlet_alpha": 1.0,
            "validation_size": 4,
            "min_client_samples": 1
        },
        "training": {
            "rounds": 1,
            "client_fraction": 1.0,
            "local_epochs": 1,
            "batch_size": 4,
            "learning_rate": 0.01
        },
        "aggregation": {
            "method": "fedavg",
            "trim_fraction": 0.2,
            "server_validation": false
        },
        "attack": {
            "kind": "none",
            "fraction": 0.0,
            "scale": 5.0,
            "gaussian_std": 1.0,
            "label_shift": 1,
            "start_round": 1,
            "period": 1,
            "active_rounds": 1
        },
        "execution": {
            "mode": mode,
            "device": "cpu",
            "allow_python_fallback": false,
            "emit_stdout_events": false
        }
    });
    if mode == "flower-secaggplus" {
        config["secaggplus"] = json!({
            "num_shares": 1.0,
            "reconstruction_threshold": 1.0,
            "max_weight": 1000.0,
            "clipping_range": 8.0,
            "quantization_range": 4194304,
            "modulus_range": 4294967296_u64,
            "timeout_seconds": 120.0
        });
    }
    config
}

pub(super) async fn call(
    router: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> Result<(StatusCode, Value), Box<dyn Error>> {
    let mut request = Request::builder().method(method).uri(uri);
    let payload = match body {
        Some(value) => {
            request = request.header("content-type", "application/json");
            Body::from(serde_json::to_vec(&value)?)
        }
        None => Body::empty(),
    };
    let response = router.clone().oneshot(request.body(payload)?).await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((status, serde_json::from_slice(&bytes)?))
}

pub(super) fn assert_openapi_schema(name: &str, instance: &Value) {
    let document: Value = serde_yml::from_str(OPENAPI).expect("OpenAPI YAML must parse");
    let pointer = format!("/components/schemas/{name}");
    let mut schema = document
        .pointer(&pointer)
        .unwrap_or_else(|| panic!("OpenAPI schema {name} must exist"))
        .clone();
    resolve_openapi_refs(&mut schema, &document);
    let validator =
        jsonschema::validator_for(&schema).expect("OpenAPI response schema must compile");
    if let Err(error) = validator.validate(instance) {
        panic!("response violates OpenAPI schema {name}: {error}; response={instance}");
    }
}

fn resolve_openapi_refs(value: &mut Value, document: &Value) {
    if let Some(reference) = value
        .as_object()
        .and_then(|object| object.get("$ref"))
        .and_then(Value::as_str)
    {
        let pointer = reference
            .strip_prefix('#')
            .unwrap_or_else(|| panic!("only local OpenAPI refs are supported: {reference}"));
        *value = document
            .pointer(pointer)
            .unwrap_or_else(|| panic!("OpenAPI ref must resolve: {reference}"))
            .clone();
        resolve_openapi_refs(value, document);
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                resolve_openapi_refs(item, document);
            }
        }
        Value::Object(object) => {
            for nested in object.values_mut() {
                resolve_openapi_refs(nested, document);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

pub(super) async fn create(router: &Router, mode: &str) -> Result<Uuid, Box<dyn Error>> {
    let (status, response) = call(
        router,
        Method::POST,
        "/api/v1/experiments",
        Some(json!({"name": format!("{mode} integration"), "config": config(mode)})),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED, "{response}");
    assert_openapi_schema("Experiment", &response);
    Ok(Uuid::parse_str(
        response["id"].as_str().expect("experiment id"),
    )?)
}

pub(super) fn process_start_time(pid: u32) -> u64 {
    System::new_all()
        .process(Pid::from_u32(pid))
        .expect("spawned test process")
        .start_time()
}

pub(super) async fn install_lifecycle_failure_trigger(
    pool: &PgPool,
    experiment_id: Uuid,
    reject_running: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query("CREATE SEQUENCE lifecycle_failure_attempts")
        .execute(pool)
        .await?;
    sqlx::query(
        "CREATE TABLE lifecycle_failure_config (\
         experiment_id UUID PRIMARY KEY, reject_running BOOLEAN NOT NULL)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO lifecycle_failure_config (experiment_id, reject_running) VALUES ($1, $2)",
    )
    .bind(experiment_id)
    .bind(reject_running)
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE FUNCTION reject_selected_lifecycle_writes() RETURNS trigger AS $$ \
         BEGIN \
           IF EXISTS (\
             SELECT 1 FROM lifecycle_failure_config \
             WHERE experiment_id = NEW.id \
             AND ((reject_running AND OLD.status = 'queued' AND NEW.status = 'running') \
               OR NEW.status IN ('completed', 'failed', 'stopped'))\
           ) THEN \
             PERFORM nextval('lifecycle_failure_attempts'); \
             RAISE EXCEPTION 'injected lifecycle persistence failure'; \
           END IF; \
           RETURN NEW; \
         END; \
         $$ LANGUAGE plpgsql",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TRIGGER reject_selected_lifecycle_writes \
         BEFORE UPDATE ON experiments FOR EACH ROW \
         EXECUTE FUNCTION reject_selected_lifecycle_writes()",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub(super) async fn wait_for_lifecycle_failure(pool: &PgPool) -> Result<(), Box<dyn Error>> {
    wait_for_lifecycle_failures(pool, 1).await
}

pub(super) async fn wait_for_lifecycle_failures(
    pool: &PgPool,
    expected_attempts: i64,
) -> Result<(), Box<dyn Error>> {
    timeout(Duration::from_secs(2), async {
        loop {
            let (last_value, is_called): (i64, bool) =
                sqlx::query_as("SELECT last_value, is_called FROM lifecycle_failure_attempts")
                    .fetch_one(pool)
                    .await
                    .expect("read lifecycle failure sequence");
            let attempts = if is_called { last_value } else { 0 };
            if attempts >= expected_attempts {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    Ok(())
}

pub(super) async fn allow_lifecycle_writes(
    pool: &PgPool,
    experiment_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM lifecycle_failure_config WHERE experiment_id = $1")
        .bind(experiment_id)
        .execute(pool)
        .await?;
    Ok(())
}
