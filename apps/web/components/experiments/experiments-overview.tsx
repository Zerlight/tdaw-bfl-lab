"use client";

import { FlaskConical } from "lucide-react";
import useSWR from "swr";

import { ExperimentList } from "@/components/experiments/experiment-list";
import { QuickCreateForm } from "@/components/experiments/quick-create-form";
import { Badge } from "@/components/ui/badge";
import { Separator } from "@/components/ui/separator";
import {
  experimentsRefreshInterval,
  experimentsUrl,
  fetchExperiments,
} from "@/lib/api";

export function ExperimentsOverview() {
  const { data, error, isLoading, isValidating, mutate } = useSWR(
    experimentsUrl(),
    fetchExperiments,
    {
      errorRetryCount: 3,
      errorRetryInterval: 2_000,
      keepPreviousData: true,
      refreshInterval: experimentsRefreshInterval,
    },
  );

  return (
    <>
      <section className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_minmax(22rem,0.48fr)] lg:items-end">
        <div className="flex max-w-4xl flex-col gap-4">
          <div className="flex flex-wrap items-center gap-2">
            <Badge variant="outline">
              <FlaskConical aria-hidden="true" /> Workshop cockpit
            </Badge>
            <Badge variant="secondary">
              Visible + aggregate-only comparison modes
            </Badge>
          </div>
          <div className="flex flex-col gap-2">
            <h1 className="max-w-3xl text-balance font-heading font-semibold text-3xl tracking-tight sm:text-4xl">
              Run the next controlled trial.
            </h1>
            <p className="max-w-2xl text-pretty text-muted-foreground">
              Configure a reproducible MNIST federation, launch it through the
              control API, and follow each round from one compact research log.
            </p>
          </div>
        </div>
        <dl className="grid grid-cols-3 gap-4">
          <div>
            <dt className="text-muted-foreground text-sm">Dataset</dt>
            <dd className="font-medium">MNIST</dd>
          </div>
          <div>
            <dt className="text-muted-foreground text-sm">Model</dt>
            <dd className="font-medium">Small MLP</dd>
          </div>
          <div>
            <dt className="text-muted-foreground text-sm">Comparison</dt>
            <dd className="font-medium">TDAW / SecAgg+</dd>
          </div>
        </dl>
      </section>
      <Separator />

      <QuickCreateForm onSettled={mutate} />

      <ExperimentList
        error={error}
        experiments={data}
        isLoading={isLoading}
        isValidating={isValidating}
        onRevalidate={mutate}
      />
    </>
  );
}
