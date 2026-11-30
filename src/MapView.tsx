import { useEffect, useRef } from "react";
import * as echarts from "echarts/core";
import { MapChart, EffectScatterChart } from "echarts/charts";
import { TooltipComponent, GeoComponent } from "echarts/components";
import { CanvasRenderer } from "echarts/renderers";
echarts.use([MapChart, EffectScatterChart, TooltipComponent, GeoComponent, CanvasRenderer]);
import chinaGeo from "./china.json";
import type { Proc } from "./types";
import { human } from "./types";
import { useI18n } from "./i18n";
import { useTheme } from "./theme";

// Register China map once
let registered = false;
function ensureMap() {
  if (!registered) {
    echarts.registerMap("china", chinaGeo as any);
    registered = true;
  }
}

type Point = {
  name: string;
  value: [number, number, number]; // lon, lat, bytes
  ip: string;
  domain: string | null;
  location: string | null;
};

export default function MapView({ procs }: { procs: Proc[] }) {
  const { t } = useI18n();
  const { theme } = useTheme();
  const ref = useRef<HTMLDivElement>(null);
  const chartRef = useRef<echarts.ECharts | null>(null);

  useEffect(() => {
    if (!ref.current) return;
    ensureMap();
    const chart = echarts.init(ref.current, undefined, { renderer: "canvas" });
    chartRef.current = chart;
    const onResize = () => chart.resize();
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("resize", onResize);
      chart.dispose();
    };
  }, []);

  useEffect(() => {
    const chart = chartRef.current;
    if (!chart) return;
    ensureMap();

    // Aggregate remotes by location+coords
    const byLoc = new Map<string, Point>();
    for (const p of procs) {
      for (const r of p.remotes) {
        if (r.lat == null || r.lon == null || !r.location) continue;
        const key = r.location;
        const prev = byLoc.get(key);
        if (prev) {
          prev.value[2] += r.tx + r.rx;
        } else {
          byLoc.set(key, {
            name: r.location,
            value: [r.lon, r.lat, r.tx + r.rx],
            ip: r.ip,
            domain: r.domain,
            location: r.location,
          });
        }
      }
    }
    const points = [...byLoc.values()].sort((a, b) => b.value[2] - a.value[2]);
    const maxBytes = Math.max(1, ...points.map((p) => p.value[2]));

    chart.setOption(
      {
        backgroundColor: "transparent",
        tooltip: {
          trigger: "item",
          formatter: (p: any) => {
            if (p.seriesType === "effectScatter" || p.seriesType === "scatter") {
              const d = p.data as Point;
              return `${d.name}<br/>${d.domain ?? d.ip}<br/>${t.flow}: ${human(d.value[2])}`;
            }
            return p.name;
          },
        },
        geo: {
          map: "china",
          roam: true,
          zoom: 1.15,
          center: [104, 36],
          itemStyle: {
            areaColor: theme === "light" ? "#eef3fb" : "#0f1836",
            borderColor: theme === "light" ? "#d6e0f0" : "#1e2f5c",
            borderWidth: 0.8,
          },
          emphasis: { itemStyle: { areaColor: theme === "light" ? "#dce8f8" : "#142248" }, label: { show: false } },
          label: { show: false },
        },
        series: [
          {
            type: "effectScatter",
            coordinateSystem: "geo",
            data: points,
            symbolSize: (val: number[]) => 6 + Math.sqrt(val[2] / maxBytes) * 18,
            rippleEffect: { brushType: "stroke", scale: 3 },
            itemStyle: { color: "#4dd0e1", shadowBlur: 10, shadowColor: "#4dd0e1" },
            zlevel: 2,
          },
        ],
      },
      true,
    );
  }, [procs, t, theme]);

  const mapped = procs.reduce((a, p) => a + p.remotes.filter((r) => r.lat != null).length, 0);

  return (
    <div className="viz-container">
      <div className="viz-title">{t.mapTitle(mapped)}</div>
      <div ref={ref} className="viz-chart" />
      {mapped === 0 && <div className="viz-empty">{t.mapEmpty}</div>}
    </div>
  );
}
