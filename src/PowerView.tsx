import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import * as echarts from "echarts/core";
import { LineChart } from "echarts/charts";
import { GridComponent, TooltipComponent, LegendComponent } from "echarts/components";
import { CanvasRenderer } from "echarts/renderers";
import { useI18n } from "./i18n";
import { useTheme } from "./theme";
import { human } from "./types";

echarts.use([LineChart, GridComponent, TooltipComponent, LegendComponent, CanvasRenderer]);

type PowerStat = {
  pid: number;
  name: string;
  path: string;
  cpuTimeMs: number;
  cpuCores: number;
  memBytes: number;
  memIntegral: number;
  firstSeenMs: number;
  lastSeenMs: number;
};

type PowerPoint = { t: number; cores: number; mem: number; integral: number };
type Metric = "cores" | "mem" | "integral";

function PowerChart({ points, metric }: { points: PowerPoint[]; metric: Metric }) {
  const { theme } = useTheme();
  const { t } = useI18n();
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
    const title = metric === "cores" ? t.coresChart : metric === "mem" ? t.memChart : t.integralChart;
    const color = metric === "cores" ? "#ff6b6b" : metric === "mem" ? "#4dd0e1" : "#7c8cf8";
    const fmt = (v: number) => {
      if (metric === "cores") return `${v.toFixed(2)} 核`;
      if (metric === "mem") return human(v);
      return `${v.toFixed(1)} MB·s`;
    };
    chart.setOption({
      backgroundColor: "transparent",
      animation: false,
      title: { text: title, textStyle: { color: textColor, fontSize: 12 }, left: 0, top: 0 },
      grid: { left: 70, right: 20, top: 30, bottom: 28 },
      tooltip: {
        trigger: "axis",
        formatter: (params: any) => {
          const p = params[0] as any;
          const d = new Date(Number(p.axisValue));
          const time = `${String(d.getMonth() + 1).padStart(2, "0")}/${String(d.getDate()).padStart(2, "0")} ${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
          return `${time}<br/>${fmt(p.value)}`;
        },
      },
      xAxis: {
        type: "time",
        axisLabel: { color: textColor, fontSize: 10, formatter: (v: number) => {
          const d = new Date(v);
          return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
        } },
        axisLine: { lineStyle: { color: lineColor } },
      },
      yAxis: {
        type: "value",
        axisLabel: { color: textColor, fontSize: 10, formatter: (v: number) => fmt(v) },
        splitLine: { lineStyle: { color: lineColor, type: "dashed" } },
      },
      series: [{
        type: "line",
        smooth: true,
        showSymbol: false,
        data: points.map((p) => [
          p.t,
          metric === "cores" ? p.cores : metric === "mem" ? p.mem : p.integral,
        ]),
        itemStyle: { color },
        areaStyle: { color: metric === "cores" ? "rgba(255,107,107,0.12)" : metric === "mem" ? "rgba(77,208,225,0.12)" : "rgba(124,140,248,0.12)" },
      }],
    }, true);
  }, [points, metric, theme, t]);

  return <div ref={ref} className="power-chart" />;
}

type SortKey = "name" | "cpuTime" | "cpuCores" | "mem" | "integral";

export default function PowerView({ hours }: { hours: number }) {
  const { t } = useI18n();
  const [stats, setStats] = useState<PowerStat[]>([]);
  const [selected, setSelected] = useState<number | null>(null);
  const [sortKey, setSortKey] = useState<SortKey>("integral");
  const [sortAsc, setSortAsc] = useState(false);
  const [series, setSeries] = useState<PowerPoint[]>([]);
  const [metric, setMetric] = useState<Metric>("cores");

  useEffect(() => {
    let active = true;
    if (hours === 24) {
      // Live snapshot, refreshed every 2s.
      const load = () => {
        invoke<PowerStat[]>("get_power_processes")
          .then((data) => { if (active) setStats(data); })
          .catch(() => {});
      };
      load();
      const timer = setInterval(load, 2000);
      return () => { active = false; clearInterval(timer); };
    } else {
      // Historical aggregate for the selected range.
      invoke<PowerStat[]>("get_power_totals_range", { hours })
        .then((data) => { if (active) setStats(data); })
        .catch(() => {});
      return () => { active = false; };
    }
  }, [hours]);

  useEffect(() => {
    if (selected === null) { setSeries([]); return; }
    let active = true;
    invoke<{ points: PowerPoint[] }>("get_power_series", { pid: selected, hours })
      .then((data) => { if (active) setSeries(data.points); })
      .catch(() => {});
    return () => { active = false; };
  }, [selected, hours]);

  const sorted = useMemo(() => {
    const arr = [...stats];
    const val = (p: PowerStat): number | string => {
      switch (sortKey) {
        case "name": return p.name.toLowerCase();
        case "cpuTime": return p.cpuTimeMs;
        case "cpuCores": return p.cpuCores;
        case "mem": return p.memBytes;
        case "integral": return p.memIntegral;
      }
    };
    arr.sort((a, b) => {
      const va = val(a); const vb = val(b);
      let cmp = typeof va === "string" && typeof vb === "string"
        ? va.localeCompare(vb)
        : (va as number) - (vb as number);
      return sortAsc ? cmp : -cmp;
    });
    return arr;
  }, [stats, sortKey, sortAsc]);

  const selectedStat = stats.find((s) => s.pid === selected) ?? null;

  const clickSort = (key: SortKey) => {
    setSortKey((k) => {
      if (k === key) { setSortAsc((v) => !v); return k; }
      setSortAsc(false);
      return key;
    });
  };
  const arrow = (key: SortKey) => sortKey === key ? (sortAsc ? " ↑" : " ↓") : "";

  return (
    <div className="power-view">
      <aside className="sidebar power-sidebar">
        <div className="side-title">{t.allProcesses} ({stats.length})</div>
        <div className="sort-bar">
          {([
            ["integral", t.memIntegral],
            ["cpuCores", hours === 24 ? t.cpuCores : t.avgCores],
            ["mem", hours === 24 ? t.memNow : t.avgMem],
            ["cpuTime", t.cpuTime],
            ["name", t.sortName],
          ] as [SortKey, string][]).map(([key, label]) => (
            <button key={key} className={`sort-btn ${sortKey === key ? "active" : ""}`} onClick={() => clickSort(key)}>
              {label}{arrow(key)}
            </button>
          ))}
        </div>
        <div className="proc-list">
          {sorted.map((s) => (
            <button key={s.pid} className={`proc-item ${selected === s.pid ? "active" : ""}`} onClick={() => setSelected(s.pid)}>
              <span className="proc-name" title={s.path || s.name}>{s.name}</span>
              <span className="proc-metrics">
                <span className="proc-bytes">{human(s.memBytes)}</span>
                <span className="proc-speed">
                  <span className="speed-up">{s.cpuCores.toFixed(2)} 核</span>
                  <span className="speed-down">{s.memIntegral.toFixed(0)} MB·s</span>
                </span>
              </span>
            </button>
          ))}
          {stats.length === 0 && <div className="empty">{t.noPowerData}</div>}
        </div>
      </aside>

      <main className="main">
        {selectedStat ? (
          <div className="detail">
            <div className="detail-head">
              <div className="detail-name">{selectedStat.name} <span className="pid-badge">PID {selectedStat.pid}</span></div>
              <div className="detail-path">{selectedStat.path || "-"}</div>
            </div>
            <div className="detail-stats">
              <div className="stat"><div className="stat-label">{t.cpuTime}</div><div className="stat-value">{(selectedStat.cpuTimeMs / 1000).toFixed(1)}s</div></div>
              <div className="stat"><div className="stat-label">{hours === 24 ? t.cpuCores : t.avgCores}</div><div className="stat-value up">{selectedStat.cpuCores.toFixed(2)}</div></div>
              <div className="stat"><div className="stat-label">{hours === 24 ? t.memNow : t.avgMem}</div><div className="stat-value down">{human(selectedStat.memBytes)}</div></div>
              <div className="stat"><div className="stat-label">{t.memIntegral}</div><div className="stat-value">{selectedStat.memIntegral.toFixed(0)} <span className="unit">{t.memIntegralUnit}</span></div></div>
            </div>
            <div className="metric-switch">
              <button className={metric === "cores" ? "active" : ""} onClick={() => setMetric("cores")}>{t.coresChart}</button>
              <button className={metric === "mem" ? "active" : ""} onClick={() => setMetric("mem")}>{t.memChart}</button>
              <button className={metric === "integral" ? "active" : ""} onClick={() => setMetric("integral")}>{t.integralChart}</button>
            </div>
            <PowerChart points={series} metric={metric} />
          </div>
        ) : (
          <div className="hint">{t.selectPowerHint}</div>
        )}
      </main>
    </div>
  );
}
