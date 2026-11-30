import { useEffect, useRef } from "react";
import * as echarts from "echarts/core";
import { LineChart } from "echarts/charts";
import { GridComponent, TooltipComponent, LegendComponent } from "echarts/components";
import { CanvasRenderer } from "echarts/renderers";
echarts.use([LineChart, GridComponent, TooltipComponent, LegendComponent, CanvasRenderer]);
import { useI18n } from "./i18n";
import { human } from "./types";
import { useTheme } from "./theme";

export type TrafficPoint = { t: number; up: number; down: number };

export default function TrendView({ points, bucketMs, title }: { points: TrafficPoint[]; bucketMs: number; title?: string }) {
  const { t } = useI18n();
  const { theme } = useTheme();
  const ref = useRef<HTMLDivElement>(null);
  const chartRef = useRef<echarts.ECharts | null>(null);

  useEffect(() => {
    if (!ref.current) return;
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
    const textColor = theme === "light" ? "#61708c" : "#8a99b8";
    const lineColor = theme === "light" ? "#d6e0f0" : "#1e2f5c";
    chart.setOption(
      {
        backgroundColor: "transparent",
        animation: false,
        grid: { left: 60, right: 20, top: 30, bottom: 28 },
        tooltip: {
          trigger: "axis",
          formatter: (params: any) => {
            const p = params[0] as any;
            const d = new Date(Number(p.axisValue));
            const time = `${String(d.getMonth() + 1).padStart(2, "0")}/${String(d.getDate()).padStart(2, "0")} ${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
            const up = params.find((x: any) => x.seriesName === "up");
            const down = params.find((x: any) => x.seriesName === "down");
            return `${time}<br/>↑ ${human(up?.value ?? 0)}<br/>↓ ${human(down?.value ?? 0)}`;
          },
        },
        legend: {
          data: ["up", "down"],
          top: 0,
          right: 10,
          textStyle: { color: textColor, fontSize: 11 },
          formatter: (name: string) => (name === "up" ? "↑" : "↓"),
        },
        xAxis: {
          type: "time",
          axisLabel: {
            color: textColor,
            fontSize: 10,
            formatter: (v: number) => {
              const d = new Date(v);
              if (isNaN(d.getTime())) return "";
              if (bucketMs >= 24 * 3600 * 1000) return `${d.getMonth() + 1}/${d.getDate()}`;
              return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
            },
          },
          axisLine: { lineStyle: { color: lineColor } },
        },
        yAxis: {
          type: "value",
          axisLabel: { color: textColor, fontSize: 10, formatter: (v: number) => human(v) },
          splitLine: { lineStyle: { color: lineColor, type: "dashed" } },
        },
        series: [
          {
            name: "up",
            type: "line",
            smooth: true,
            showSymbol: false,
            data: points.map((p) => [p.t, p.up]),
            itemStyle: { color: "#ff6b6b" },
            areaStyle: { color: "rgba(255,107,107,0.12)" },
          },
          {
            name: "down",
            type: "line",
            smooth: true,
            showSymbol: false,
            data: points.map((p) => [p.t, p.down]),
            itemStyle: { color: "#4dd0e1" },
            areaStyle: { color: "rgba(77,208,225,0.12)" },
          },
        ],
      },
      true,
    );
  }, [points, bucketMs, theme]);

  return (
    <div className="trend-card">
      <div className="trend-title">{title ?? t.trend}</div>
      <div ref={ref} className="trend-chart" />
      {points.length === 0 && <div className="viz-empty">{t.noHistory}</div>}
    </div>
  );
}
