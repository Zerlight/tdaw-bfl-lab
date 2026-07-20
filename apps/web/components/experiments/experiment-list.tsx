"use client";

import {
  GitCompareArrows,
  ListRestart,
  RefreshCw,
  Search,
  TriangleAlert,
} from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import useSWRMutation from "swr/mutation";

import { ExperimentRow } from "@/components/experiments/experiment-row";
import { BackendErrorDetails } from "@/components/shared/backend-error-details";
import { useDeploymentReadiness } from "@/components/shared/use-deployment-readiness";
import {
  Alert,
  AlertAction,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardDescription,
  CardHeader,
  CardPanel,
  CardTitle,
} from "@/components/ui/card";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupInput,
} from "@/components/ui/input-group";
import {
  Table,
  TableBody,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { experimentsUrl, startExperiment, stopExperiment } from "@/lib/api";
import { experimentStartEligibility } from "@/lib/deployment-readiness";
import { experimentExecutionMode, type ExperimentRecord } from "@/lib/types";

type Revalidate = () => Promise<unknown>;
type LifecycleError = {
  error: unknown;
  experimentName: string;
  prefix?: string;
};

export function ExperimentList({
  error,
  experiments,
  isLoading,
  isValidating,
  onRevalidate,
}: {
  error: Error | undefined;
  experiments: ExperimentRecord[] | undefined;
  isLoading: boolean;
  isValidating: boolean;
  onRevalidate: Revalidate;
}) {
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [filter, setFilter] = useState("");
  const [pendingAction, setPendingAction] = useState<string | null>(null);
  const [actionError, setActionError] = useState<LifecycleError | null>(null);
  const hasDrafts =
    experiments?.some(({ status }) => status === "draft") ?? false;
  const { data: readiness, error: readinessError } =
    useDeploymentReadiness(hasDrafts);
  const { trigger: triggerLifecycle } = useSWRMutation(
    [experimentsUrl(), "lifecycle"],
    (_key, { arg }: { arg: { action: "start" | "stop"; id: string } }) =>
      arg.action === "start" ? startExperiment(arg.id) : stopExperiment(arg.id),
  );

  const toggleCompare = (id: string, checked: boolean) => {
    setSelectedIds((current) => {
      if (!checked) {
        return current.filter((selectedId) => selectedId !== id);
      }
      if (current.includes(id) || current.length >= 2) {
        return current;
      }
      return [...current, id];
    });
  };

  const runLifecycleAction = async (
    experiment: ExperimentRecord,
    action: "start" | "stop",
  ) => {
    const actionKey = `${action}:${experiment.id}`;
    setPendingAction(actionKey);
    setActionError(null);

    try {
      await triggerLifecycle({ action, id: experiment.id });
    } catch (caught) {
      setActionError({ error: caught, experimentName: experiment.name });
    } finally {
      try {
        await onRevalidate();
      } catch (caught) {
        setActionError(
          (current) =>
            current ?? {
              error: caught,
              experimentName: experiment.name,
              prefix:
                "The lifecycle action completed, but the list refresh failed.",
            },
        );
      }
      setPendingAction(null);
    }
  };

  const hasExperiments = Boolean(experiments?.length);
  const hasTwoSelected = selectedIds.length === 2;
  const normalizedFilter = filter.trim().toLocaleLowerCase();
  const visibleExperiments =
    experiments?.filter((experiment) => {
      if (!normalizedFilter) return true;
      return [
        experiment.name,
        experiment.id,
        experiment.status,
        experimentExecutionMode(experiment) ?? "",
      ].some((value) => value.toLocaleLowerCase().includes(normalizedFilter));
    }) ?? [];

  return (
    <Card className="min-w-0 overflow-hidden">
      <CardHeader className="min-w-0 grid-cols-[minmax(0,1fr)] sm:grid-cols-[minmax(0,1fr)_auto]">
        <CardTitle render={<h2 />}>Run history</CardTitle>
        <CardDescription>
          Newest first. Active runs refresh automatically; timing is the latest
          completed round wall, not total run duration.
        </CardDescription>
        <div className="col-span-1 col-start-1 row-span-1 row-start-3 mt-2 flex w-full items-center justify-end gap-2 justify-self-stretch sm:col-start-2 sm:row-span-2 sm:row-start-1 sm:mt-0 sm:w-auto sm:justify-self-end">
          <Badge aria-live="polite" variant="secondary">
            {selectedIds.length}/2 selected
          </Badge>
          {hasTwoSelected ? (
            <Button
              render={<Link href={`/compare?ids=${selectedIds.join(",")}`} />}
              size="sm"
              variant="outline"
            >
              <GitCompareArrows aria-hidden="true" data-icon="inline-start" />
              Compare
            </Button>
          ) : (
            <Button disabled size="sm" variant="outline">
              <GitCompareArrows aria-hidden="true" data-icon="inline-start" />
              Compare
            </Button>
          )}
        </div>
      </CardHeader>
      <Separator />

      <CardPanel className="min-w-0 p-0">
        {actionError ? (
          <Alert className="m-4 w-auto" variant="error">
            <TriangleAlert aria-hidden="true" />
            <AlertTitle>Lifecycle action failed</AlertTitle>
            <AlertDescription>
              <BackendErrorDetails
                error={actionError.error}
                prefix={`${actionError.experimentName}: ${actionError.prefix ?? ""}`.trim()}
              />
            </AlertDescription>
          </Alert>
        ) : null}

        {error ? (
          <Alert
            className="m-4 w-auto"
            variant={hasExperiments ? "warning" : "error"}
          >
            <TriangleAlert aria-hidden="true" />
            <AlertTitle>
              {hasExperiments
                ? "Live experiment refresh is disconnected"
                : "Experiments could not be loaded"}
            </AlertTitle>
            <AlertDescription>
              {error.message} Existing rows may be stale until the API responds.
            </AlertDescription>
            <AlertAction>
              <Button
                loading={isValidating}
                onClick={() => void onRevalidate()}
                size="xs"
                variant="outline"
              >
                <RefreshCw aria-hidden="true" data-icon="inline-start" />
                Retry
              </Button>
            </AlertAction>
          </Alert>
        ) : null}

        {isLoading && !experiments ? (
          <ExperimentListSkeleton />
        ) : hasExperiments ? (
          <>
            <div className="flex flex-col gap-3 border-b px-4 py-3 sm:flex-row sm:items-center sm:justify-between">
              <InputGroup className="w-full sm:max-w-sm">
                <InputGroupAddon>
                  <Search aria-hidden="true" data-icon="inline-start" />
                </InputGroupAddon>
                <InputGroupInput
                  aria-label="Filter experiments"
                  onChange={(event) => setFilter(event.target.value)}
                  placeholder="Filter name, status, mode, or ID"
                  type="search"
                  value={filter}
                />
              </InputGroup>
              <p className="text-muted-foreground text-sm">
                {visibleExperiments.length} of {experiments?.length ?? 0} runs
              </p>
            </div>
            {visibleExperiments.length > 0 ? (
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead className="w-14">
                      <span className="sr-only">Select for comparison</span>
                    </TableHead>
                    <TableHead>Experiment</TableHead>
                    <TableHead>Status</TableHead>
                    <TableHead>Mode</TableHead>
                    <TableHead className="text-end">Latest accuracy</TableHead>
                    <TableHead>Round</TableHead>
                    <TableHead className="text-end">
                      <span title="Latest round wall time; this is not exact total run duration.">
                        Latest round wall
                      </span>
                    </TableHead>
                    <TableHead className="text-end">Actions</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {visibleExperiments.map((experiment) => {
                    const isSelected = selectedIds.includes(experiment.id);
                    const selectionLimitReached =
                      selectedIds.length >= 2 && !isSelected;
                    const startEligibility = experimentStartEligibility(
                      experiment,
                      readiness,
                      readinessError,
                    );

                    return (
                      <ExperimentRow
                        canStart={startEligibility.allowed}
                        experiment={experiment}
                        isSelected={isSelected}
                        key={experiment.id}
                        onLifecycleAction={runLifecycleAction}
                        onToggleCompare={toggleCompare}
                        pendingAction={pendingAction}
                        selectionDisabled={selectionLimitReached}
                        startBlockReason={startEligibility.message}
                      />
                    );
                  })}
                </TableBody>
              </Table>
            ) : (
              <Empty className="py-12 md:py-12">
                <EmptyHeader>
                  <EmptyTitle>No matching runs</EmptyTitle>
                  <EmptyDescription>
                    Clear the filter or search by a different name, status,
                    mode, or ID.
                  </EmptyDescription>
                </EmptyHeader>
              </Empty>
            )}
          </>
        ) : !error ? (
          <Empty>
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <ListRestart aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle>No experiments yet</EmptyTitle>
              <EmptyDescription>
                Open New experiment above to save a reproducible draft or launch
                the local smoke preset.
              </EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <Badge variant="secondary">Draft → running → completed</Badge>
            </EmptyContent>
          </Empty>
        ) : null}
      </CardPanel>
    </Card>
  );
}

function ExperimentListSkeleton() {
  return (
    <div
      aria-label="Loading experiments"
      className="flex flex-col gap-4 overflow-hidden p-6"
    >
      {Array.from({ length: 4 }, (_, index) => (
        <div
          className="grid grid-cols-[2rem_minmax(10rem,1.5fr)_7rem_minmax(8rem,1fr)_6rem] items-center gap-5"
          key={index}
        >
          <Skeleton className="size-4" />
          <div className="flex flex-col gap-2">
            <Skeleton className="h-4 w-44 max-w-full" />
            <Skeleton className="h-3 w-28" />
          </div>
          <Skeleton className="h-5 w-16" />
          <Skeleton className="h-4 w-24" />
          <Skeleton className="h-4 w-14" />
        </div>
      ))}
    </div>
  );
}
