//! Read-only deployment readiness over configured process and Flower boundaries.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::execution::FlowerNode;
use crate::registration::FlowerIsolationMode;

use super::ControlPlane;

/// One global, point-in-time deployment readiness snapshot.
#[derive(Debug, Serialize)]
pub(super) struct DeploymentReadiness {
    checked_at_utc: DateTime<Utc>,
    status: ReadinessStatus,
    modes: ModeReadinessMap,
    flower: FlowerReadiness,
}

/// Readiness fields for each supported execution mode.
#[derive(Debug, Serialize)]
struct ModeReadinessMap {
    #[serde(rename = "local-research")]
    local_research: ModeReadiness,
    #[serde(rename = "flower-visible")]
    flower_visible: ModeReadiness,
    #[serde(rename = "flower-secaggplus")]
    flower_secaggplus: ModeReadiness,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum ReadinessStatus {
    Ready,
    Degraded,
}

/// Stable mode-level fields consumed by the dashboard.
#[derive(Debug, Serialize)]
struct ModeReadiness {
    ready: bool,
    min_clients: usize,
    max_clients: Option<usize>,
    runnable_client_capacity: Option<usize>,
    message: String,
}

/// Flower-specific fleet evidence shared by both Flower modes.
#[derive(Debug, Serialize)]
struct FlowerReadiness {
    isolation_mode: FlowerIsolationMode,
    provisioned_node_count: Option<usize>,
    online_node_count: Option<usize>,
    runnable_client_capacity: Option<usize>,
    issues: Vec<ReadinessIssue>,
}

/// One safe, machine-readable reason why full readiness was not established.
#[derive(Clone, Debug, Serialize)]
pub(super) struct ReadinessIssue {
    code: &'static str,
    message: String,
}

impl ReadinessIssue {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[derive(Debug)]
pub(super) struct FlowerPreflight {
    max_clients: Option<usize>,
    online_node_count: Option<usize>,
    runnable_client_capacity: Option<usize>,
    issues: Vec<ReadinessIssue>,
}

impl FlowerPreflight {
    pub(super) fn can_run(&self, requested_clients: usize) -> bool {
        self.issues
            .iter()
            .all(|issue| issue.code == "flower_nodes_unavailable")
            && self
                .runnable_client_capacity
                .is_some_and(|capacity| requested_clients <= capacity)
    }

    pub(super) fn max_clients(&self) -> Option<usize> {
        self.max_clients
    }

    pub(super) fn runnable_client_capacity(&self) -> Option<usize> {
        self.runnable_client_capacity
    }

    pub(super) fn public_message(&self, requested_clients: usize) -> String {
        match (self.max_clients, self.runnable_client_capacity) {
            (Some(maximum), _) if requested_clients > maximum => format!(
                "the Flower deployment supports at most {maximum} clients, but this experiment requests {requested_clients}"
            ),
            (_, Some(runnable)) => format!(
                "the Flower deployment currently has a runnable prefix of {runnable} clients, but this experiment requests {requested_clients}"
            ),
            _ => "the Flower deployment could not be verified as ready".to_owned(),
        }
    }
}

impl ControlPlane {
    pub(super) async fn deployment_readiness(&self) -> DeploymentReadiness {
        let local_error = self.local_runner.ensure_available().err();
        let local_ready = local_error.is_none();
        let local_message = if local_ready {
            "The local research runner is available.".to_owned()
        } else {
            "The configured local research runner is unavailable.".to_owned()
        };
        let flower = self.flower_preflight().await;
        let full_flower_ready = flower.issues.is_empty()
            && flower.max_clients.is_some()
            && flower.max_clients == flower.runnable_client_capacity;
        let flower_message = match (flower.max_clients, flower.runnable_client_capacity) {
            (Some(provisioned), Some(_)) if full_flower_ready => {
                format!("All {provisioned} manifest-backed Flower nodes are online.")
            }
            (Some(provisioned), Some(runnable)) => format!(
                "{runnable} of {provisioned} provisioned Flower nodes form a runnable prefix."
            ),
            _ => "The Flower deployment is unavailable or its identity evidence is invalid."
                .to_owned(),
        };
        let status = if local_ready && full_flower_ready {
            ReadinessStatus::Ready
        } else {
            ReadinessStatus::Degraded
        };
        DeploymentReadiness {
            checked_at_utc: Utc::now(),
            status,
            modes: ModeReadinessMap {
                local_research: ModeReadiness {
                    ready: local_ready,
                    min_clients: 2,
                    max_clients: None,
                    runnable_client_capacity: None,
                    message: local_message,
                },
                flower_visible: ModeReadiness {
                    ready: full_flower_ready,
                    min_clients: 2,
                    max_clients: flower.max_clients,
                    runnable_client_capacity: flower.runnable_client_capacity,
                    message: flower_message.clone(),
                },
                flower_secaggplus: ModeReadiness {
                    ready: full_flower_ready,
                    min_clients: 3,
                    max_clients: flower.max_clients,
                    runnable_client_capacity: flower.runnable_client_capacity,
                    message: flower_message,
                },
            },
            flower: FlowerReadiness {
                isolation_mode: self.flower_registration.isolation_mode(),
                provisioned_node_count: flower.max_clients,
                online_node_count: flower.online_node_count,
                runnable_client_capacity: flower.runnable_client_capacity,
                issues: flower.issues,
            },
        }
    }

    pub(super) async fn flower_preflight(&self) -> FlowerPreflight {
        let fleet = self.flower_registration.inspect_fleet();
        let live_nodes = self.flower.list_nodes().await;
        let mut issues = Vec::new();

        let max_clients = match &fleet {
            Ok(fleet) => Some(fleet.provisioned_node_count()),
            Err(_) => {
                issues.push(ReadinessIssue::new(
                    "flower_fleet_invalid",
                    "Flower deployment identity or evidence is unavailable or invalid.",
                ));
                None
            }
        };
        let online_node_count = match &live_nodes {
            Ok(nodes) => Some(nodes.iter().filter(|node| node.is_online()).count()),
            Err(_) => {
                issues.push(ReadinessIssue::new(
                    "flower_superlink_unavailable",
                    "The configured Flower SuperLink node listing is unavailable.",
                ));
                None
            }
        };

        let runnable_client_capacity = match (fleet.as_ref(), live_nodes.as_ref()) {
            (Ok(fleet), Ok(nodes)) => {
                let expected = fleet
                    .node_ids_by_partition()
                    .iter()
                    .copied()
                    .collect::<BTreeSet<_>>();
                let reported = nodes_by_id(nodes);
                let unknown_count = reported
                    .keys()
                    .filter(|node_id| !expected.contains(node_id))
                    .count();
                if unknown_count > 0 {
                    issues.push(ReadinessIssue::new(
                        "flower_node_set_mismatch",
                        format!(
                            "Flower reported {unknown_count} node(s) outside the authenticated deployment manifest."
                        ),
                    ));
                    Some(0)
                } else {
                    let runnable = fleet
                        .node_ids_by_partition()
                        .iter()
                        .take_while(|node_id| reported.get(node_id) == Some(&true))
                        .count();
                    if runnable < fleet.provisioned_node_count() {
                        issues.push(ReadinessIssue::new(
                            "flower_nodes_unavailable",
                            format!(
                                "Only {runnable} of {} provisioned Flower nodes form an online prefix.",
                                fleet.provisioned_node_count()
                            ),
                        ));
                    }
                    Some(runnable)
                }
            }
            _ => None,
        };

        FlowerPreflight {
            max_clients,
            online_node_count,
            runnable_client_capacity,
            issues,
        }
    }
}

fn nodes_by_id(nodes: &[FlowerNode]) -> BTreeMap<u64, bool> {
    nodes
        .iter()
        .map(|node| (node.node_id(), node.is_online()))
        .collect()
}
