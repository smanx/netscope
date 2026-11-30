import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { isEnabled, enable, disable } from "@tauri-apps/plugin-autostart";
import { useI18n, type Dict } from "./i18n";
import { human } from "./types";

type GeoInfo = {
  loaded: boolean;
  fileExists: boolean;
  size: number;
  path: string;
};

type BlockRule = { path: string; rule_name: string; blocked: boolean };

/** Structured message so it re-translates when the language changes. */
type Msg =
  | { kind: "installing" }
  | { kind: "progress"; pct: number }
  | { kind: "ok"; which: "updated" | "removed" }
  | { kind: "error"; detail: string };

/** Turn a backend "code|detail" error into a localized message. */
function localizeError(raw: string, t: Dict): string {
  const [code, detail = ""] = raw.split("|");
  const byCode: Record<string, string> = {
    file_not_found: t.errFileNotFound,
    bad_format: t.errBadFormat,
    network: t.errNetwork,
    http: t.errHttp,
    too_small: t.errTooSmall,
    io: t.errIo,
    load_failed: t.errLoadFailed,
    no_file: t.errNoFile,
  };
  const base = byCode[code] ?? t.errUnknown;
  // Append technical detail (e.g. "HTTP 404", OS error) when present.
  return detail ? `${base}（${detail}）` : base;
}

function renderMsg(m: Msg, t: Dict): string {
  switch (m.kind) {
    case "installing":
      return t.geoInstalling;
    case "progress":
      return t.geoProgress(m.pct);
    case "ok":
      return `✓ ${m.which === "updated" ? t.geoUpdateOk : t.geoRemoved}`;
    case "error":
      return `✗ ${t.geoUpdateFailed}：${localizeError(m.detail, t)}`;
  }
}

export default function SettingsView({ onBack }: { onBack: () => void }) {
  const { t } = useI18n();
  const [geo, setGeo] = useState<GeoInfo>({
    loaded: false,
    fileExists: false,
    size: 0,
    path: "",
  });
  const [msg, setMsg] = useState<Msg | null>(null);
  const [busy, setBusy] = useState(false);
  const [blockRules, setBlockRules] = useState<BlockRule[]>([]);
  const [ruleMsg, setRuleMsg] = useState("");
  const [autoStart, setAutoStart] = useState(false);

  const refresh = useCallback(() => {
    invoke<GeoInfo>("get_geo_info")
      .then(setGeo)
      .catch((e) => setMsg({ kind: "error", detail: String(e) }));
    invoke<BlockRule[]>("list_blocked")
      .then(setBlockRules)
      .catch(() => {});
  }, []);

  useEffect(() => {
    refresh();
    isEnabled().then(setAutoStart).catch(() => {});
  }, [refresh]);

  // Live download progress from the backend.
  useEffect(() => {
    const unlistenPromise = listen<{ downloaded: number; total: number }>(
      "geo-download-progress",
      (e) => {
        const { downloaded, total } = e.payload;
        if (total > 0) {
          const pct = Math.min(100, Math.round((downloaded / total) * 100));
          setMsg({ kind: "progress", pct });
        }
      },
    );
    return () => {
      unlistenPromise.then((f) => f());
    };
  }, []);

  const onInstall = async () => {
    try {
      setBusy(true);
      setMsg({ kind: "installing" });
      await invoke<boolean>("download_geo_database");
      setMsg({ kind: "ok", which: "updated" });
      refresh();
    } catch (err) {
      setMsg({ kind: "error", detail: String(err) });
      console.error("download_geo_database failed:", err);
    } finally {
      setBusy(false);
    }
  };

  const onManualUpdate = async () => {
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: "IP Database", extensions: ["xdb"] }],
      });
      if (!selected || typeof selected !== "string") return;
      if (geo.fileExists && !window.confirm(t.geoInstallConfirm)) return;
      setBusy(true);
      setMsg({ kind: "installing" });
      await invoke<boolean>("import_geo_database", { path: selected });
      setMsg({ kind: "ok", which: "updated" });
      refresh();
    } catch (err) {
      setMsg({ kind: "error", detail: String(err) });
      console.error("import_geo_database failed:", err);
    } finally {
      setBusy(false);
    }
  };

  const onRemove = async () => {
    if (!window.confirm(t.geoRemoveConfirm)) return;
    try {
      await invoke("remove_geo_database");
      setMsg({ kind: "ok", which: "removed" });
      refresh();
    } catch (err) {
      setMsg({ kind: "error", detail: String(err) });
      console.error("remove_geo_database failed:", err);
    }
  };

  const onUnblockRule = async (ruleName: string) => {
    if (!window.confirm(t.unblockRuleConfirm)) return;
    try {
      await invoke("remove_block_rule", { ruleName });
      setRuleMsg(t.ruleRemoved);
      refresh();
    } catch (err) {
      setMsg({ kind: "error", detail: String(err) });
    }
  };

  const onToggleAutoStart = async () => {
    try {
      if (autoStart) {
        await disable();
        setAutoStart(false);
      } else {
        await enable();
        setAutoStart(true);
      }
    } catch (e) {
      setMsg({ kind: "error", detail: String(e) });
    }
  };

  return (
    <div className="settings-view">
      <div className="settings-header">
        <button className="settings-back" onClick={onBack}>← {t.backToMain}</button>
        <h1>{t.settingsTitle}</h1>
      </div>

      <div className="settings-section">
        <h2>{t.geoSection}</h2>
        <p className="settings-desc">{t.geoSectionDesc}</p>

        <div className="settings-card">
          <div className="settings-row">
            <span className="settings-label">{t.geoLoadedState}</span>
            <span className={`settings-badge ${geo.loaded ? "ok" : "missing"}`}>
              {geo.loaded ? t.geoLoadedState : t.geoUnloaded}
            </span>
          </div>
          <div className="settings-row">
            <span className="settings-label">{t.geoFilePresent}</span>
            <span className={geo.fileExists ? "settings-ok" : "settings-muted"}>
              {geo.fileExists ? t.geoFilePresent : t.geoFileAbsent}
              {geo.size > 0 && ` · ${t.geoSize} ${human(geo.size)}`}
            </span>
          </div>
          {geo.path && (
            <div className="settings-row">
              <span className="settings-label">{t.geoPath}</span>
              <span className="settings-path">{geo.path}</span>
            </div>
          )}

          <div className="settings-actions">
            <button className="settings-btn primary" onClick={onInstall} disabled={busy}>
              {t.geoInstall}
            </button>
            <button className="settings-btn" onClick={onManualUpdate} disabled={busy}>
              {t.geoManualUpdate}
            </button>
            <button className="settings-btn danger" onClick={onRemove} disabled={busy || !geo.fileExists}>
              {t.geoRemove}
            </button>
          </div>
          {msg && (
            <div className={`settings-msg ${msg.kind === "error" ? "err" : ""}`}>
              {renderMsg(msg, t)}
            </div>
          )}
          <div className="settings-hint">{t.downloadHint}</div>
        </div>
      </div>

      <div className="settings-section">
        <h2>{t.firewallSection}</h2>
        <p className="settings-desc">{t.firewallDesc}</p>
        <div className="settings-card">
          {blockRules.length === 0 ? (
            <div className="settings-muted">{t.firewallEmpty}</div>
          ) : (
            <div className="rule-list">
              {blockRules.map((r) => {
                // rule_name = "NetScope Block: <path with underscores>"
                const display = r.rule_name.replace(/^NetScope Block: /, "").replace(/_/g, "\\");
                return (
                  <div className="rule-row" key={r.rule_name}>
                    <span className="rule-path" title={r.rule_name}>{display}</span>
                    <button
                      className="settings-btn danger"
                      onClick={() => onUnblockRule(r.rule_name)}
                    >{t.unblockRule}</button>
                  </div>
                );
              })}
            </div>
          )}
          {ruleMsg && <div className="settings-msg">✓ {ruleMsg}</div>}
        </div>
      </div>

      <div className="settings-section">
        <h2>{t.startupSection}</h2>
        <div className="settings-card">
          <div className="settings-row">
            <div>
              <div className="settings-label">{t.autoStart}</div>
              <div className="settings-hint">{t.autoStartDesc}</div>
            </div>
            <button
              className={`settings-btn ${autoStart ? "primary" : ""}`}
              onClick={onToggleAutoStart}
            >{autoStart ? "ON" : "OFF"}</button>
          </div>
        </div>
      </div>
    </div>
  );
}
