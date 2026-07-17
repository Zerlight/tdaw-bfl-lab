"use client";

import { Activity, FlaskConical } from "lucide-react";
import { useState } from "react";
import useSWR from "swr";

import { ClientTable } from "@/components/dashboard/client-table";
import { DigitSamples } from "@/components/dashboard/digit-samples";
import { ExperimentForm } from "@/components/dashboard/experiment-form";
import { MetricsChart } from "@/components/dashboard/metrics-chart";
import { StatusCards } from "@/components/dashboard/status-cards";
import { TimingChart } from "@/components/dashboard/timing-chart";
import { Badge } from "@/components/ui/badge";
import {
  createExperiment,
  experimentsUrl,
  fetchExperiments,
  startExperiment,
} from "@/lib/api";
import { demoClients, demoDigits, demoMetrics } from "@/lib/mock-data";
import type { ExperimentFormValues } from "@/lib/types";

export function ExperimentDashboard() {
  const { data, error, mutate } = useSWR(experimentsUrl(), fetchExperiments, {
    refreshInterval: 2000,
    shouldRetryOnError: false,
  });
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);

  const submit = async (values: ExperimentFormValues) => {
    setBusy(true);
    setActionError(null);
    try {
      const created = await createExperiment(values);
      await startExperiment(created.id);
      await mutate();
    } catch (caught) {
      setActionError(
        caught instanceof Error ? caught.message : "Unknown API error",
      );
    } finally {
      setBusy(false);
    }
  };

  const newest = data?.at(0);
  return (
    <main className="dashboard-shell dashboard-grid">
      <header className="header-row">
        <div>
          <div className="action-row" style={{ justifyContent: "flex-start" }}>
            <FlaskConical size={24} aria-hidden="true" />
            <Badge>NUS workshop prototype</Badge>
          </div>
          <h1>TDAW-BFL experiment console</h1>
          <p className="muted">
            Research-visible model updates · Rust fingerprint/weight core ·
            MNIST/PyTorch
          </p>
        </div>
        <div>
          <Badge>
            <Activity size={14} aria-hidden="true" /> {newest?.status ?? "demo"}
          </Badge>
        </div>
      </header>

      <div className="notice">
        The plots and client table currently use deterministic demo data. The
        Rust API can create and queue experiment records; process supervision,
        SQLite persistence, and live metric endpoints are the next
        implementation phase.
      </div>
      {error ? (
        <div className="error">Control API unavailable: {error.message}</div>
      ) : null}
      {actionError ? <div className="error">{actionError}</div> : null}

      <div className="dashboard-grid two-column">
        <ExperimentForm busy={busy} onSubmit={submit} />
        <div className="dashboard-grid">
          <StatusCards metrics={demoMetrics} />
          <MetricsChart metrics={demoMetrics} />
        </div>
      </div>

      <div className="dashboard-grid analysis-grid">
        <TimingChart metrics={demoMetrics} />
        <DigitSamples samples={demoDigits} />
      </div>
      <ClientTable clients={demoClients} />
    </main>
  );
}
