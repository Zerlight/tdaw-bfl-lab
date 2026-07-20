"use client";

import { ResponsiveEChart } from "@/components/shared/responsive-echart";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import type { RoundMetric } from "@/lib/types";

export const metricChartGrid = {
  bottom: 62,
  containLabel: true,
  left: 24,
  right: 32,
  top: 64,
};

export function metricRoundAxis(metrics: RoundMetric[], border: string) {
  return {
    axisLine: { lineStyle: { color: border } },
    axisLabel: { hideOverlap: true },
    axisTick: { alignWithLabel: true },
    data: metrics.map((metric) => metric.round),
    name: "Round",
    nameGap: 32,
    nameLocation: "middle" as const,
    type: "category" as const,
  };
}

export function MetricChartCard({
  ariaLabel,
  description,
  option,
  title,
}: {
  ariaLabel: string;
  description: string;
  option: React.ComponentProps<typeof ResponsiveEChart>["option"];
  title: string;
}) {
  return (
    <Card className="min-w-0">
      <CardHeader>
        <CardTitle render={<h2 />}>{title}</CardTitle>
        <CardDescription>{description}</CardDescription>
      </CardHeader>
      <CardContent className="min-w-0">
        <div aria-label={ariaLabel} className="min-w-0" role="group">
          <ResponsiveEChart option={option} />
        </div>
      </CardContent>
    </Card>
  );
}
