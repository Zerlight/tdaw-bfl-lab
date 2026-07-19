"use client";

import {
  ArrowLeftIcon,
  ArrowRightLeftIcon,
  CircleAlertIcon,
  LockKeyholeIcon,
} from "lucide-react";
import Link from "next/link";

import { CompareAnalysis } from "@/components/compare/compare-analysis";
import { CompareSummary } from "@/components/compare/compare-summary";
import { CompareTables } from "@/components/compare/compare-tables";
import { useComparisonRun } from "@/components/compare/use-comparison-run";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from "@/components/ui/breadcrumb";
import { Button } from "@/components/ui/button";
import { CardDescription, CardTitle } from "@/components/ui/card";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { ButtonGroup } from "@/components/ui/group";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { isAggregateOnlyExperiment } from "@/lib/types";

export function CompareView({ ids }: { ids: string[] }) {
  const hasValidSelection = ids.length === 2 && ids[0] !== ids[1];
  const left = useComparisonRun(hasValidSelection ? ids[0] : undefined);
  const right = useComparisonRun(hasValidSelection ? ids[1] : undefined);

  if (!hasValidSelection) {
    return (
      <Empty className="min-h-[55vh]">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <CircleAlertIcon />
          </EmptyMedia>
          <EmptyTitle>Select exactly two runs</EmptyTitle>
          <EmptyDescription>
            Choose two different experiments from the run list to compare their
            utility, observability, and cost.
          </EmptyDescription>
        </EmptyHeader>
        <EmptyContent>
          <Button render={<Link href="/" />}>
            <ArrowLeftIcon data-icon="inline-start" />
            Back to experiments
          </Button>
        </EmptyContent>
      </Empty>
    );
  }

  if (left.error || right.error) {
    return (
      <Alert variant="error">
        <CircleAlertIcon />
        <AlertTitle>Comparison data is unavailable</AlertTitle>
        <AlertDescription>
          {(left.error ?? right.error)?.message}
        </AlertDescription>
      </Alert>
    );
  }

  if (
    left.isLoading ||
    right.isLoading ||
    !left.experiment ||
    !right.experiment ||
    !left.metrics ||
    !right.metrics
  ) {
    return <ComparisonSkeleton />;
  }

  const swapHref = `/compare?ids=${encodeURIComponent(ids[1])},${encodeURIComponent(ids[0])}`;
  const showDetectorEvidence =
    !isAggregateOnlyExperiment(left.experiment) &&
    !isAggregateOnlyExperiment(right.experiment);

  return (
    <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-5">
      <header className="flex flex-col gap-4 lg:flex-row lg:items-end lg:justify-between">
        <div className="flex flex-col gap-2">
          <Breadcrumb>
            <BreadcrumbList>
              <BreadcrumbItem>
                <BreadcrumbLink render={<Link href="/" />}>
                  Experiments
                </BreadcrumbLink>
              </BreadcrumbItem>
              <BreadcrumbSeparator />
              <BreadcrumbItem>
                <BreadcrumbPage>Compare</BreadcrumbPage>
              </BreadcrumbItem>
            </BreadcrumbList>
          </Breadcrumb>
          <CardTitle render={<h1 />}>Compare runs</CardTitle>
          <CardDescription>
            Aligned utility, observability, and systems cost for two
            experiments.
          </CardDescription>
        </div>
        <ButtonGroup>
          <Button render={<Link href={swapHref} />} variant="outline">
            <ArrowRightLeftIcon data-icon="inline-start" />
            Swap
          </Button>
          <Button render={<Link href="/" />} variant="outline">
            <ArrowLeftIcon data-icon="inline-start" />
            Back to experiments
          </Button>
        </ButtonGroup>
      </header>
      <Separator />

      {left.disconnected || right.disconnected ? (
        <Alert variant="warning">
          <CircleAlertIcon />
          <AlertTitle>Live comparison refresh is disconnected</AlertTitle>
          <AlertDescription>
            Showing the last validated responses while SWR retries:{" "}
            {(left.disconnected ?? right.disconnected)?.message}
          </AlertDescription>
        </Alert>
      ) : null}

      {!showDetectorEvidence ? (
        <Alert variant="info">
          <LockKeyholeIcon aria-hidden="true" data-icon="inline-start" />
          <AlertTitle>Aggregate-only comparison boundary</AlertTitle>
          <AlertDescription>
            This comparison includes SecAgg+. Model utility and measured
            protocol cost remain comparable, but per-client detector, oracle,
            fingerprint, trust, and weight evidence is hidden because the
            secure-aggregation server cannot observe it.
          </AlertDescription>
        </Alert>
      ) : null}

      <CompareSummary
        left={left.experiment}
        leftMetrics={left.metrics}
        right={right.experiment}
        rightMetrics={right.metrics}
        showDetectorEvidence={showDetectorEvidence}
      />
      <CompareAnalysis
        leftMetrics={left.metrics}
        rightMetrics={right.metrics}
        showDetectorEvidence={showDetectorEvidence}
      />
      <CompareTables
        left={left.experiment}
        leftMetrics={left.metrics}
        right={right.experiment}
        rightMetrics={right.metrics}
        showDetectorEvidence={showDetectorEvidence}
      />
    </div>
  );
}

function ComparisonSkeleton() {
  return (
    <div className="flex flex-col gap-5" aria-label="Loading comparison">
      <div className="flex flex-col gap-2">
        <Skeleton className="h-7 w-48" />
        <Skeleton className="h-4 w-96 max-w-full" />
      </div>
      <div className="grid gap-3 lg:grid-cols-2">
        <Skeleton className="h-28" />
        <Skeleton className="h-28" />
      </div>
      <div className="grid gap-4 xl:grid-cols-2">
        <Skeleton className="h-[390px]" />
        <Skeleton className="h-[390px]" />
      </div>
    </div>
  );
}
