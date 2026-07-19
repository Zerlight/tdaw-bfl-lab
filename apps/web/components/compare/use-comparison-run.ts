"use client";

import { useEffect, useRef, useState } from "react";
import useSWR from "swr";

import {
  experimentMetricsUrl,
  experimentUrl,
  fetchExperiment,
  fetchRoundMetrics,
} from "@/lib/api";
import type { ExperimentRecord, RoundMetric } from "@/lib/types";

const liveStatuses = new Set<ExperimentRecord["status"]>(["queued", "running"]);

export type ComparisonRun = {
  disconnected?: Error;
  experiment?: ExperimentRecord;
  metrics?: RoundMetric[];
  error?: Error;
  isLoading: boolean;
};

export function useComparisonRun(id: string | undefined): ComparisonRun {
  const [finalRefreshFailure, setFinalRefreshFailure] = useState<{
    error: Error;
    id: string | undefined;
  }>();
  const experiment = useSWR(id ? experimentUrl(id) : null, fetchExperiment, {
    refreshInterval: (record) =>
      record && liveStatuses.has(record.status) ? 1_000 : 0,
  });
  const isActive = experiment.data
    ? liveStatuses.has(experiment.data.status)
    : false;
  const {
    data: metrics,
    error: metricsError,
    isLoading: metricsLoading,
    mutate: mutateMetrics,
  } = useSWR(id ? experimentMetricsUrl(id) : null, fetchRoundMetrics, {
    onSuccess: () =>
      setFinalRefreshFailure((current) =>
        current?.id === id ? undefined : current,
      ),
    refreshInterval: isActive ? 2_000 : 0,
  });
  const previous = useRef({ active: isActive, id });
  useEffect(() => {
    if (previous.current.id === id && previous.current.active && !isActive) {
      void mutateMetrics().catch((caught) => {
        setFinalRefreshFailure({
          error:
            caught instanceof Error
              ? caught
              : new Error("The final comparison refresh failed"),
          id,
        });
      });
    }
    previous.current = { active: isActive, id };
  }, [id, isActive, mutateMetrics]);

  const finalRefreshError =
    finalRefreshFailure && finalRefreshFailure.id === id
      ? finalRefreshFailure.error
      : undefined;
  const disconnected = (experiment.error ??
    metricsError ??
    finalRefreshError) as Error | undefined;
  const hasValidatedData =
    experiment.data !== undefined && metrics !== undefined;

  return {
    disconnected: hasValidatedData ? disconnected : undefined,
    experiment: experiment.data,
    metrics,
    error: hasValidatedData ? undefined : disconnected,
    isLoading: experiment.isLoading || metricsLoading,
  };
}
