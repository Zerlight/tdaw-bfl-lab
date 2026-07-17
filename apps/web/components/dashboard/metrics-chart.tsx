"use client";

import dynamic from "next/dynamic";

import { Card, CardContent, CardHeader } from "@/components/ui/card";
import type { MetricPoint } from "@/lib/types";

const ReactECharts = dynamic(() => import("echarts-for-react"), { ssr: false });

export function MetricsChart({ metrics }: { metrics: MetricPoint[] }) {
  const option = {
    animation: false,
    tooltip: { trigger: "axis" },
    legend: { data: ["Accuracy", "Loss", "Malicious weight"] },
    grid: { left: 45, right: 24, bottom: 42, top: 42 },
    xAxis: {
      type: "category",
      name: "Round",
      data: metrics.map((point) => point.round),
    },
    yAxis: { type: "value", min: 0 },
    series: [
      {
        name: "Accuracy",
        type: "line",
        smooth: true,
        data: metrics.map((point) => Number(point.accuracy.toFixed(4))),
      },
      {
        name: "Loss",
        type: "line",
        smooth: true,
        data: metrics.map((point) => Number(point.loss.toFixed(4))),
      },
      {
        name: "Malicious weight",
        type: "line",
        smooth: true,
        data: metrics.map((point) =>
          Number(point.maliciousWeightMass.toFixed(4)),
        ),
      },
    ],
  };

  return (
    <Card>
      <CardHeader>
        <h2 className="card-title">Model and robustness metrics</h2>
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
