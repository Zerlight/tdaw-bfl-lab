import { Circle, Play, RefreshCw, Square, TriangleAlert } from "lucide-react";
import Link from "next/link";

import { experimentStatusPresentation } from "@/components/shared/experiment-status";
import { BackendErrorDetails } from "@/components/shared/backend-error-details";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from "@/components/ui/breadcrumb";
import { Button } from "@/components/ui/button";
import type { ExperimentRecord } from "@/lib/types";
import { cn } from "@/lib/utils";
import { formatDateTime } from "./formatters";

export function LifecycleHeader({
  action,
  actionError,
  canStart,
  experiment,
  onAction,
  onRefresh,
  refreshing,
  startBlockReason,
}: {
  action: "start" | "stop" | null;
  actionError: unknown | null;
  canStart: boolean;
  experiment: ExperimentRecord;
  onAction: (action: "start" | "stop") => void;
  onRefresh: () => void;
  refreshing: boolean;
  startBlockReason: string;
}) {
  const active =
    experiment.status === "queued" || experiment.status === "running";
  const statusPresentation = experimentStatusPresentation[experiment.status];

  return (
    <div className="grid gap-4">
      <Breadcrumb>
        <BreadcrumbList>
          <BreadcrumbItem>
            <BreadcrumbLink render={<Link href="/" />}>Runboard</BreadcrumbLink>
          </BreadcrumbItem>
          <BreadcrumbSeparator />
          <BreadcrumbItem>
            <BreadcrumbPage>Experiment</BreadcrumbPage>
          </BreadcrumbItem>
        </BreadcrumbList>
      </Breadcrumb>
      <header className="flex flex-col gap-5 rounded-2xl border bg-card px-5 py-5 shadow-xs/5 lg:flex-row lg:items-center lg:justify-between lg:px-6">
        <div className="min-w-0 flex-1">
          <p className="mb-2 font-mono text-muted-foreground text-xs uppercase tracking-[0.18em]">
            Experiment record
          </p>
          <div className="flex flex-wrap items-center gap-2.5">
            <h1 className="max-w-full truncate font-heading font-semibold text-2xl tracking-tight sm:text-3xl">
              {experiment.name}
            </h1>
            <Badge aria-live="polite" variant={statusPresentation.variant}>
              <Circle
                aria-hidden="true"
                className={cn(
                  "fill-current",
                  experiment.status === "running" &&
                    "animate-pulse motion-reduce:animate-none",
                )}
                data-icon="inline-start"
              />
              {statusPresentation.label}
            </Badge>
          </div>
          <p className="mt-2 break-all font-mono text-muted-foreground text-xs">
            {experiment.id}
          </p>
          <p className="mt-3 text-muted-foreground text-sm">
            Created {formatDateTime(experiment.created_at_utc)} · Updated{" "}
            {formatDateTime(experiment.updated_at_utc)}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            aria-label="Refresh experiment data"
            loading={refreshing}
            onClick={onRefresh}
            variant="outline"
          >
            <RefreshCw aria-hidden="true" data-icon="inline-start" />
            Refresh
          </Button>
          {experiment.status === "draft" ? (
            <Button
              aria-describedby={!canStart ? "start-block-reason" : undefined}
              disabled={action !== null || !canStart}
              loading={action === "start"}
              onClick={() => onAction("start")}
            >
              <Play aria-hidden="true" data-icon="inline-start" />
              Start run
            </Button>
          ) : null}
          {active ? (
            <Button
              loading={action === "stop"}
              onClick={() => onAction("stop")}
              variant="destructive-outline"
            >
              <Square aria-hidden="true" data-icon="inline-start" />
              Stop run
            </Button>
          ) : null}
        </div>
      </header>
      {actionError ? (
        <Alert variant="error">
          <TriangleAlert aria-hidden="true" data-icon="inline-start" />
          <AlertTitle>Lifecycle action failed</AlertTitle>
          <AlertDescription>
            <BackendErrorDetails error={actionError} />
          </AlertDescription>
        </Alert>
      ) : null}
      {experiment.status === "draft" && !canStart ? (
        <Alert id="start-block-reason" variant="warning">
          <TriangleAlert aria-hidden="true" data-icon="inline-start" />
          <AlertTitle>Start is unavailable</AlertTitle>
          <AlertDescription>{startBlockReason}</AlertDescription>
        </Alert>
      ) : null}
    </div>
  );
}
