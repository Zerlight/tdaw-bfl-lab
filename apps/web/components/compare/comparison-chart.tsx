"use client";

import type { EChartsOption } from "echarts";

import { ResponsiveEChart } from "@/components/shared/responsive-echart";
import { useCossChartTheme } from "@/components/shared/use-coss-chart-theme";

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function themedAxis(value: unknown, border: string, text: string): unknown {
  if (Array.isArray(value)) {
    return value.map((axis) => themedAxis(axis, border, text));
  }
  if (!isRecord(value)) return value;

  const axisLabel = isRecord(value.axisLabel) ? value.axisLabel : {};
  const axisLine = isRecord(value.axisLine) ? value.axisLine : {};
  const axisLineStyle = isRecord(axisLine.lineStyle) ? axisLine.lineStyle : {};
  const nameTextStyle = isRecord(value.nameTextStyle)
    ? value.nameTextStyle
    : {};
  const splitLine = isRecord(value.splitLine) ? value.splitLine : {};
  const splitLineStyle = isRecord(splitLine.lineStyle)
    ? splitLine.lineStyle
    : {};
  return {
    ...value,
    axisLabel: { ...axisLabel, color: text },
    axisLine: {
      ...axisLine,
      lineStyle: { ...axisLineStyle, color: border },
    },
    nameTextStyle: { ...nameTextStyle, color: text },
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
        xAxis: themedAxis(option.xAxis, theme.border, theme.text),
        yAxis: themedAxis(option.yAxis, theme.border, theme.text),
      }
    : option;

  return (
    <div aria-label={label} className="h-[340px] min-w-0 w-full" role="group">
      <ResponsiveEChart height="100%" option={themedOption} />
    </div>
  );
}
