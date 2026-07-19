import {
  ArrowLeft,
  Circle,
  Play,
  RefreshCw,
  Square,
  TriangleAlert,
} from "lucide-react";
import Link from "next/link";

import { experimentStatusPresentation } from "@/components/shared/experiment-status";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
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
}: {
  action: "start" | "stop" | null;
  actionError: string | null;
  canStart: boolean;
  experiment: ExperimentRecord;
  onAction: (action: "start" | "stop") => void;
  onRefresh: () => void;
  refreshing: boolean;
}) {
  const active =
    experiment.status === "queued" || experiment.status === "running";
  const statusPresentation = experimentStatusPresentation[experiment.status];

  return (
    <div className="grid gap-4">
      <Button
        className="w-fit"
        render={<Link href="/" />}
        size="sm"
        variant="ghost"
      >
        <ArrowLeft aria-hidden="true" data-icon="inline-start" />
        Experiments
      </Button>
      <div className="flex flex-col gap-4 lg:flex-row lg:items-end lg:justify-between">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2.5">
            <h1 className="truncate font-heading font-semibold text-2xl">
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
          <p className="mt-2 text-muted-foreground text-sm">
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
          {canStart ? (
            <Button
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
      </div>
      <Separator />
      {actionError ? (
        <Alert variant="error">
          <TriangleAlert aria-hidden="true" data-icon="inline-start" />
          <AlertTitle>Lifecycle action failed</AlertTitle>
          <AlertDescription>{actionError}</AlertDescription>
        </Alert>
      ) : null}
    </div>
  );
}
