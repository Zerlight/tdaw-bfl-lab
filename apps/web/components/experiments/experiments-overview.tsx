"use client";

import { Plus, X } from "lucide-react";
import { useState } from "react";
import useSWR from "swr";

import { ExperimentList } from "@/components/experiments/experiment-list";
import { QuickCreateForm } from "@/components/experiments/quick-create-form";
import { Button } from "@/components/ui/button";
import {
  Collapsible,
  CollapsiblePanel,
  CollapsibleTrigger,
} from "@/components/ui/collapsible";
import {
  experimentsRefreshInterval,
  experimentsUrl,
  fetchExperiments,
} from "@/lib/api";

export function ExperimentsOverview() {
  const [creating, setCreating] = useState(false);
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
    <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-5">
      <Collapsible onOpenChange={setCreating} open={creating}>
        <header className="flex flex-col gap-4 border-b pb-5 sm:flex-row sm:items-end sm:justify-between">
          <div className="min-w-0">
            <h1 className="font-heading font-semibold text-2xl tracking-tight sm:text-3xl">
              Experiments
            </h1>
            <p className="mt-1 max-w-2xl text-pretty text-muted-foreground text-sm sm:text-base">
              Open a run to inspect its evidence, or start a reproducible MNIST
              trial from a committed preset.
            </p>
          </div>
          <CollapsibleTrigger
            render={
              <Button
                className="w-full sm:w-auto"
                size="lg"
                variant={creating ? "outline" : "default"}
              />
            }
          >
            {creating ? (
              <X aria-hidden="true" data-icon="inline-start" />
            ) : (
              <Plus aria-hidden="true" data-icon="inline-start" />
            )}
            {creating ? "Close setup" : "New experiment"}
          </CollapsibleTrigger>
        </header>
        <CollapsiblePanel>
          <div className="pt-5">
            <QuickCreateForm onSettled={mutate} />
          </div>
        </CollapsiblePanel>
      </Collapsible>

      <ExperimentList
        error={error}
        experiments={data}
        isLoading={isLoading}
        isValidating={isValidating}
        onRevalidate={mutate}
      />
    </div>
  );
}
