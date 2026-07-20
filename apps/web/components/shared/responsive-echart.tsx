"use client";

import type { EChartsType } from "echarts";
import dynamic from "next/dynamic";
import { useCallback, useEffect, useRef } from "react";

const ReactECharts = dynamic(() => import("echarts-for-react"), { ssr: false });

export function ResponsiveEChart({
  height = 330,
  option,
}: {
  height?: number | string;
  option: React.ComponentProps<typeof ReactECharts>["option"];
}) {
  const chartRef = useRef<EChartsType | null>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const resizeFrameRef = useRef<number | null>(null);

  const scheduleResize = useCallback(() => {
    if (resizeFrameRef.current !== null) {
      cancelAnimationFrame(resizeFrameRef.current);
    }
    resizeFrameRef.current = requestAnimationFrame(() => {
      resizeFrameRef.current = null;
      const chart = chartRef.current;
      if (!chart || chart.isDisposed()) return;
      chart.resize({ height: "auto", width: "auto" });
    });
  }, []);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const observer = new ResizeObserver(scheduleResize);
    observer.observe(container);

    return () => {
      observer.disconnect();
      if (resizeFrameRef.current !== null) {
        cancelAnimationFrame(resizeFrameRef.current);
      }
      chartRef.current = null;
    };
  }, [scheduleResize]);

  return (
    <div
      className="min-w-0 overflow-hidden"
      ref={containerRef}
      style={{ height }}
    >
      <ReactECharts
        autoResize={false}
        lazyUpdate
        notMerge
        onChartReady={(chart) => {
          chartRef.current = chart;
          scheduleResize();
        }}
        option={option}
        style={{ height: "100%", width: "100%" }}
      />
    </div>
  );
}
