import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import SankeyView from "./SankeyView";
import MapView from "./MapView";
import SettingsView from "./SettingsView";
import { useI18n } from "./i18n";
import { useTheme } from "./theme";
import type { Proc, EtwStatus } from "./types";
import { human, shortLoc } from "./types";

type View = "detail" | "sankey" | "map" | "settings";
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

  useEffect(() => {
    const refresh = () => {
      invoke<Proc[]>("get_processes")
        .then((data) => {
          setProcs(data);
          setConnected(true);
        })
        .catch((e) => console.error("get_processes failed:", e));
      invoke<EtwStatus>("get_etw_status").then(setStatus).catch(() => {});
    };
    refresh();

    const unlistenPromise = listen<Proc[]>("traffic-update", (e) => {
      setProcs(e.payload);
      setConnected(true);
    });

    const timer = setInterval(refresh, 2000);
    return () => {
      unlistenPromise.then((f) => f());
      clearInterval(timer);
    };
  }, []);

  const totalTx = useMemo(() => procs.reduce((a, p) => a + p.tx, 0), [procs]);
  const totalRx = useMemo(() => procs.reduce((a, p) => a + p.rx, 0), [procs]);
  const selectedProc = procs.find((p) => p.pid === selected) ?? null;
  const connCount = useMemo(() => procs.reduce((a, p) => a + p.remotes.length, 0), [procs]);

  const sortedProcs = useMemo(() => {
    const arr = [...procs];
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
  }, [procs, sortKey, sortAsc]);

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
          <span className="tag">{t.today}</span>
          <span className={`status-dot ${status.running ? "ok" : "err"}`} />
          <span className="status-text">
            {status.running ? t.collecting(status.events_seen) : status.error ?? t.notStarted}
          </span>
        </div>
      </header>

      <div className="content">
        {view === "settings" ? (
          <SettingsView onBack={() => setView("detail")} />
        ) : (
        <>
        {view === "detail" && (
          <aside className="sidebar">
            <div className="side-title">{t.processes(procs.length)}</div>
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
                  <span className="proc-icon">{p.name.slice(0, 1).toUpperCase()}</span>
                  <span className="proc-name" title={p.path || p.name}>{p.name}</span>
                  <span className="proc-bytes">
                    {sortKey === "download" ? human(p.rx)
                      : sortKey === "upload" ? human(p.tx)
                      : human(p.tx + p.rx)}
                  </span>
                </button>
              ))}
              {procs.length === 0 && (
                <div className="empty">{t.waiting}{!connected && ` (${t.connecting})`}</div>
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
              <div className="summary-label">{t.connections}</div>
              <div className="summary-value">{connCount}</div>
            </div>
            <div className="summary-card">
              <div className="summary-label">{t.processCount}</div>
              <div className="summary-value">{procs.length}</div>
            </div>
          </div>

          {view === "detail" && (
            selectedProc ? <Detail proc={selectedProc} /> : (
              <div className="hint">
                {t.selectHint}
                <div className="hint-sub">{t.dataSource}</div>
              </div>
            )
          )}
          {view === "sankey" && <SankeyView procs={procs} />}
          {view === "map" && <MapView procs={procs} />}
        </main>
        </>
        )}
      </div>
    </div>
  );
}

type ConnSortKey = "name" | "state" | "time" | "location" | "upload" | "download" | "total";

function Detail({ proc }: { proc: Proc }) {
  const { t } = useI18n();
  const [blocked, setBlocked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [connSort, setConnSort] = useState<{ key: ConnSortKey; asc: boolean }>({
    key: "total",
    asc: false,
  });

  const sortedRemotes = useMemo(() => {
    const arr = [...proc.remotes];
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
  }, [proc.remotes, connSort]);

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
          <div className="stat-label">{t.connections}</div>
          <div className="stat-value">{proc.remotes.length}</div>
        </div>
      </div>
      <div className="section-title">
        {t.connDetail}
        <span className="sort-hint"> · {t.sortHint}</span>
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
        {sortedRemotes.map((r, i) => (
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
            <span className="conn-time">{formatTime(r.last_seen_ms)}</span>
            <span className="conn-loc" title={r.location ?? ""}>{r.location ? shortLoc(r.location) : "-"}</span>
            <span className="up">{human(r.tx)}</span>
            <span className="down">{human(r.rx)}</span>
            <span className="conn-total">{human(r.tx + r.rx)}</span>
          </div>
        ))}
        {proc.remotes.length === 0 && <div className="empty">{t.noConn}</div>}
      </div>
    </div>
  );
}

export default App;
