"use client";

import dynamic from "next/dynamic";
import { ImageOff } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { useCossChartTheme } from "@/components/shared/use-coss-chart-theme";
import { isExpectedSamplesNotFound } from "@/lib/api";
import type { SampleCatalog } from "@/lib/types";
import { errorMessage } from "./formatters";

const ReactECharts = dynamic(() => import("echarts-for-react"), { ssr: false });

function SampleEmpty({
  description,
  title,
}: {
  description: string;
  title: string;
}) {
  return (
    <Empty className="py-10 md:py-10">
      <EmptyHeader>
        <EmptyMedia variant="icon">
          <ImageOff aria-hidden="true" />
        </EmptyMedia>
        <EmptyTitle>{title}</EmptyTitle>
        <EmptyDescription>{description}</EmptyDescription>
      </EmptyHeader>
    </Empty>
  );
}

export function SampleCatalogPanel({
  catalog,
  error,
  selectedClientId,
}: {
  catalog: SampleCatalog | undefined;
  error?: unknown;
  selectedClientId: string | null;
}) {
  const theme = useCossChartTheme();

  if (!catalog && !error) {
    return <Skeleton className="h-[430px]" />;
  }

  if (!catalog && isExpectedSamplesNotFound(error)) {
    return (
      <Card>
        <CardHeader>
          <CardTitle render={<h2 />}>Curated MNIST samples</CardTitle>
          <CardDescription>Bounded visualization data only</CardDescription>
        </CardHeader>
        <CardContent>
          <SampleEmpty
            description="This run has no explicitly curated sample catalog. The dashboard will not infer or request client datasets."
            title="No curated samples"
          />
        </CardContent>
      </Card>
    );
  }

  if (!catalog) {
    return (
      <Card>
        <CardHeader>
          <CardTitle render={<h2 />}>Curated MNIST samples</CardTitle>
        </CardHeader>
        <CardContent>
          <SampleEmpty
            description={errorMessage(error)}
            title="Sample catalog unavailable"
          />
        </CardContent>
      </Card>
    );
  }

  if (!selectedClientId) {
    return (
      <Card>
        <CardHeader>
          <CardTitle render={<h2 />}>Curated MNIST samples</CardTitle>
          <CardDescription>
            Select a client row to view its partition summary.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <SampleEmpty
            description="The endpoint exposes at most three explicitly curated images per client, never a complete client dataset."
            title="Select a client"
          />
        </CardContent>
      </Card>
    );
  }

  const summary = catalog.clients.find(
    (client) => client.client_id === selectedClientId,
  );
  const samples = catalog.samples.filter(
    (sample) => sample.client_id === selectedClientId,
  );

  const histogramOption =
    summary && theme
      ? {
          animation: false,
          aria: { enabled: true },
          color: [theme.series[1]],
          grid: {
            bottom: 42,
            containLabel: true,
            left: 12,
            right: 12,
            top: 18,
          },
          series: [
            {
              barMaxWidth: 30,
              data: summary.label_histogram,
              name: "Samples",
              type: "bar",
            },
          ],
          textStyle: { color: theme.text },
          tooltip: { trigger: "axis" },
          xAxis: {
            axisLine: { lineStyle: { color: theme.border } },
            axisTick: { alignWithLabel: true },
            data: Array.from({ length: 10 }, (_, digit) => digit),
            name: "Label",
            nameGap: 25,
            type: "category",
          },
          yAxis: {
            axisLine: { lineStyle: { color: theme.border } },
            min: 0,
            minInterval: 1,
            name: "Samples",
            splitLine: {
              lineStyle: { color: theme.border, type: "dashed" },
            },
            type: "value",
          },
        }
      : undefined;

  return (
    <Card>
      <CardHeader>
        <CardTitle render={<h2 />}>Curated MNIST samples</CardTitle>
        <CardDescription>
          {selectedClientId} · at most three authorized images
        </CardDescription>
        <CardAction>
          {summary ? (
            <Badge variant="outline">
              Partition size {summary.sample_count.toLocaleString("en")}
            </Badge>
          ) : null}
        </CardAction>
      </CardHeader>
      <CardContent className="grid gap-6 xl:grid-cols-[minmax(0,0.9fr)_minmax(22rem,1.1fr)]">
        <section aria-labelledby="digit-samples-title">
          <h3 className="font-medium text-sm" id="digit-samples-title">
            Display samples
          </h3>
          {samples.length > 0 ? (
            <div className="mt-3 grid grid-cols-2 gap-3 sm:grid-cols-3">
              {samples.map((sample) => (
                <figure className="min-w-0" key={sample.id}>
                  <div
                    aria-label={`MNIST digit ${sample.label} from ${sample.client_id}`}
                    className="grid aspect-square w-full overflow-hidden rounded-xl border bg-white p-2"
                    role="img"
                    style={{
                      gridTemplateColumns: `repeat(${sample.width}, minmax(0, 1fr))`,
                      gridTemplateRows: `repeat(${sample.height}, minmax(0, 1fr))`,
                    }}
                  >
                    {sample.pixels.map((pixel, index) => (
                      <span
                        aria-hidden="true"
                        key={`${sample.id}-${index}`}
                        style={{ backgroundColor: `rgb(0 0 0 / ${pixel})` }}
                      />
                    ))}
                  </div>
                  <figcaption className="mt-2 flex flex-wrap items-center gap-1.5 text-sm">
                    <span className="font-medium">Label {sample.label}</span>
                    <Badge
                      variant={sample.transformation ? "warning" : "outline"}
                    >
                      {sample.transformation
                        ? sample.transformation.replaceAll("_", " ")
                        : "Clean"}
                    </Badge>
                  </figcaption>
                </figure>
              ))}
            </div>
          ) : (
            <SampleEmpty
              description="The catalog contains partition metadata for this client but no authorized display image."
              title="No image for this client"
            />
          )}
        </section>

        <section aria-labelledby="label-histogram-title">
          <h3 className="font-medium text-sm" id="label-histogram-title">
            Label distribution
          </h3>
          {histogramOption ? (
            <div
              aria-label={`Label histogram for ${selectedClientId}`}
              className="mt-1"
              role="group"
            >
              <ReactECharts
                lazyUpdate
                notMerge
                option={histogramOption}
                style={{ height: 300 }}
              />
            </div>
          ) : summary ? (
            <Skeleton className="mt-3 h-[300px]" />
          ) : (
            <SampleEmpty
              description="No manifest-derived partition summary exists for the selected client."
              title="Distribution unavailable"
            />
          )}
        </section>
      </CardContent>
    </Card>
  );
}
