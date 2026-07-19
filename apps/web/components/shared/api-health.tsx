"use client";

import { CircleCheckIcon, LoaderCircleIcon, UnplugIcon } from "lucide-react";
import useSWR from "swr";

import { Badge } from "@/components/ui/badge";
import { fetchHealth, HEALTH_POLL_INTERVAL_MS, healthUrl } from "@/lib/api";

export function ApiHealth() {
  const { data, error } = useSWR(healthUrl(), fetchHealth, {
    refreshInterval: HEALTH_POLL_INTERVAL_MS,
    shouldRetryOnError: true,
  });
  const loading = !data && !error;
  const connected = data?.status === "ok" && !error;

  return (
    <Badge
      aria-live="polite"
      title={
        loading
          ? "Checking the PostgreSQL-backed control API"
          : connected
            ? "PostgreSQL-backed control API is available"
            : "The dashboard will retry the control API automatically"
      }
      variant={loading ? "outline" : connected ? "success" : "error"}
    >
      {loading ? (
        <LoaderCircleIcon
          aria-hidden="true"
          className="animate-spin motion-reduce:animate-none"
        />
      ) : connected ? (
        <CircleCheckIcon aria-hidden="true" />
      ) : (
        <UnplugIcon aria-hidden="true" />
      )}
      <span className="sr-only sm:not-sr-only">
        {loading
          ? "Checking control API"
          : connected
            ? "Control API connected"
            : "Control API disconnected"}
      </span>
    </Badge>
  );
}
