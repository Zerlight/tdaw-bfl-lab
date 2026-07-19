"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import useSWR from "swr";
import useSWRMutation from "swr/mutation";

import {
  experimentArtifactsUrl,
  experimentClientsUrl,
  experimentMetricsUrl,
  experimentSamplesUrl,
  experimentUrl,
  fetchArtifactMetadata,
  fetchClientDecisions,
  fetchExperiment,
  fetchRoundMetrics,
  fetchSampleCatalog,
  isExpectedSamplesNotFound,
  startExperiment,
  stopExperiment,
} from "@/lib/api";
import type {
  ArtifactMetadata,
  ClientDecision,
  ExperimentRecord,
  RoundMetric,
  SampleCatalog,
} from "@/lib/types";
import { experimentExecutionMode } from "@/lib/types";
import { selectPreferredClient } from "./client-evidence";
import { errorMessage } from "./formatters";

const swrRetryOptions = {
  errorRetryCount: 3,
  errorRetryInterval: 2_000,
  keepPreviousData: true,
  refreshWhenHidden: false,
  refreshWhenOffline: false,
} as const;

export function useExperimentDetail(experimentId: string) {
  const [selectedRound, setSelectedRound] = useState<number | null>(null);
  const [selectedClientId, setSelectedClientId] = useState<string | null>(null);
  const [action, setAction] = useState<"start" | "stop" | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const { trigger: triggerLifecycle } = useSWRMutation(
    [experimentUrl(experimentId), "lifecycle"],
    (_key, { arg }: { arg: "start" | "stop" }) =>
      arg === "start"
        ? startExperiment(experimentId)
        : stopExperiment(experimentId),
  );

  const {
    data: experiment,
    error: experimentError,
    mutate: mutateExperiment,
  } = useSWR<ExperimentRecord>(experimentUrl(experimentId), fetchExperiment, {
    ...swrRetryOptions,
    refreshInterval: (latest) =>
      latest?.status === "queued" || latest?.status === "running" ? 1_000 : 0,
  });
  const experimentMatchesRequest = experiment?.id === experimentId;
  const active =
    experimentMatchesRequest &&
    (experiment?.status === "queued" || experiment?.status === "running");
  const executionMode =
    experiment && experimentMatchesRequest
      ? experimentExecutionMode(experiment)
      : null;
  const aggregateOnly = executionMode === "flower-secaggplus";
  const hasClientObservability =
    executionMode === "local-research" || executionMode === "flower-visible";

  const {
    data: metrics,
    error: metricsError,
    mutate: mutateMetrics,
  } = useSWR<RoundMetric[]>(
    experimentMetricsUrl(experimentId),
    fetchRoundMetrics,
    {
      ...swrRetryOptions,
      keepPreviousData: false,
      refreshInterval: active ? 2_000 : 0,
    },
  );

  const latestRound = metrics?.at(-1)?.round ?? 0;
  const activeRound = selectedRound ?? latestRound;

  const {
    data: clients,
    error: clientsError,
    mutate: mutateClients,
  } = useSWR<ClientDecision[]>(
    hasClientObservability && activeRound > 0
      ? experimentClientsUrl(experimentId, { round: activeRound })
      : null,
    fetchClientDecisions,
    {
      ...swrRetryOptions,
      keepPreviousData: false,
      refreshInterval: active ? 1_500 : 0,
    },
  );

  const {
    data: samples,
    error: samplesError,
    mutate: mutateSamples,
  } = useSWR<SampleCatalog>(
    hasClientObservability ? experimentSamplesUrl(experimentId) : null,
    fetchSampleCatalog,
    {
      ...swrRetryOptions,
      errorRetryCount: 1,
      keepPreviousData: false,
      refreshInterval: active ? 5_000 : 0,
    },
  );

  const {
    data: artifacts,
    error: artifactsError,
    mutate: mutateArtifacts,
  } = useSWR<ArtifactMetadata[]>(
    experimentArtifactsUrl(experimentId),
    fetchArtifactMetadata,
    {
      ...swrRetryOptions,
      keepPreviousData: false,
      refreshInterval: active ? 3_000 : 0,
    },
  );

  const selectedClient = clients
    ? selectPreferredClient(clients, selectedClientId)
    : undefined;
  const effectiveClientId = selectedClient?.client_id ?? null;
  const sampleDisconnected = isExpectedSamplesNotFound(samplesError)
    ? null
    : samplesError;
  const disconnected =
    experimentError ??
    metricsError ??
    (hasClientObservability ? clientsError : null) ??
    (hasClientObservability ? sampleDisconnected : null) ??
    artifactsError;

  const revalidateSamples = useCallback(async () => {
    try {
      await mutateSamples();
    } catch (caught) {
      if (!isExpectedSamplesNotFound(caught)) {
        throw caught;
      }
    }
  }, [mutateSamples]);

  const revalidateAll = useCallback(
    () =>
      Promise.all([
        mutateExperiment(),
        mutateMetrics(),
        ...(hasClientObservability ? [mutateClients()] : []),
        ...(hasClientObservability ? [revalidateSamples()] : []),
        mutateArtifacts(),
      ]),
    [
      hasClientObservability,
      mutateArtifacts,
      mutateClients,
      mutateExperiment,
      mutateMetrics,
      revalidateSamples,
    ],
  );

  const previousStatus = useRef<ExperimentRecord["status"] | undefined>(
    undefined,
  );
  useEffect(() => {
    const prior = previousStatus.current;
    const current = experiment?.status;
    previousStatus.current = current;
    if (
      (prior === "queued" || prior === "running") &&
      current !== undefined &&
      current !== "queued" &&
      current !== "running"
    ) {
      void revalidateAll().catch((caught) => {
        setActionError(
          `The run ended, but its final data refresh failed: ${errorMessage(caught)}`,
        );
      });
    }
  }, [experiment?.status, revalidateAll]);

  const refreshAll = async () => {
    setRefreshing(true);
    setActionError(null);
    try {
      await revalidateAll();
    } catch (caught) {
      setActionError(errorMessage(caught));
    } finally {
      setRefreshing(false);
    }
  };

  const runAction = async (nextAction: "start" | "stop") => {
    setAction(nextAction);
    setActionError(null);
    let mutationFailed = false;
    try {
      const updated = await triggerLifecycle(nextAction);
      await mutateExperiment(updated, { revalidate: false });
    } catch (caught) {
      mutationFailed = true;
      setActionError(errorMessage(caught));
    }

    try {
      await revalidateAll();
    } catch (caught) {
      if (!mutationFailed) {
        setActionError(
          `The action completed, but refresh failed: ${errorMessage(caught)}`,
        );
      }
    } finally {
      setAction(null);
    }
  };

  const chooseRound = (round: number | null) => {
    setSelectedRound(round);
    setSelectedClientId(null);
  };

  return {
    action,
    actionError,
    activeRound,
    aggregateOnly,
    artifacts,
    artifactsError,
    chooseRound,
    clients,
    clientsError,
    disconnected,
    effectiveClientId,
    experiment: experimentMatchesRequest ? experiment : undefined,
    experimentError,
    latestRound,
    metrics,
    metricsError,
    refreshAll,
    refreshing,
    retryExperiment: mutateExperiment,
    runAction,
    samples,
    samplesError,
    selectedClient,
    selectedRound,
    setSelectedClientId,
  };
}
