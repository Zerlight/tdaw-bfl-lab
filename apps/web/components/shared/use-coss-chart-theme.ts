"use client";

import { useEffect, useState } from "react";

const tokenNames = [
  "--chart-1",
  "--chart-2",
  "--chart-3",
  "--chart-4",
  "--chart-5",
  "--destructive",
  "--border",
  "--muted-foreground",
] as const;

function readChartTheme() {
  const probe = document.createElement("span");
  probe.style.cssText =
    "position:fixed;visibility:hidden;pointer-events:none;width:0;height:0";
  document.body.append(probe);

  const context = document.createElement("canvas").getContext("2d");
  if (!context) {
    probe.remove();
    throw new Error("Canvas 2D is required to resolve chart colors");
  }

  const values = tokenNames.map((token) => {
    probe.style.color = `var(${token})`;
    const color = getComputedStyle(probe).color;
    context.clearRect(0, 0, 1, 1);
    context.fillStyle = color;
    context.fillRect(0, 0, 1, 1);
    const [red, green, blue, alpha] = context.getImageData(0, 0, 1, 1).data;
    return `rgba(${red}, ${green}, ${blue}, ${alpha / 255})`;
  });
  probe.remove();

  const [chart1, chart2, chart3, chart4, chart5, destructive, border, text] =
    values;
  return {
    border,
    destructive,
    series: [chart1, chart2, chart3, chart4, chart5] as const,
    text,
  };
}

export function useCossChartTheme() {
  const [theme, setTheme] = useState<ReturnType<typeof readChartTheme>>();

  useEffect(() => {
    const update = () => setTheme(readChartTheme());
    update();
    const observer = new MutationObserver(update);
    observer.observe(document.documentElement, {
      attributeFilter: ["class", "style"],
      attributes: true,
    });
    return () => observer.disconnect();
  }, []);

  return theme;
}
