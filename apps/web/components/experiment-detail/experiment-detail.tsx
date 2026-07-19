"use client";

import { Activity, LockKeyhole } from "lucide-react";

import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Skeleton } from "@/components/ui/skeleton";
import { canStartExperiment } from "@/lib/api";
import { ArtifactMetadataPanel } from "./artifact-metadata";
import { ConfigSummary } from "./config-summary";
import { ExperimentCharts, MetricCards } from "./experiment-charts";
import { ExperimentLoading, ExperimentUnavailable } from "./experiment-states";
import { errorMessage } from "./formatters";
import { LifecycleHeader } from "./lifecycle-header";
import { RoundInspection } from "./round-inspection";
import { SampleCatalogPanel } from "./sample-catalog";
import { useExperimentDetail } from "./use-experiment-detail";

export function ExperimentDetail({ experimentId }: { experimentId: string }) {
  const detail = useExperimentDetail(experimentId);

  if (!detail.experiment && !detail.experimentError) {
    return <ExperimentLoading />;
  }
  if (!detail.experiment) {
    return (
      <ExperimentUnavailable
        error={detail.experimentError}
        onRetry={() => void detail.retryExperiment()}
      />
    );
  }

  return (
    <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-5">
      <LifecycleHeader
        action={detail.action}
        actionError={detail.actionError}
        canStart={canStartExperiment(detail.experiment)}
        experiment={detail.experiment}
        onAction={(action) => void detail.runAction(action)}
        onRefresh={() => void detail.refreshAll()}
        refreshing={detail.refreshing}
      />

      {detail.disconnected ? (
        <Alert variant="warning">
          <Activity aria-hidden="true" data-icon="inline-start" />
          <AlertTitle>Live data disconnected</AlertTitle>
          <AlertDescription>
            Showing the last validated response while SWR retries:{" "}
            {errorMessage(detail.disconnected)}
          </AlertDescription>
        </Alert>
      ) : null}

      <ConfigSummary experiment={detail.experiment} />

      {detail.aggregateOnly ? (
        <Alert variant="info">
          <LockKeyhole aria-hidden="true" data-icon="inline-start" />
          <AlertTitle>Privacy / observability trade-off</AlertTitle>
          <AlertDescription>
            SecAgg+ reveals one aggregate to the server. Per-client model
            deltas, fingerprints, anomaly scores, trust, weights, decisions,
            detector metrics, and honest-only oracle distance are therefore not
            available in this run.
          </AlertDescription>
        </Alert>
      ) : null}

      {detail.metrics || detail.metricsError ? (
        <MetricCards
          aggregateOnly={detail.aggregateOnly}
          metrics={detail.metrics ?? []}
        />
      ) : (
        <Skeleton className="h-24" />
      )}
      <ExperimentCharts
        aggregateOnly={detail.aggregateOnly}
        error={detail.metricsError}
        metrics={detail.metrics}
      />

      {detail.aggregateOnly ? null : (
        <RoundInspection
          activeRound={detail.activeRound}
          chooseRound={detail.chooseRound}
          clients={detail.clients}
          clientsError={detail.clientsError}
          latestRound={detail.latestRound}
          metrics={detail.metrics}
          onSelectClient={detail.setSelectedClientId}
          selectedClient={detail.selectedClient}
          selectedClientId={detail.effectiveClientId}
          selectedRound={detail.selectedRound}
        />
      )}

      <div
        className={
          detail.aggregateOnly
            ? "grid gap-4"
            : "grid gap-4 2xl:grid-cols-[minmax(0,1.5fr)_minmax(22rem,0.5fr)]"
        }
      >
        {detail.aggregateOnly ? null : (
          <SampleCatalogPanel
            catalog={detail.samples}
            error={detail.samplesError}
            selectedClientId={detail.effectiveClientId}
          />
        )}
        <ArtifactMetadataPanel
          artifacts={detail.artifacts}
          error={detail.artifactsError}
        />
      </div>
    </div>
  );
}
