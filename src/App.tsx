import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import SankeyView from "./SankeyView";
import MapView from "./MapView";
import SettingsView from "./SettingsView";
import PowerView from "./PowerView";
import TrendView, { type TrafficPoint } from "./TrendView";
import ProcIcon from "./ProcIcon";
import { useI18n } from "./i18n";
import { useTheme } from "./theme";
import type { Proc, EtwStatus } from "./types";
import { human, shortLoc } from "./types";

type View = "detail" | "sankey" | "map" | "power" | "settings";
type SortKey = "name" | "traffic" | "download" | "upload" | "total";

function App() {
  const { t, lang, setLang } = useI18n();
  const { theme, toggle } = useTheme();
  const [procs, setProcs] = useState<Proc[]>([]);
  const [selected, setSelected] = useState<number | null>(null);
  const [status, setStatus] = useState<EtwStatus>({
    running: false,
    error: null,
    events_seen: 0,
  });
  const [connected, setConnected] = useState(false);
  const [view, setView] = useState<View>("detail");
  const [sortKey, setSortKey] = useState<SortKey>("total");
  const [sortAsc, setSortAsc] = useState(false);
  const [hours, setHours] = useState<number>(24); // 24 / 72 / 168
  const [series, setSeries] = useState<TrafficPoint[]>([]);
  const [bucketMs, setBucketMs] = useState<number>(5 * 60 * 1000);
  const [rangeTotals, setRangeTotals] = useState<{ pid: number; name: string; up: number; down: number }[]>([]);
  const [speed, setSpeed] = useState<{ up: number; down: number }>({ up: 0, down: 0 });
  const [procSpeeds, setProcSpeeds] = useState<Map<number, { up: number; down: number }>>(new Map());
  const [search, setSearch] = useState("");
  const [procListMode, setProcListMode] = useState<"online" | "history">("online");
  const [historyProcs, setHistoryProcs] = useState<Proc[]>([]);
  // Per-PID previous cumulative totals + last computed speed.
  const speedRef = useRef<Map<number, { tx: number; rx: number; ts: number }>>(new Map());
  const speedValuesRef = useRef<Map<number, { up: number; down: number }>>(new Map());

  const applyProcs = (data: Proc[]) => {
    // Compute per-process speed from cumulative totals between snapshots.
    // traffic-update events and the 2s poll arrive close together, so only
    // recompute when the elapsed time is large enough; otherwise keep the
    // previous speed to avoid flicker to zero.
    const now = Date.now();
    const refs = speedRef.current;
    const values = speedValuesRef.current;
    const next = new Map<number, { up: number; down: number }>();
    let totalUp = 0;
    let totalDown = 0;
    for (const p of data) {
      const prev = refs.get(p.pid);
      let speed = values.get(p.pid) ?? { up: 0, down: 0 };
      if (prev) {
        const dt = (now - prev.ts) / 1000;
        if (dt >= 0.5) {
          speed = {
            up: Math.max(0, (p.tx - prev.tx) / dt),
            down: Math.max(0, (p.rx - prev.rx) / dt),
          };
          refs.set(p.pid, { tx: p.tx, rx: p.rx, ts: now });
        }
      } else {
        refs.set(p.pid, { tx: p.tx, rx: p.rx, ts: now });
      }
      values.set(p.pid, speed);
      next.set(p.pid, speed);
      totalUp += speed.up;
      totalDown += speed.down;
    }
    // Drop stale PIDs that no longer appear.
    const live = new Set(data.map((p) => p.pid));
    for (const pid of refs.keys()) {
      if (!live.has(pid)) { refs.delete(pid); values.delete(pid); }
    }
    setProcSpeeds(next);
    setSpeed({ up: totalUp, down: totalDown });
    setProcs(data);
    setConnected(true);
  };

  useEffect(() => {
    const refresh = () => {
      invoke<Proc[]>("get_processes")
        .then((data) => applyProcs(data))
        .catch((e) => console.error("get_processes failed:", e));
      invoke<EtwStatus>("get_etw_status").then(setStatus).catch(() => {});
    };
    refresh();

    const unlistenPromise = listen<Proc[]>("traffic-update", (e) => {
      applyProcs(e.payload);
    });

    const timer = setInterval(refresh, 2000);
    return () => {
      unlistenPromise.then((f) => f());
      clearInterval(timer);
    };
  }, []);

  // Load historical aggregate data when the time range changes. Also refresh
  // periodically so "today" totals keep advancing from the database.
  useEffect(() => {
    let active = true;
    const load = () => {
      invoke<{ points: TrafficPoint[]; bucketMs: number }>("get_traffic_series", { hours })
        .then((data) => {
          if (!active) return;
          setSeries(data.points);
          setBucketMs(data.bucketMs);
        })
        .catch(() => {});
      invoke<{ pid: number; name: string; up: number; down: number }[]>("get_totals_range", { hours })
        .then((data) => { if (active) setRangeTotals(data); })
        .catch(() => {});
    };
    load();
    const timer = setInterval(load, 10000);
    return () => { active = false; clearInterval(timer); };
  }, [hours]);

  // Load all historical processes (including exited ones) when history mode.
  useEffect(() => {
    if (procListMode !== "history") return;
    let active = true;
    invoke<Proc[]>("get_historical_processes")
      .then((data) => { if (active) setHistoryProcs(data); })
      .catch(() => {});
    return () => { active = false; };
  }, [procListMode]);

  // Merge persisted DB totals into each process's live stats: on restart the
  // DB value survives while live resets to 0; while running the live value
  // advances between DB refreshes. Speed still uses the raw live values.
  const displayProcs = useMemo(() => {
    if (procListMode === "history") {
      return historyProcs.map((p) => ({ ...p, remotes: p.remotes ?? [] }));
    }
    const db = new Map(rangeTotals.map((r) => [r.pid, r]));
    return procs.map((p) => {
      const r = db.get(p.pid);
      // Guard against PID reuse: only merge DB totals when the process name
      // matches, otherwise a recycled PID would inherit a stale process's data.
      return r && r.name === p.name
        ? { ...p, tx: Math.max(p.tx, r.up), rx: Math.max(p.rx, r.down) }
        : p;
    });
  }, [procs, rangeTotals, procListMode, historyProcs]);

  const totalTx = useMemo(() => displayProcs.reduce((a, p) => a + p.tx, 0), [displayProcs]);
  const totalRx = useMemo(() => displayProcs.reduce((a, p) => a + p.rx, 0), [displayProcs]);
  const selectedProc = displayProcs.find((p) => p.pid === selected) ?? null;
  const connCount = useMemo(() => displayProcs.reduce((a, p) => a + p.remotes.length, 0), [displayProcs]);

  const sortedProcs = useMemo(() => {
    const q = search.trim().toLowerCase();
    const arr = displayProcs.filter((p) => !q || p.name.toLowerCase().includes(q) || p.path.toLowerCase().includes(q));
    const val = (p: Proc): number | string => {
      switch (sortKey) {
        case "name": return p.name.toLowerCase();
        case "download": return p.rx;
        case "upload": return p.tx;
        case "traffic":
        case "total": return p.tx + p.rx;
      }
    };
    arr.sort((a, b) => {
      const va = val(a);
      const vb = val(b);
      let cmp = 0;
      if (typeof va === "string" && typeof vb === "string") {
        cmp = va.localeCompare(vb);
      } else {
        cmp = (va as number) - (vb as number);
      }
      return sortAsc ? cmp : -cmp;
    });
    return arr;
  }, [displayProcs, sortKey, sortAsc, search]);

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <span className="brand-mark">◉</span>
          <span>{t.appTitle}</span>
        </div>
        <nav className="view-tabs">
          <button className={view === "detail" ? "active" : ""} onClick={() => setView("detail")}>{t.tabDetail}</button>
          <button className={view === "sankey" ? "active" : ""} onClick={() => setView("sankey")}>{t.tabSankey}</button>
          <button className={view === "map" ? "active" : ""} onClick={() => setView("map")}>{t.tabMap}</button>
          <button className={view === "power" ? "active" : ""} onClick={() => setView("power")}>{t.tabPower}</button>
        </nav>
        <div className="lang-switch" title={t.langLabel}>
          <button className={lang === "zh" ? "active" : ""} onClick={() => setLang("zh")}>{t.zhName}</button>
          <button className={lang === "en" ? "active" : ""} onClick={() => setLang("en")}>{t.enName}</button>
        </div>
        <div className="theme-switch" title={t.themeLabel}>
          <button className={theme === "light" ? "active" : ""} onClick={() => theme !== "light" && toggle()}>☀ {t.themeLight}</button>
          <button className={theme === "dark" ? "active" : ""} onClick={() => theme !== "dark" && toggle()}>☾ {t.themeDark}</button>
        </div>
        <div className="topbar-right">
          <button
            className={`settings-btn-top ${view === "settings" ? "active" : ""}`}
            title={t.settings}
            onClick={() => setView(view === "settings" ? "detail" : "settings")}
          >⚙ {t.settings}</button>
          <div className="range-switch">
            <button className={hours === 24 ? "active" : ""} onClick={() => setHours(24)}>{t.today}</button>
            <button className={hours === 72 ? "active" : ""} onClick={() => setHours(72)}>{t.last3d}</button>
            <button className={hours === 168 ? "active" : ""} onClick={() => setHours(168)}>{t.last7d}</button>
          </div>
          <span className={`status-dot ${status.running ? "ok" : "err"}`} />
          <span className="status-text">
            {status.running ? t.collecting(status.events_seen) : status.error ?? t.notStarted}
          </span>
        </div>
      </header>

      <div className="content">
        {view === "settings" ? (
          <SettingsView onBack={() => setView("detail")} />
        ) : view === "power" ? (
          <PowerView hours={hours} />
        ) : (
        <>
        {view === "detail" && (
          <aside className="sidebar">
            <div className="side-title">{t.processes(procs.length)}</div>
            <div className="proc-mode-switch">
              <button className={procListMode === "online" ? "active" : ""} onClick={() => setProcListMode("online")}>{t.onlineProcesses}</button>
              <button className={procListMode === "history" ? "active" : ""} onClick={() => setProcListMode("history")}>{t.historyProcesses}</button>
            </div>
            <div className="search-box">
              <input
                type="text"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t.searchProc}
                aria-label={t.searchProc}
              />
            </div>
            <div className="sort-bar">
              <span className="sort-label">{t.sortBy}</span>
              {([
                ["name", t.sortName],
                ["traffic", t.sortTraffic],
                ["download", t.sortDownload],
                ["upload", t.sortUpload],
                ["total", t.sortTotal],
              ] as [SortKey, string][]).map(([key, label]) => (
                <button
                  key={key}
                  className={`sort-btn ${sortKey === key ? "active" : ""}`}
                  onClick={() => setSortKey(key)}
                >{label}</button>
              ))}
              <button
                className="sort-dir"
                onClick={() => setSortAsc((v) => !v)}
                title={sortAsc ? t.sortAsc : t.sortDesc}
              >{sortAsc ? "↑" : "↓"}</button>
            </div>
            <div className="proc-list">
              {sortedProcs.map((p) => (
                <button
                  key={p.pid}
                  className={`proc-item ${selected === p.pid ? "active" : ""}`}
                  onClick={() => setSelected(p.pid)}
                >
                  <ProcIcon name={p.name} path={p.path} />
                  <span className="proc-name" title={p.path || p.name}>{p.name}</span>
                  <span className="proc-metrics">
                    <span className="proc-bytes">
                      {sortKey === "download" ? human(p.rx)
                        : sortKey === "upload" ? human(p.tx)
                        : human(p.tx + p.rx)}
                    </span>
                    <span className="proc-speed">
                      {procListMode === "history" ? (
                        <span className="speed-last">{t.lastActive} {p.last_seen_ms ? new Date(p.last_seen_ms).toLocaleDateString() : "-"}</span>
                      ) : (
                        <>
                          <span className="speed-up">↑{human(procSpeeds.get(p.pid)?.up ?? 0)}/s</span>
                          <span className="speed-down">↓{human(procSpeeds.get(p.pid)?.down ?? 0)}/s</span>
                        </>
                      )}
                    </span>
                  </span>
                </button>
              ))}
              {displayProcs.length > 0 && sortedProcs.length === 0 && (
                <div className="empty">{t.noMatch}</div>
              )}
              {displayProcs.length === 0 && (
                <div className="empty">{procListMode === "history" ? t.noHistoryData : t.waiting}{!connected && ` (${t.connecting})`}</div>
              )}
            </div>
          </aside>
        )}

        <main className={`main ${view !== "detail" ? "main-full" : ""}`}>
          <div className="summary">
            <div className="summary-card">
              <div className="summary-label">{t.totalUp}</div>
              <div className="summary-value up">{human(totalTx)}</div>
            </div>
            <div className="summary-card">
              <div className="summary-label">{t.totalDown}</div>
              <div className="summary-value down">{human(totalRx)}</div>
            </div>
            <div className="summary-card">
              <div className="summary-label">{t.speedUp}</div>
              <div className="summary-value up">{human(speed.up)}/s</div>
            </div>
            <div className="summary-card">
              <div className="summary-label">{t.speedDown}</div>
              <div className="summary-value down">{human(speed.down)}/s</div>
            </div>
            <div className="summary-card">
              <div className="summary-label">{t.connections}</div>
              <div className="summary-value">{connCount}</div>
            </div>
            <div className="summary-card">
              <div className="summary-label">{t.processCount}</div>
              <div className="summary-value">{procs.length}</div>
            </div>
          </div>

          {view === "detail" && <TrendView points={series} bucketMs={bucketMs} />}

          {view === "detail" && (
            selectedProc ? <Detail proc={selectedProc} hours={hours} isHistory={procListMode === "history"} speed={procSpeeds.get(selectedProc.pid) ?? { up: 0, down: 0 }} /> : (
              <div className="hint">
                {t.selectHint}
                <div className="hint-sub">{t.dataSource}</div>
              </div>
            )
          )}
          {view === "sankey" && <SankeyView procs={displayProcs} />}
          {view === "map" && <MapView procs={displayProcs} />}
        </main>
        </>
        )}
      </div>
    </div>
  );
}

type ConnSortKey = "name" | "state" | "time" | "location" | "upload" | "download" | "total";

function Detail({ proc, hours, isHistory, speed }: { proc: Proc; hours: number; isHistory: boolean; speed: { up: number; down: number } }) {
  const { t } = useI18n();
  const [blocked, setBlocked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [procSeries, setProcSeries] = useState<TrafficPoint[]>([]);
  const [procBucket, setProcBucket] = useState<number>(5 * 60 * 1000);
  const [connTab, setConnTab] = useState<"live" | "history">("live");
  const [connHistory, setConnHistory] = useState<{ ip: string; port: number; started_at: number; ended_at: number | null; tx: number; rx: number; domain: string | null; location: string | null }[]>([]);
  const [connStats, setConnStats] = useState<{ count: number; avgSec: number; maxSec: number }>({ count: 0, avgSec: 0, maxSec: 0 });
  const [connSort, setConnSort] = useState<{ key: ConnSortKey; asc: boolean }>({
    key: "total",
    asc: false,
  });
  const [connSearch, setConnSearch] = useState("");

  const sortedRemotes = useMemo(() => {
    const q = connSearch.trim().toLowerCase();
    let arr = proc.remotes.filter((r) =>
      !q ||
      (r.domain ?? "").toLowerCase().includes(q) ||
      r.ip.toLowerCase().includes(q) ||
      (r.location ?? "").toLowerCase().includes(q)
    );
    arr = [...arr];
    const val = (r: (typeof proc.remotes)[number]): string | number => {
      switch (connSort.key) {
        case "name": return (r.domain ?? r.ip).toLowerCase();
        case "state": return r.state;
        case "time": return r.last_seen_ms;
        case "location": return (r.location ?? "").toLowerCase();
        case "upload": return r.tx;
        case "download": return r.rx;
        case "total": return r.tx + r.rx;
      }
    };
    arr.sort((a, b) => {
      const va = val(a);
      const vb = val(b);
      let cmp = 0;
      if (typeof va === "string" && typeof vb === "string") {
        cmp = va.localeCompare(vb);
      } else {
        cmp = (va as number) - (vb as number);
      }
      return connSort.asc ? cmp : -cmp;
    });
    return arr;
  }, [proc.remotes, connSort, connSearch]);

  const clickSort = (key: ConnSortKey) => {
    setConnSort((s) =>
      s.key === key ? { key, asc: !s.asc } : { key, asc: false }
    );
  };

  const sortArrow = (key: ConnSortKey) =>
    connSort.key === key ? (connSort.asc ? " ↑" : " ↓") : "";

  const formatTime = (ms: number) => {
    if (!ms) return "-";
    const d = new Date(ms);
    return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}:${String(d.getSeconds()).padStart(2, "0")}`;
  };

  const formatDuration = (first: number, last: number) => {
    if (!first || !last) return "-";
    const sec = Math.max(0, Math.round((last - first) / 1000));
    if (sec < 60) return `${sec}s`;
    if (sec < 3600) return `${Math.floor(sec / 60)}m${sec % 60}s`;
    return `${Math.floor(sec / 3600)}h${Math.floor((sec % 3600) / 60)}m`;
  };

  // Only two visual states: green dot = connected/connecting, gray dot = closed.
  const isActiveState = (s: string) => s === "connecting" || s === "established" || s === "udp";

  // Infer the protocol from the remote port (and UDP state).
  const connectionType = (port: number, state: string): string => {
    if (state === "udp") return port === 443 ? "QUIC" : "UDP";
    switch (port) {
      case 80:
      case 8080:
      case 8000:
      case 8888:
      case 3000:
      case 5000:
        return "HTTP";
      case 443:
        return "HTTPS";
      case 22:
        return "SSH";
      case 21:
        return "FTP";
      case 25:
      case 465:
      case 587:
        return "SMTP";
      case 53:
        return "DNS";
      case 3306:
        return "MySQL";
      case 5432:
        return "PostgreSQL";
      case 6379:
        return "Redis";
      case 3389:
        return "RDP";
      default:
        return "TCP";
    }
  };

  useEffect(() => {
    let active = true;
    if (proc.path) {
      invoke<boolean>("is_blocked", { path: proc.path })
        .then((v) => { if (active) setBlocked(v); })
        .catch(() => {});
    }
    return () => { active = false; };
  }, [proc.path]);

  useEffect(() => {
    let active = true;
    invoke<{ points: TrafficPoint[]; bucketMs: number }>("get_process_series", { pid: proc.pid, hours })
      .then((data) => {
        if (!active) return;
        setProcSeries(data.points);
        setProcBucket(data.bucketMs);
      })
      .catch(() => {});
    return () => { active = false; };
  }, [proc.pid, hours]);

  // Load connection history + duration stats for this process.
  useEffect(() => {
    let active = true;
    invoke<{ ip: string; port: number; started_at: number; ended_at: number | null; tx: number; rx: number; domain: string | null; location: string | null }[]>("get_connection_history", { pid: proc.pid })
      .then((data) => { if (active) setConnHistory(data); })
      .catch(() => {});
    invoke<{ count: number; avgSec: number; maxSec: number }>("get_connection_stats", { pid: proc.pid })
      .then((data) => { if (active) setConnStats(data); })
      .catch(() => {});
    return () => { active = false; };
  }, [proc.pid]);

  // When viewing a historical process, default to the history tab.
  useEffect(() => {
    setConnTab(isHistory ? "history" : "live");
  }, [isHistory, proc.pid]);

  const toggleBlock = async () => {
    if (!proc.path || busy) return;
    if (!blocked && !window.confirm(t.blockConfirm(proc.name))) return;
    setBusy(true);
    try {
      if (blocked) {
        await invoke("unblock_process", { path: proc.path });
        setBlocked(false);
      } else {
        await invoke("block_process", { path: proc.path });
        setBlocked(true);
      }
    } catch {
      window.alert(t.blockFailed);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="detail">
      <div className="detail-head">
        <div className="detail-name">
          {proc.name}
          {proc.path && (
            <button
              className={`block-btn ${blocked ? "is-blocked" : ""}`}
              onClick={toggleBlock}
              disabled={busy}
            >{blocked ? t.unblock : t.block}</button>
          )}
        </div>
        <div className="detail-path">{proc.path || `PID ${proc.pid}`}</div>
        {blocked && <div className="blocked-banner">{t.blockedBanner}</div>}
      </div>
      <div className="detail-stats">
        <div className="stat">
          <div className="stat-label">{t.upData}</div>
          <div className="stat-value up">{human(proc.tx)}</div>
        </div>
        <div className="stat">
          <div className="stat-label">{t.downData}</div>
          <div className="stat-value down">{human(proc.rx)}</div>
        </div>
        <div className="stat">
          <div className="stat-label">{t.speedUp}</div>
          <div className="stat-value up">{human(speed.up)}/s</div>
        </div>
        <div className="stat">
          <div className="stat-label">{t.speedDown}</div>
          <div className="stat-value down">{human(speed.down)}/s</div>
        </div>
        <div className="stat">
          <div className="stat-label">{t.connections}</div>
          <div className="stat-value">{proc.remotes.length}</div>
        </div>
        <div className="stat">
          <div className="stat-label">{t.avgDuration}</div>
          <div className="stat-value">{connStats.count > 0 ? formatDuration(0, connStats.avgSec * 1000) : "-"}</div>
        </div>
        <div className="stat">
          <div className="stat-label">{t.maxDuration}</div>
          <div className="stat-value">{connStats.count > 0 ? formatDuration(0, connStats.maxSec * 1000) : "-"}</div>
        </div>
      </div>
      <TrendView points={procSeries} bucketMs={procBucket} title={t.procTrend} />
      <div className="section-title">
        {t.connDetail}
        <div className="conn-tab-switch">
          <button className={connTab === "live" ? "active" : ""} onClick={() => setConnTab("live")}>{t.liveConnections}</button>
          <button className={connTab === "history" ? "active" : ""} onClick={() => setConnTab("history")}>{t.connHistory}</button>
        </div>
        <input
          className="conn-search"
          type="text"
          value={connSearch}
          onChange={(e) => setConnSearch(e.target.value)}
          placeholder={t.searchConn}
          aria-label={t.searchConn}
        />
      </div>
      <div className="conn-table">
        <div className="conn-row conn-header">
          <button className="conn-sort" onClick={() => clickSort("name")}>{t.colName}{sortArrow("name")}</button>
          <button className="conn-sort" onClick={() => clickSort("state")}>{t.colState}{sortArrow("state")}</button>
          <button className="conn-sort" onClick={() => clickSort("time")}>{t.colTime}{sortArrow("time")}</button>
          <button className="conn-sort" onClick={() => clickSort("location")}>{t.colLocation}{sortArrow("location")}</button>
          <button className="conn-sort" onClick={() => clickSort("upload")}>{t.colUp}{sortArrow("upload")}</button>
          <button className="conn-sort" onClick={() => clickSort("download")}>{t.colDown}{sortArrow("download")}</button>
          <button className="conn-sort" onClick={() => clickSort("total")}>{t.sortTotal}{sortArrow("total")}</button>
        </div>
        {connTab === "history" ? (
          connHistory.length === 0 ? (
            <div className="empty">{t.noHistoryData}</div>
          ) : (
            connHistory.map((c, i) => (
              <div className="conn-row" key={`hist-${c.ip}:${c.port}:${c.started_at}:${i}`}>
                <span className="conn-ip">
                  <div className="conn-domain">{c.domain ?? c.ip}</div>
                  <div className="conn-addr">{c.domain ? `${c.ip}:${c.port}` : `:${c.port}`}</div>
                </span>
                <span className="conn-state inactive" title={t.stClosed}><i className="conn-state-dot" /></span>
                <span className="conn-time" title={`${formatTime(c.started_at)} → ${c.ended_at ? formatTime(c.ended_at) : "-"}`}>
                  {formatTime(c.started_at)}
                  <div className="conn-duration">{c.ended_at ? formatDuration(c.started_at, c.ended_at) : "-"}</div>
                </span>
                <span className="conn-loc" title={c.location ?? ""}>{c.location ? shortLoc(c.location) : "-"}</span>
                <span className="up">{human(c.tx)}</span>
                <span className="down">{human(c.rx)}</span>
                <span className="conn-total">{human(c.tx + c.rx)}</span>
              </div>
            ))
          )
        ) : sortedRemotes.map((r, i) => (
          <div className="conn-row" key={`${r.ip}:${r.port}:${i}`}>
            <span className="conn-ip">
              <div className="conn-domain">{r.domain ?? r.ip}</div>
              <div className="conn-addr">
                {r.domain ? `${r.ip}:${r.port}` : `:${r.port}`}
                <span className={`conn-proto ${connectionType(r.port, r.state).toLowerCase()}`}>
                  {connectionType(r.port, r.state)}
                </span>
              </div>
            </span>
            <span
              className={`conn-state ${isActiveState(r.state) ? "active" : "inactive"}`}
              title={isActiveState(r.state) ? t.stConnecting : t.stClosed}
            >
              <i className="conn-state-dot" />
            </span>
            <span
              className="conn-time"
              title={`首次 ${formatTime(r.first_seen_ms)} · 持续 ${formatDuration(r.first_seen_ms, r.last_seen_ms)}`}
            >
              {formatTime(r.last_seen_ms)}
              <div className="conn-duration">{formatDuration(r.first_seen_ms, r.last_seen_ms)}</div>
            </span>
            <span className="conn-loc" title={r.location ?? ""}>{r.location ? shortLoc(r.location) : "-"}</span>
            <span className="up">{human(r.tx)}</span>
            <span className="down">{human(r.rx)}</span>
            <span className="conn-total">{human(r.tx + r.rx)}</span>
          </div>
        ))}
        {connTab === "live" && proc.remotes.length > 0 && sortedRemotes.length === 0 && <div className="empty">{t.noMatch}</div>}
        {connTab === "live" && proc.remotes.length === 0 && <div className="empty">{t.noConn}</div>}
      </div>
    </div>
  );
}

export default App;
