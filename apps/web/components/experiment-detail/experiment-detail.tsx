"use client";

import {
  Activity,
  ChartSpline,
  Eye,
  LockKeyhole,
  Settings2,
  Users,
} from "lucide-react";
import { useState } from "react";

import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Skeleton } from "@/components/ui/skeleton";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@/components/ui/tabs";
import { ExperimentFailureAlert } from "@/components/shared/experiment-failure";
import { useDeploymentReadiness } from "@/components/shared/use-deployment-readiness";
import { experimentStartEligibility } from "@/lib/deployment-readiness";
import { currentExperimentConfig } from "@/lib/types";
import { ArtifactMetadataPanel } from "./artifact-metadata";
import { ConfigSummary } from "./config-summary";
import { ExperimentCharts, MetricCards } from "./experiment-charts";
import { ExperimentLoading, ExperimentUnavailable } from "./experiment-states";
import { errorMessage } from "./formatters";
import { LifecycleHeader } from "./lifecycle-header";
import { NodeStatusOverview } from "./node-status-overview";
import { RoundInspection } from "./round-inspection";
import { RoundTrace } from "./round-trace";
import { SampleCatalogPanel } from "./sample-catalog";
import { useExperimentDetail } from "./use-experiment-detail";

type DetailTab = "clients" | "overview" | "system";

export function ExperimentDetail({ experimentId }: { experimentId: string }) {
  const detail = useExperimentDetail(experimentId);
  const [activeTab, setActiveTab] = useState<DetailTab>("overview");
  const { data: readiness, error: readinessError } = useDeploymentReadiness(
    detail.experiment?.status === "draft",
  );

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

  const config = currentExperimentConfig(detail.experiment);
  const startEligibility = experimentStartEligibility(
    detail.experiment,
    readiness,
    readinessError,
  );
  const failure = detail.experiment.failure;
  const totalRounds = config?.training.rounds ?? detail.latestRound;
  const configuredClientCount =
    config?.data.num_clients ??
    detail.liveSnapshot?.current_round?.selected_client_count ??
    0;
  const metrics = detail.metrics ?? [];
  const selectRound = (round: number) => {
    detail.chooseRound(round);
    setActiveTab("clients");
  };

  return (
    <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-5">
      <LifecycleHeader
        action={detail.action}
        actionError={detail.actionError}
        canStart={startEligibility.allowed}
        experiment={detail.experiment}
        onAction={(action) => void detail.runAction(action)}
        onRefresh={() => void detail.refreshAll()}
        refreshing={detail.refreshing}
        startBlockReason={startEligibility.message}
      />

      {detail.experiment.status === "failed" && failure ? (
        <ExperimentFailureAlert failure={failure} />
      ) : null}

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

      <ObservabilityNotice aggregateOnly={detail.aggregateOnly} />

      {detail.metrics || detail.metricsError ? (
        <MetricCards
          aggregateOnly={detail.aggregateOnly}
          metrics={detail.metrics ?? []}
        />
      ) : (
        <Skeleton className="h-36" />
      )}

      {detail.metrics ? (
        <RoundTrace
          activeRound={detail.activeRound}
          metrics={metrics}
          onSelectRound={detail.aggregateOnly ? undefined : selectRound}
          totalRounds={totalRounds}
        />
      ) : (
        <Skeleton className="h-36" />
      )}

      <NodeStatusOverview
        configuredClientCount={configuredClientCount}
        connection={detail.liveConnection}
        error={detail.liveSnapshotError}
        experimentStatus={detail.experiment.status}
        snapshot={detail.liveSnapshot}
        totalRounds={totalRounds}
      />

      <Tabs
        className="min-w-0 gap-5"
        onValueChange={(value) => setActiveTab(value as DetailTab)}
        value={activeTab}
      >
        <div className="sticky top-[72px] z-30 -mx-1 overflow-x-auto bg-background/95 px-1 py-2 backdrop-blur-sm sm:top-14">
          <TabsList className="min-w-max" variant="default">
            <TabsTab value="overview">
              <ChartSpline aria-hidden="true" />
              Overview
            </TabsTab>
            {detail.aggregateOnly ? null : (
              <TabsTab value="clients">
                <Users aria-hidden="true" />
                Client evidence
              </TabsTab>
            )}
            <TabsTab value="system">
              <Settings2 aria-hidden="true" />
              {detail.aggregateOnly ? "Protocol & system" : "System"}
            </TabsTab>
          </TabsList>
        </div>

        <TabsPanel className="grid min-w-0 gap-4" value="overview">
          {activeTab === "overview" ? (
            <>
              <SectionIntro
                description={
                  detail.aggregateOnly
                    ? "Global model utility is observable; individual contribution evidence is intentionally absent."
                    : "Start with model utility and the detector’s round-level outcome before drilling into a client."
                }
                title="Utility and robustness"
              />
              <ExperimentCharts
                aggregateOnly={detail.aggregateOnly}
                error={detail.metricsError}
                metrics={detail.metrics}
                view="overview"
              />
            </>
          ) : null}
        </TabsPanel>

        {detail.aggregateOnly ? null : (
          <TabsPanel className="grid min-w-0 gap-5" value="clients">
            {activeTab === "clients" ? (
              <>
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
                <SampleCatalogPanel
                  catalog={detail.samples}
                  error={detail.samplesError}
                  selectedClientId={detail.effectiveClientId}
                />
              </>
            ) : null}
          </TabsPanel>
        )}

        <TabsPanel className="grid min-w-0 gap-5" value="system">
          {activeTab === "system" ? (
            <>
              <SectionIntro
                description={
                  detail.aggregateOnly
                    ? "Protocol stages and record-payload estimates are measured independently from model utility."
                    : "Wall totals overlap leaf phases; use these plots to locate cost, not to sum stacked durations."
                }
                title={
                  detail.aggregateOnly
                    ? "Secure-aggregation protocol"
                    : "Runtime and provenance"
                }
              />
              <ExperimentCharts
                aggregateOnly={detail.aggregateOnly}
                error={detail.metricsError}
                metrics={detail.metrics}
                view="system"
              />
              <ConfigSummary experiment={detail.experiment} />
              <ArtifactMetadataPanel
                artifacts={detail.artifacts}
                error={detail.artifactsError}
              />
            </>
          ) : null}
        </TabsPanel>
      </Tabs>
    </div>
  );
}

function ObservabilityNotice({ aggregateOnly }: { aggregateOnly: boolean }) {
  return (
    <Alert variant={aggregateOnly ? "info" : "warning"}>
      {aggregateOnly ? (
        <LockKeyhole aria-hidden="true" data-icon="inline-start" />
      ) : (
        <Eye aria-hidden="true" data-icon="inline-start" />
      )}
      <AlertTitle>
        {aggregateOnly
          ? "Aggregate-only evidence"
          : "Research-visible model deltas"}
      </AlertTitle>
      <AlertDescription>
        {aggregateOnly
          ? "SecAgg+ reveals one aggregate to server code. Client fingerprints, anomaly scores, trust, weights, detector metrics, and honest-only oracle evidence are unavailable by design."
          : "The research server inspects individual client model deltas for scoring. This mode does not claim secure aggregation, client privacy, or production security."}
      </AlertDescription>
    </Alert>
  );
}

function SectionIntro({
  description,
  title,
}: {
  description: string;
  title: string;
}) {
  return (
    <div className="flex flex-col gap-1 border-b pb-4">
      <h2 className="font-heading font-semibold text-xl tracking-tight">
        {title}
      </h2>
      <p className="max-w-3xl text-muted-foreground text-sm">{description}</p>
    </div>
  );
}
