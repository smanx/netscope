import { useEffect, useMemo, useRef, useState } from "react";
import type { Proc } from "./types";
import { human, shortLoc } from "./types";
import { useI18n } from "./i18n";

const NODE_H = 42;
const GAP = 10;
const PAD_Y = 16;

// Group (circle) metrics
const IP_ROW_H = 26;
const IP_ROW_GAP = 4;
const GROUP_PAD = 8;
const GROUP_GAP = 12;
const MAX_IPS_PER_GROUP = 8;

type IpItem = { key: string; label: string; bytes: number };
type Endpoint = IpItem & { loc: string | null };

type Group = {
  location: string;
  ips: IpItem[];
  bytes: number;
  h: number;
  y: number;
};

/** Vertical positions for a column of fixed-height nodes, centered. */
function columnYs(count: number, height: number): number[] {
  const total = count * NODE_H + Math.max(0, count - 1) * GAP;
  const start = Math.max(PAD_Y, (height - total) / 2);
  return Array.from({ length: count }, (_, i) => start + i * (NODE_H + GAP));
}

function groupHeight(ipCount: number): number {
  const n = Math.min(ipCount, MAX_IPS_PER_GROUP);
  return GROUP_PAD * 2 + n * IP_ROW_H + Math.max(0, n - 1) * IP_ROW_GAP;
}

export default function SankeyView({ procs }: { procs: Proc[] }) {
  const { t } = useI18n();
  const canvasRef = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 700, h: 560 });
  const [selectedPid, setSelectedPid] = useState<number | null>(null);

  useEffect(() => {
    const el = canvasRef.current;
    if (!el) return;
    const update = () => setSize({ w: el.clientWidth, h: el.clientHeight });
    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const sortedProcs = useMemo(() => {
    return [...procs]
      .map((p) => ({ proc: p, bytes: p.remotes.reduce((a, r) => a + r.tx + r.rx, 0) }))
      .filter((x) => x.bytes > 0)
      .sort((a, b) => b.bytes - a.bytes);
  }, [procs]);

  const selected = useMemo(() => {
    const found = sortedProcs.find((x) => x.proc.pid === selectedPid);
    return (found ?? sortedProcs[0])?.proc ?? null;
  }, [sortedProcs, selectedPid]);

  const selectedBytes = useMemo(
    () => (selected ? selected.remotes.reduce((a, r) => a + r.tx + r.rx, 0) : 0),
    [selected],
  );

  // All endpoints of the selected process, aggregated by domain/ip.
  const endpoints = useMemo<Endpoint[]>(() => {
    if (!selected) return [];
    const map = new Map<string, { bytes: number; loc: string | null }>();
    for (const r of selected.remotes) {
      const key = r.domain ?? r.ip;
      const prev = map.get(key) ?? { bytes: 0, loc: r.location };
      prev.bytes += r.tx + r.rx;
      map.set(key, prev);
    }
    return [...map.entries()]
      .sort((a, b) => b[1].bytes - a[1].bytes)
      .map(([key, v]) => ({ key, label: key, bytes: v.bytes, loc: v.loc }));
  }, [selected]);

  // Endpoints grouped by location (each group becomes one circle).
  const groupsBase = useMemo<Group[]>(() => {
    if (!selected) return [];
    const map = new Map<string, { ips: IpItem[]; bytes: number }>();
    for (const e of endpoints) {
      const loc = e.loc ?? t.unknownLocation;
      const g = map.get(loc) ?? { ips: [], bytes: 0 };
      g.ips.push({ key: e.key, label: e.label, bytes: e.bytes });
      g.bytes += e.bytes;
      map.set(loc, g);
    }
    return [...map.entries()]
      .map(([location, g]) => ({
        location,
        ips: [...g.ips].sort((a, b) => b.bytes - a.bytes),
        bytes: g.bytes,
        h: groupHeight(g.ips.length),
        y: 0,
      }))
      .sort((a, b) => b.bytes - a.bytes);
  }, [endpoints, selected, t.unknownLocation]);

  if (sortedProcs.length === 0) {
    return (
      <div className="viz-container">
        <div className="viz-title">{t.sankeyTitle}</div>
        <div className="viz-empty">{t.waiting}</div>
      </div>
    );
  }

  // ---- Layout ----
  const H = size.h;
  const canvasW = Math.max(320, size.w);
  const maxNodes = Math.max(4, Math.floor((H - PAD_Y * 2) / (NODE_H + GAP)));
  const procCount = Math.min(sortedProcs.length, maxNodes);

  // Fit as many groups as vertical space allows (drop smallest first).
  const availH = H - PAD_Y * 2;
  let groups = groupsBase.slice();
  while (groups.length > 1) {
    const total = groups.reduce((a, g) => a + g.h, 0) + (groups.length - 1) * GROUP_GAP;
    if (total <= availH) break;
    groups = groups.slice(0, -1);
  }
  const groupsTotalH =
    groups.reduce((a, g) => a + g.h, 0) + Math.max(0, groups.length - 1) * GROUP_GAP;
  let gy = Math.max(PAD_Y, (H - groupsTotalH) / 2);
  const groupsWithY = groups.map((g) => {
    const out = { ...g, y: gy };
    gy += g.h + GROUP_GAP;
    return out;
  });

  // Columns: process | group(circle) | location
  const pad = 14;
  const gap1 = Math.max(36, canvasW * 0.07);
  const gap2 = Math.max(20, canvasW * 0.03);
  const availW = canvasW - pad * 2 - gap1 - gap2;
  const colProcW = Math.max(104, Math.round(availW * 0.26));
  const colLocW = Math.max(110, Math.round(availW * 0.26));
  const colGroupW = Math.max(150, availW - colProcW - colLocW);
  const colProcX = pad;
  const colGroupX = colProcX + colProcW + gap1;
  const colLocX = colGroupX + colGroupW + gap2;

  const procYs = columnYs(procCount, H);
  const selProcIndex = sortedProcs.findIndex((x) => x.proc.pid === selected?.pid);
  const selProcY = procYs[Math.max(0, selProcIndex)] ?? 0;
  const nodeMid = (y: number) => y + NODE_H / 2;

  return (
    <div className="flow-wrap">
      <div className="flow-canvas" ref={canvasRef}>
        <svg className="flow-svg" width={canvasW} height={H}>
          {/* process -> each group (curved) */}
          {groupsWithY.map((g) => {
            const x1 = colProcX + colProcW;
            const y1 = nodeMid(selProcY);
            const x2 = colGroupX;
            const y2 = g.y + g.h / 2;
            return (
              <path
                key={`pg-${g.location}`}
                d={`M ${x1} ${y1} C ${x1 + 55} ${y1}, ${x2 - 55} ${y2}, ${x2} ${y2}`}
                fill="none"
                stroke="var(--flow-line)"
                strokeWidth={1.6}
              />
            );
          })}

          {/* group -> location (straight, horizontally aligned) */}
          {groupsWithY.map((g) => {
            const x1 = colGroupX + colGroupW;
            const y = g.y + g.h / 2;
            const x2 = colLocX;
            return (
              <line
                key={`gl-${g.location}`}
                x1={x1}
                y1={y}
                x2={x2}
                y2={y}
                stroke="var(--flow-line)"
                strokeWidth={1.6}
              />
            );
          })}

          {/* connector dots */}
          {groupsWithY.map((g) => (
            <circle key={`gd-${g.location}`} cx={colGroupX + colGroupW + 2} cy={g.y + g.h / 2} r={2.4} fill="#5b9cf5" />
          ))}
        </svg>

        {/* Process column */}
        <div className="flow-col" style={{ left: colProcX, width: colProcW }}>
          {sortedProcs.slice(0, procCount).map((x, i) => {
            const active = x.proc.pid === selected?.pid;
            return (
              <button
                key={x.proc.pid}
                className={`flow-node proc ${active ? "active" : ""}`}
                style={{ top: procYs[i], height: NODE_H }}
                onClick={() => setSelectedPid(x.proc.pid)}
                title={`${x.proc.name} · ${human(x.bytes)}`}
              >
                <span className="flow-icon">{x.proc.name.slice(0, 1).toUpperCase()}</span>
                <span className="flow-label">{x.proc.name}</span>
              </button>
            );
          })}
        </div>

        {/* Group column (circles of IPs) */}
        <div className="flow-col" style={{ left: colGroupX, width: colGroupW }}>
          {groupsWithY.map((g) => {
            const shown = g.ips.slice(0, MAX_IPS_PER_GROUP);
            const more = g.ips.length - shown.length;
            return (
              <div
                key={g.location}
                className="flow-group"
                style={{ top: g.y, height: g.h }}
                title={`${g.location} · ${human(g.bytes)}`}
              >
                {shown.map((ip) => (
                  <div className="flow-group-ip" key={ip.key} title={`${ip.label} · ${human(ip.bytes)}`}>
                    <span className="flow-globe">◍</span>
                    <span className="flow-label">{ip.label}</span>
                  </div>
                ))}
                {more > 0 && <div className="flow-group-more">+{more}</div>}
              </div>
            );
          })}
        </div>

        {/* Location column (aligned with each group's vertical center) */}
        <div className="flow-col" style={{ left: colLocX, width: colLocW }}>
          {groupsWithY.map((g) => (
            <div
              key={g.location}
              className="flow-node location"
              style={{ top: g.y + g.h / 2 - NODE_H / 2, height: NODE_H }}
              title={`${g.location} · ${human(g.bytes)}`}
            >
              <span className="flow-pin">◎</span>
              <span className="flow-label">{shortLoc(g.location)}</span>
            </div>
          ))}
        </div>
      </div>

      {/* Right detail panel */}
      <aside className="flow-detail">
        <div className="flow-detail-name">{selected?.name}</div>
        <div className="flow-detail-total">
          <div className="flow-detail-big">{human(selectedBytes)}</div>
          <div className="flow-detail-sub">
            <span className="up">↑ {human(selected?.tx ?? 0)}</span>
            <span className="down">↓ {human(selected?.rx ?? 0)}</span>
          </div>
        </div>

        <div className="flow-detail-section">
          <div className="flow-detail-title">
            {t.flowEndpoints} <span>{endpoints.length}</span>
          </div>
          <div className="flow-detail-list">
            {endpoints.slice(0, 8).map((e) => (
              <div className="flow-detail-row" key={e.key}>
                <span className="flow-detail-k" title={e.label}>{e.label}</span>
                <span className="flow-detail-v">{human(e.bytes)}</span>
              </div>
            ))}
          </div>
        </div>

        <div className="flow-detail-section">
          <div className="flow-detail-title">
            {t.flowLocations} <span>{groupsWithY.length}</span>
          </div>
          <div className="flow-detail-list">
            {groupsWithY.map((g) => (
              <div className="flow-detail-row" key={g.location}>
                <span className="flow-detail-k">{shortLoc(g.location)}</span>
                <span className="flow-detail-v">{human(g.bytes)}</span>
              </div>
            ))}
          </div>
        </div>
      </aside>
    </div>
  );
}
