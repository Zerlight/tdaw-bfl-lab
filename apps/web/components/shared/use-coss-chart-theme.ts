"use client";

import { useMemo, useSyncExternalStore } from "react";

const tokenNames = [
  "--chart-1",
  "--chart-2",
  "--chart-3",
  "--chart-4",
  "--chart-5",
  "--chart-destructive",
  "--chart-border",
  "--chart-text",
] as const;

function subscribe(onChange: () => void) {
  const observer = new MutationObserver(onChange);
  observer.observe(document.documentElement, {
    attributeFilter: ["class", "style"],
    attributes: true,
  });
  return () => observer.disconnect();
}

function browserSnapshot() {
  const styles = getComputedStyle(document.documentElement);
  const values = tokenNames.map((token) =>
    styles.getPropertyValue(token).trim(),
  );
  return values.every(Boolean) ? values.join("\u001f") : "";
}

function serverSnapshot() {
  return "";
}

export function useCossChartTheme() {
  const snapshot = useSyncExternalStore(
    subscribe,
    browserSnapshot,
    serverSnapshot,
  );

  return useMemo(() => {
    if (!snapshot) return undefined;
    const [chart1, chart2, chart3, chart4, chart5, destructive, border, text] =
      snapshot.split("\u001f");
    return {
      border,
      destructive,
      series: [chart1, chart2, chart3, chart4, chart5] as const,
      text,
    };
  }, [snapshot]);
}
