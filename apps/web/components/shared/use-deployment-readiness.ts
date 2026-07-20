"use client";

import useSWR from "swr";

import {
  deploymentReadinessUrl,
  fetchDeploymentReadiness,
  READINESS_POLL_INTERVAL_MS,
} from "@/lib/api";

export function useDeploymentReadiness(enabled = true) {
  return useSWR(
    enabled ? deploymentReadinessUrl() : null,
    fetchDeploymentReadiness,
    {
      errorRetryCount: 3,
      errorRetryInterval: 2_000,
      keepPreviousData: true,
      refreshInterval: READINESS_POLL_INTERVAL_MS,
      refreshWhenHidden: false,
      refreshWhenOffline: false,
    },
  );
}
