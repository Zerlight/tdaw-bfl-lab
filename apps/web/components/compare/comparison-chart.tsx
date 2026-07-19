"use client";

import type { EChartsOption } from "echarts";
import dynamic from "next/dynamic";

import { useCossChartTheme } from "@/components/shared/use-coss-chart-theme";

const ReactECharts = dynamic(() => import("echarts-for-react"), {
  ssr: false,
});

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function themedAxis(value: unknown, border: string): unknown {
  if (Array.isArray(value)) {
    return value.map((axis) => themedAxis(axis, border));
  }
  if (!isRecord(value)) return value;

  const axisLine = isRecord(value.axisLine) ? value.axisLine : {};
  const axisLineStyle = isRecord(axisLine.lineStyle) ? axisLine.lineStyle : {};
  const splitLine = isRecord(value.splitLine) ? value.splitLine : {};
  const splitLineStyle = isRecord(splitLine.lineStyle)
    ? splitLine.lineStyle
    : {};
  return {
    ...value,
    axisLine: {
      ...axisLine,
      lineStyle: { ...axisLineStyle, color: border },
    },
    splitLine: {
      ...splitLine,
      lineStyle: { ...splitLineStyle, color: border },
    },
  };
}

export function ComparisonChart({
  label,
  option,
}: {
  label: string;
  option: EChartsOption;
}) {
  const theme = useCossChartTheme();
  const themedOption = theme
    ? {
        ...option,
        color: [...theme.series],
        textStyle: { color: theme.text },
        xAxis: themedAxis(option.xAxis, theme.border),
        yAxis: themedAxis(option.yAxis, theme.border),
      }
    : option;

  return (
    <div aria-label={label} className="h-[320px] w-full" role="group">
      <ReactECharts
        lazyUpdate
        notMerge
        option={themedOption}
        style={{ height: "100%", width: "100%" }}
      />
    </div>
  );
}
