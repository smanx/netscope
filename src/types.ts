export type Remote = {
  ip: string;
  port: number;
  tx: number;
  rx: number;
  domain: string | null;
  location: string | null;
  lat: number | null;
  lon: number | null;
  state: "connecting" | "established" | "closed" | "udp" | "unknown";
  first_seen_ms: number;
  last_seen_ms: number;
};

export type Proc = {
  pid: number;
  name: string;
  path: string;
  tx: number;
  rx: number;
  remotes: Remote[];
  last_seen_ms: number;
};

export type EtwStatus = { running: boolean; error: string | null; events_seen: number };

/** Shorten a location string to a compact label (中国–广东省–广州市 -> 广东省·广州市). */
export function shortLoc(s: string): string {
  const parts = s.split("–").map((x) => x.trim()).filter(Boolean);
  if (parts.length <= 1) return s;
  if (parts[0] === "中国") {
    const rest = parts.slice(1);
    if (rest.length >= 2 && rest[rest.length - 1] === rest[rest.length - 2]) rest.pop();
    return rest.join("·");
  }
  // Overseas: country + first sub-region if short
  return parts[0];
}

export function human(n: number): string {
  const u = ["B", "KB", "MB", "GB", "TB"];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < u.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(2)} ${u[i]}`;
}
