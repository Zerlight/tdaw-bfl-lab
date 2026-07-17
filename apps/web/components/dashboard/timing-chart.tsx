"use client";

import dynamic from "next/dynamic";

import { Card, CardContent, CardHeader } from "@/components/ui/card";
import type { MetricPoint } from "@/lib/types";

const ReactECharts = dynamic(() => import("echarts-for-react"), { ssr: false });

export function TimingChart({ metrics }: { metrics: MetricPoint[] }) {
  const option = {
    animation: false,
    tooltip: { trigger: "axis" },
    grid: { left: 55, right: 20, bottom: 42, top: 24 },
    xAxis: {
      type: "category",
      name: "Round",
      data: metrics.map((point) => point.round),
    },
    yAxis: { type: "value", name: "ms" },
    series: [
      {
        name: "Rust aggregation",
        type: "bar",
        data: metrics.map((point) => point.aggregationMs),
      },
    ],
  };

  return (
    <Card>
      <CardHeader>
        <h2 className="card-title">Algorithm timing</h2>
      </CardHeader>
      <CardContent>
        <ReactECharts
          option={option}
          style={{ height: 330 }}
          notMerge
          lazyUpdate
        />
      </CardContent>
    </Card>
  );
}
