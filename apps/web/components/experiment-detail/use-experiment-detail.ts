"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import useSWR from "swr";
import useSWRMutation from "swr/mutation";

import {
  experimentArtifactsUrl,
  experimentClientsUrl,
  experimentLiveUrl,
  experimentMetricsUrl,
  experimentSamplesUrl,
  experimentUrl,
  fetchArtifactMetadata,
  fetchClientDecisions,
  fetchExperiment,
  fetchLiveExperiment,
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
import type {
  ExperimentUpdate,
  ExperimentUpdateChange,
  LiveExperimentSnapshot,
} from "@/lib/live-types";
import { selectPreferredClient } from "./client-evidence";
import {
  type LiveConnectionState,
  useExperimentLiveStream,
} from "./use-experiment-live-stream";

const swrRetryOptions = {
  errorRetryCount: 3,
  errorRetryInterval: 2_000,
  keepPreviousData: true,
  refreshWhenHidden: false,
  refreshWhenOffline: false,
} as const;

const SAFETY_POLL_INTERVAL_MS = 10_000;
const SLOW_SAFETY_POLL_INTERVAL_MS = 30_000;
const LIVE_INVALIDATION_BATCH_MS = 100;

const activeStatuses = new Set(["queued", "running"]);

export function useExperimentDetail(experimentId: string) {
  const [selectedRound, setSelectedRound] = useState<number | null>(null);
  const [selectedClientId, setSelectedClientId] = useState<string | null>(null);
  const [action, setAction] = useState<"start" | "stop" | null>(null);
  const [actionError, setActionError] = useState<unknown | null>(null);
  const [liveRefreshError, setLiveRefreshError] = useState<unknown | null>(
    null,
  );
  const [refreshing, setRefreshing] = useState(false);
  const [streamConnection, setStreamConnection] =
    useState<LiveConnectionState>("idle");
  const streamConnected = streamConnection === "connected";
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
      latest && activeStatuses.has(latest.status)
        ? streamConnected
          ? SAFETY_POLL_INTERVAL_MS
          : 1_000
        : 0,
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
    data: liveSnapshot,
    error: liveSnapshotError,
    mutate: mutateLiveSnapshot,
  } = useSWR<LiveExperimentSnapshot>(
    experimentMatchesRequest ? experimentLiveUrl(experimentId) : null,
    fetchLiveExperiment,
    {
      ...swrRetryOptions,
      keepPreviousData: false,
      refreshInterval: active
        ? streamConnected
          ? SAFETY_POLL_INTERVAL_MS
          : 1_000
        : 0,
    },
  );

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
      refreshInterval: active
        ? streamConnected
          ? SAFETY_POLL_INTERVAL_MS
          : 2_000
        : 0,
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
      refreshInterval: active
        ? streamConnected
          ? SAFETY_POLL_INTERVAL_MS
          : 1_500
        : 0,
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
      refreshInterval: active
        ? streamConnected
          ? SLOW_SAFETY_POLL_INTERVAL_MS
          : 5_000
        : 0,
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
      refreshInterval: active
        ? streamConnected
          ? SLOW_SAFETY_POLL_INTERVAL_MS
          : 3_000
        : 0,
    },
  );

  const selectedClient = clients
    ? selectPreferredClient(clients, selectedClientId)
    : undefined;
  const effectiveClientId = selectedClient?.client_id ?? null;
  const sampleDisconnected = isExpectedSamplesNotFound(samplesError)
    ? null
    : samplesError;
  const liveSnapshotIdentityError =
    liveSnapshot && liveSnapshot.experiment_id !== experimentId
      ? new Error(
          `Live snapshot belongs to ${liveSnapshot.experiment_id}, expected ${experimentId}`,
        )
      : null;
  const validatedLiveSnapshot = liveSnapshotIdentityError
    ? undefined
    : liveSnapshot;
  const baseDisconnected =
    experimentError ??
    liveSnapshotError ??
    liveSnapshotIdentityError ??
    metricsError ??
    (hasClientObservability ? clientsError : null) ??
    (hasClientObservability ? sampleDisconnected : null) ??
    artifactsError ??
    liveRefreshError;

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
        mutateLiveSnapshot(),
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
      mutateLiveSnapshot,
      mutateMetrics,
      revalidateSamples,
    ],
  );

  const revalidateChanges = useCallback(
    async (changes: ReadonlySet<ExperimentUpdateChange>, terminal: boolean) => {
      const tasks: Array<Promise<unknown>> = [];
      if (changes.has("lifecycle") || terminal) {
        tasks.push(mutateExperiment());
      }
      if (changes.has("lifecycle") || changes.has("events") || terminal) {
        tasks.push(mutateLiveSnapshot());
      }
      if (changes.has("events") || terminal) {
        tasks.push(mutateMetrics());
        if (hasClientObservability && activeRound > 0) {
          tasks.push(mutateClients());
        }
      }
      if (changes.has("artifacts") || terminal) {
        tasks.push(mutateArtifacts());
        if (hasClientObservability) {
          tasks.push(revalidateSamples());
        }
      }
      await Promise.all(tasks);
    },
    [
      activeRound,
      hasClientObservability,
      mutateArtifacts,
      mutateClients,
      mutateExperiment,
      mutateLiveSnapshot,
      mutateMetrics,
      revalidateSamples,
    ],
  );

  const pendingChanges = useRef(new Set<ExperimentUpdateChange>());
  const pendingTerminal = useRef(false);
  const invalidationTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const scheduleUpdateRevalidation = useCallback(
    (update: ExperimentUpdate) => {
      for (const change of update.changes) {
        pendingChanges.current.add(change);
      }
      pendingTerminal.current ||= !activeStatuses.has(update.status);
      if (invalidationTimer.current !== null) return;

      invalidationTimer.current = setTimeout(() => {
        invalidationTimer.current = null;
        const changes = new Set(pendingChanges.current);
        const terminal = pendingTerminal.current;
        pendingChanges.current.clear();
        pendingTerminal.current = false;
        void revalidateChanges(changes, terminal)
          .then(() => setLiveRefreshError(null))
          .catch((caught) => setLiveRefreshError(caught));
      }, LIVE_INVALIDATION_BATCH_MS);
    },
    [revalidateChanges],
  );

  const revalidateOnStreamOpen = useCallback(() => {
    void Promise.all([
      mutateExperiment(),
      mutateLiveSnapshot(),
      mutateMetrics(),
      ...(hasClientObservability && activeRound > 0 ? [mutateClients()] : []),
    ])
      .then(() => setLiveRefreshError(null))
      .catch((caught) => setLiveRefreshError(caught));
  }, [
    activeRound,
    hasClientObservability,
    mutateClients,
    mutateExperiment,
    mutateLiveSnapshot,
    mutateMetrics,
  ]);

  const liveStream = useExperimentLiveStream({
    enabled: active,
    experimentId,
    onConnectionChange: setStreamConnection,
    onOpen: revalidateOnStreamOpen,
    onUpdate: scheduleUpdateRevalidation,
  });
  const disconnected = baseDisconnected ?? liveStream.error;

  useEffect(
    () => () => {
      if (invalidationTimer.current !== null) {
        clearTimeout(invalidationTimer.current);
        invalidationTimer.current = null;
      }
    },
    [],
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
          new Error("The run ended, but its final data refresh failed", {
            cause: caught,
          }),
        );
      });
    }
  }, [experiment?.status, revalidateAll]);

  const refreshAll = async () => {
    setRefreshing(true);
    setActionError(null);
    setLiveRefreshError(null);
    try {
      await revalidateAll();
    } catch (caught) {
      setActionError(caught);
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
      setActionError(caught);
    }

    try {
      await revalidateAll();
    } catch (caught) {
      if (!mutationFailed) {
        setActionError(
          new Error("The action completed, but refresh failed", {
            cause: caught,
          }),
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
    liveConnection: liveStream.connection,
    liveSnapshot: validatedLiveSnapshot,
    liveSnapshotError: liveSnapshotError ?? liveSnapshotIdentityError,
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
