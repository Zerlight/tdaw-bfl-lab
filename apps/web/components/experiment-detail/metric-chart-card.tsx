"use client";

import dynamic from "next/dynamic";
import type { ComponentProps } from "react";

import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import type { RoundMetric } from "@/lib/types";

const ReactECharts = dynamic(() => import("echarts-for-react"), { ssr: false });

export const metricChartGrid = {
  bottom: 54,
  containLabel: true,
  left: 18,
  right: 24,
  top: 50,
};

export function metricRoundAxis(metrics: RoundMetric[], border: string) {
  return {
    axisLine: { lineStyle: { color: border } },
    axisTick: { alignWithLabel: true },
    data: metrics.map((metric) => metric.round),
    name: "Round",
    nameGap: 28,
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
  option: ComponentProps<typeof ReactECharts>["option"];
  title: string;
}) {
  return (
    <Card>
      <CardHeader>
        <CardTitle render={<h2 />}>{title}</CardTitle>
        <CardDescription>{description}</CardDescription>
      </CardHeader>
      <CardContent>
        <div aria-label={ariaLabel} role="group">
          <ReactECharts
            lazyUpdate
            notMerge
            option={option}
            style={{ height: 330 }}
          />
        </div>
      </CardContent>
    </Card>
  );
}
