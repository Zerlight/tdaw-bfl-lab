export type ChartValue = number | null | undefined;

export const chartBarSeriesStyle = {
  z: 1,
} as const;

export function chartLineSeriesStyle(
  values: readonly ChartValue[],
  type: "solid" | "dashed" = "solid",
) {
  const availablePoints = values.filter((value) => value != null).length;
  const sparse = availablePoints <= 12 || availablePoints < values.length;

  return {
    connectNulls: false,
    lineStyle: { type, width: 2.5 },
    showSymbol: sparse,
    symbolSize: availablePoints <= 1 ? 8 : 5,
    z: 3,
  } as const;
}
