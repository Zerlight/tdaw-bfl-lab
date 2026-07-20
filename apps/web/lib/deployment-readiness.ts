import {
  currentExperimentConfig,
  type DeploymentReadiness,
  type ExecutionMode,
  type ExperimentRecord,
} from "@/lib/types";

export type StartEligibility = {
  allowed: boolean;
  message: string;
};

export function deploymentStartEligibility(
  mode: ExecutionMode | undefined,
  clientCount: number | undefined,
  readiness: DeploymentReadiness | undefined,
  readinessError?: unknown,
): StartEligibility {
  if (mode === undefined || clientCount === undefined) {
    return {
      allowed: false,
      message: "Choose an execution mode and client count.",
    };
  }
  if (!Number.isInteger(clientCount) || clientCount < 2) {
    return { allowed: false, message: "Enter a valid logical client count." };
  }
  if (readinessError !== undefined) {
    const message =
      readinessError instanceof Error
        ? readinessError.message
        : "The control API returned an unknown error.";
    return {
      allowed: false,
      message: `Deployment readiness could not be refreshed. ${message}`,
    };
  }
  if (readiness === undefined) {
    return { allowed: false, message: "Checking deployment readiness…" };
  }

  const selected = readiness.modes[mode];
  if (clientCount < selected.min_clients) {
    return {
      allowed: false,
      message: `${modeLabel(mode)} requires at least ${selected.min_clients} logical clients.`,
    };
  }
  if (selected.max_clients !== null && clientCount > selected.max_clients) {
    return {
      allowed: false,
      message: `${modeLabel(mode)} supports at most ${selected.max_clients} logical clients.`,
    };
  }

  if (mode === "local-research") {
    return { allowed: selected.ready, message: selected.message };
  }

  const runnableCapacity = selected.runnable_client_capacity;
  const issueDetails = readiness.flower.issues
    .map((issue) => `${issue.code}: ${issue.message}`)
    .join(" ");
  if (runnableCapacity === null) {
    return {
      allowed: false,
      message: issueDetails
        ? `${selected.message} ${issueDetails}`
        : selected.message,
    };
  }
  if (clientCount > runnableCapacity) {
    return {
      allowed: false,
      message: `${selected.message} This run needs ${clientCount} clients, but the authenticated deployment can currently run ${runnableCapacity}.${issueDetails ? ` ${issueDetails}` : ""}`,
    };
  }
  return {
    allowed: true,
    message: selected.ready
      ? selected.message
      : `${clientCount} clients are runnable on the currently available authenticated prefix. ${selected.message}`,
  };
}

export function experimentStartEligibility(
  experiment: ExperimentRecord,
  readiness: DeploymentReadiness | undefined,
  readinessError?: unknown,
): StartEligibility {
  if (experiment.status !== "draft") {
    return {
      allowed: false,
      message: "Only draft experiments can be started.",
    };
  }
  const config = currentExperimentConfig(experiment);
  if (config === null) {
    return {
      allowed: false,
      message:
        "This historical configuration is not supported by this dashboard.",
    };
  }
  return deploymentStartEligibility(
    config.execution.mode,
    config.data.num_clients,
    readiness,
    readinessError,
  );
}

function modeLabel(mode: ExecutionMode): string {
  if (mode === "local-research") return "Local research";
  if (mode === "flower-visible") return "Flower visible";
  return "Flower SecAgg+";
}
