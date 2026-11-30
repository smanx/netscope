//! Kernel-Network ETW collector for NetScope.
//!
//! Provider: Microsoft-Windows-Kernel-Network {7DD42A49-5329-4832-8DFD-43D979153A88}
//! Event layout: PID(4) | Size(4) | DAddr(4|16) | SAddr(4|16) | DPort(2) | SPort(2)
//!
//! Event IDs:
//!   TCP v4: 10 send, 11 recv, 12 connect, 13 close, 14 retransmit, 15 established, 16 reconnect, 17 fail
//!   UDP v4: 42 send, 43 recv
//!   TCP v6: 26..34 (= v4+16), 49 fail
//!   UDP v6: 58/59 (= 42/43+16)

use std::collections::HashMap;
use std::mem;
use std::net::Ipv6Addr;
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS};
use windows_sys::Win32::System::Diagnostics::Etw::*;

const KERNEL_NETWORK_GUID: GUID = GUID {
    data1: 0x7DD42A49,
    data2: 0x5329,
    data3: 0x4832,
    data4: [0x8D, 0xFD, 0x43, 0xD9, 0x79, 0x15, 0x3A, 0x88],
};

// Microsoft-Windows-DNS-Client
const DNS_CLIENT_GUID: GUID = GUID {
    data1: 0x1C95126E,
    data2: 0x7EEA,
    data3: 0x49A9,
    data4: [0xA3, 0xFE, 0xA3, 0x78, 0xB0, 0x3D, 0xDB, 0x4D],
};

const SESSION_NAME: &str = "NetScopeEtwSession";

#[derive(Debug, Clone, serde::Serialize)]
pub struct ProcStat {
    pub pid: u32,
    pub tx: u64,
    pub rx: u64,
    pub remotes: Vec<RemoteStat>,
    pub last_seen_ms: u64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RemoteStat {
    pub ip: String,
    pub port: u16,
    pub tx: u64,
    pub rx: u64,
    pub domain: Option<String>,
    pub location: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// Connection state: connecting | established | closed | udp | unknown
    pub state: String,
    /// First time this remote was seen (unix ms)
    pub first_seen_ms: u64,
    /// Last time traffic was observed on this remote (unix ms)
    pub last_seen_ms: u64,
}

// Connection states for a remote endpoint.
const ST_UNKNOWN: u8 = 0;
const ST_CONNECTING: u8 = 1;
const ST_ESTABLISHED: u8 = 2;
const ST_CLOSED: u8 = 3;
const ST_UDP: u8 = 4;

#[derive(Default)]
struct RemoteAcc {
    tx: u64,
    rx: u64,
    first_seen_ms: u64,
    last_seen_ms: u64,
    state: u8,
}

/// Internal accumulator using HashMap for O(1) updates.
#[derive(Default)]
pub struct Acc {
    tx: u64,
    rx: u64,
    remotes: HashMap<(String, u16), RemoteAcc>,
    last_seen_ms: u64,
}

pub type StatsMap = HashMap<u32, Acc>;

static STATS: OnceLock<Arc<Mutex<StatsMap>>> = OnceLock::new();
static ETW_STATE: OnceLock<Arc<Mutex<EtwStatus>>> = OnceLock::new();
/// IP -> (domain, resolved_at_ms)
static DNS_MAP: OnceLock<Arc<Mutex<HashMap<String, (String, u64)>>>> = OnceLock::new();

#[derive(Debug, Clone, serde::Serialize)]
pub struct EtwStatus {
    pub running: bool,
    pub error: Option<String>,
    pub events_seen: u64,
}

pub fn stats() -> Arc<Mutex<StatsMap>> {
    STATS.get_or_init(|| Arc::new(Mutex::new(HashMap::new()))).clone()
}

pub fn etw_status() -> Arc<Mutex<EtwStatus>> {
    ETW_STATE.get_or_init(|| {
        Arc::new(Mutex::new(EtwStatus {
            running: false,
            error: None,
            events_seen: 0,
        }))
    })
    .clone()
}

pub fn dns_map() -> Arc<Mutex<HashMap<String, (String, u64)>>> {
    DNS_MAP.get_or_init(|| Arc::new(Mutex::new(HashMap::new()))).clone()
}

/// Look up a domain for an IP (returns None if expired > 1 hour).
pub fn lookup_domain(ip: &str) -> Option<String> {
    let map = dns_map();
    let m = map.lock().ok()?;
    let (domain, ts) = m.get(ip)?;
    let now = now_ms();
    if now.saturating_sub(*ts) > 3600_000 {
        None
    } else {
        Some(domain.clone())
    }
}

/// Snapshot current stats as serializable process list.
pub fn snapshot() -> Vec<ProcStat> {
    let m = stats();
    let map = m.lock().unwrap();
    let mut out: Vec<ProcStat> = map
        .iter()
        .map(|(pid, acc)| {
            let mut remotes: Vec<RemoteStat> = acc
                .remotes
                .iter()
                .map(|((ip, port), acc)| {
                    let tx = acc.tx;
                    let rx = acc.rx;
                    let domain = lookup_domain(ip);
                    let location = crate::geo::lookup(ip).map(|(country, city)| {
                        if city.is_empty() || country == city {
                            country
                        } else {
                            format!("{} {}", country, city)
                        }
                    });
                    let coords = location.as_ref().and_then(|l| crate::geo_coords::coords(l));
                    RemoteStat {
                        ip: ip.clone(),
                        port: *port,
                        tx,
                        rx,
                        domain,
                        location,
                        lat: coords.map(|c| c.0),
                        lon: coords.map(|c| c.1),
                        state: match acc.state {
                            ST_CONNECTING => "connecting",
                            ST_ESTABLISHED => "established",
                            ST_CLOSED => "closed",
                            ST_UDP => "udp",
                            _ => "unknown",
                        }
                        .to_string(),
                        first_seen_ms: acc.first_seen_ms,
                        last_seen_ms: acc.last_seen_ms,
                    }
                })
                .collect();
            remotes.sort_by_key(|r| std::cmp::Reverse(r.tx + r.rx));
            ProcStat {
                pid: *pid,
                tx: acc.tx,
                rx: acc.rx,
                remotes,
                last_seen_ms: acc.last_seen_ms,
            }
        })
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.tx + p.rx));
    out
}

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn is_local(ip: &[u8], v6: bool) -> bool {
    if !v6 {
        let a = ip;
        if a[0] == 127 || a[0] == 10 || a[0] == 0 || a[0] >= 224 {
            return true;
        }
        if a[0] == 192 && a[1] == 168 {
            return true;
        }
        if a[0] == 172 && (16..=31).contains(&a[1]) {
            return true;
        }
        if a[0] == 169 && a[1] == 254 {
            return true;
        }
        false
    } else {
        let a = ip;
        if a[15] == 1 && a[..15].iter().all(|&b| b == 0) {
            return true;
        }
        if a.iter().all(|&b| b == 0) {
            return true;
        }
        if a[0] == 0xfe && (a[1] & 0xc0) == 0x80 {
            return true;
        }
        if a[0] == 0xff || (a[0] & 0xfe) == 0xfc {
            return true;
        }
        false
    }
}

fn ip_str(ip: &[u8], v6: bool) -> String {
    if !v6 {
        format!("{}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3])
    } else {
        let mut arr = [0u8; 16];
        arr.copy_from_slice(ip);
        Ipv6Addr::from(arr).to_string()
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Parse DNS Client ETW event 3008.
/// Layout: QueryName(utf16 null-terminated) | QueryType(4) | QueryOptions(4) |
///         QueryStatus(4) | QueryResults(utf16 null-terminated, ';'-separated).
unsafe fn parse_dns_event(d: &[u8]) -> Option<(String, Vec<String>)> {
    if d.len() < 2 {
        return None;
    }
    // QueryName: scan utf16 until null
    let mut off = 0usize;
    while off + 2 <= d.len() {
        let ch = u16::from_le_bytes([d[off], d[off + 1]]);
        if ch == 0 {
            break;
        }
        off += 2;
    }
    if off + 2 > d.len() {
        return None;
    }
    let name = String::from_utf16_lossy(&{
        let mut v = Vec::new();
        let mut i = 0usize;
        while i + 2 <= off {
            v.push(u16::from_le_bytes([d[i], d[i + 1]]));
            i += 2;
        }
        v
    });
    off += 2; // skip null terminator
    if off + 16 > d.len() {
        return None;
    }
    off += 16; // QueryType(4) + QueryOptions(4) + QueryStatus(4) + reserved(4)
    // QueryResults: utf16 until null
    let mut results = String::new();
    while off + 2 <= d.len() {
        let ch = u16::from_le_bytes([d[off], d[off + 1]]);
        if ch == 0 {
            break;
        }
        results.push(char::from_u32(ch as u32).unwrap_or('\u{FFFD}'));
        off += 2;
    }
    let mut ips = Vec::new();
    for token in results.split(';') {
        let t = token.trim();
        if t.is_empty() || t.starts_with("type:") {
            continue;
        }
        let ip = if let Some(stripped) = t.strip_prefix("::ffff:") {
            stripped
        } else {
            t
        };
        // Validate it looks like an IP address
        if ip.parse::<std::net::IpAddr>().is_ok() {
            ips.push(ip.to_string());
        }
    }
    if name.is_empty() || ips.is_empty() {
        None
    } else {
        Some((name, ips))
    }
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    let r = &*record;

    // DNS Client event 3008: learn IP -> domain
    if guid_eq(&r.EventHeader.ProviderId, &DNS_CLIENT_GUID) {
        if r.EventHeader.EventDescriptor.Id == 3008 && !r.UserData.is_null() {
            let d = std::slice::from_raw_parts(
                r.UserData as *const u8,
                r.UserDataLength as usize,
            );
            if let Some((name, ips)) = parse_dns_event(d) {
                let map = dns_map();
                if let Ok(mut m) = map.lock() {
                    let ts = now_ms();
                    for ip in &ips {
                        m.insert(ip.clone(), (name.clone(), ts));
                    }
                }
                if let Ok(mut s) = etw_status().lock() {
                    s.events_seen += 1;
                }
            }
        }
        return;
    }

    if !guid_eq(&r.EventHeader.ProviderId, &KERNEL_NETWORK_GUID) {
        return;
    }

    let id = r.EventHeader.EventDescriptor.Id;
    let data = r.UserData as *const u8;
    let len = r.UserDataLength as usize;
    if data.is_null() {
        return;
    }
    let d = std::slice::from_raw_parts(data, len);

    let (v6, udp, op) = if (26..=34).contains(&id) {
        (true, false, id - 16)
    } else if id == 58 || id == 59 {
        (true, true, id - 16)
    } else if id == 42 || id == 43 {
        (false, true, id)
    } else if (10..=16).contains(&id) {
        (false, false, id)
    } else {
        return;
    };
    if op == 18 {
        return;
    }

    let alen = if v6 { 16 } else { 4 };
    if len < 12 + 2 * alen {
        return;
    }

    let pid = u32::from_le_bytes(d[0..4].try_into().unwrap());
    let size = u32::from_le_bytes(d[4..8].try_into().unwrap());
    let mut daddr = &d[8..8 + alen];
    let mut saddr = &d[8 + alen..8 + 2 * alen];
    let mut dport = u16::from_be_bytes(d[8 + 2 * alen..10 + 2 * alen].try_into().unwrap());
    let mut sport = u16::from_be_bytes(d[10 + 2 * alen..12 + 2 * alen].try_into().unwrap());
    let _ = saddr;
    let _ = sport;

    if op == 43 {
        std::mem::swap(&mut daddr, &mut saddr);
        std::mem::swap(&mut dport, &mut sport);
    }

    if is_local(daddr, v6) {
        return;
    }

    // op 10/11 (TCP) & 42/43 (UDP): data transfer (carry byte counts).
    // op 12 connect, 13 close, 15 established, 16 reconnect: lifecycle only.
    let is_data = matches!(op, 10 | 11 | 42 | 43);
    let is_state = matches!(op, 12 | 13 | 15 | 16);
    if !is_data && !is_state {
        return;
    }

    let remote = (ip_str(daddr, v6), dport);
    let bytes = size as u64;
    let ts = now_ms();

    if let Some(map) = STATS.get() {
        if let Ok(mut m) = map.lock() {
            let entry = m.entry(pid).or_insert_with(Acc::default);
            entry.last_seen_ms = ts;
            let r = entry.remotes.entry(remote).or_insert_with(|| RemoteAcc {
                first_seen_ms: ts,
                ..Default::default()
            });
            r.last_seen_ms = ts;

            if is_data {
                let is_tx = op == 10 || op == 42;
                if is_tx {
                    entry.tx += bytes;
                    r.tx += bytes;
                } else {
                    entry.rx += bytes;
                    r.rx += bytes;
                }
                if udp {
                    r.state = ST_UDP;
                } else if r.state == ST_UNKNOWN || r.state == ST_CLOSED {
                    // Data flowing implies the connection is up.
                    r.state = ST_ESTABLISHED;
                }
            } else {
                r.state = match op {
                    12 | 16 => ST_CONNECTING,
                    15 => ST_ESTABLISHED,
                    13 => ST_CLOSED,
                    _ => r.state,
                };
            }
        }
    }

    if let Some(st) = ETW_STATE.get() {
        if let Ok(mut s) = st.lock() {
            s.events_seen += 1;
        }
    }
}

unsafe fn make_props(name_w: &[u16]) -> Vec<u8> {
    let total = mem::size_of::<EVENT_TRACE_PROPERTIES>() + 512;
    let mut buf = vec![0u8; total];
    let props = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
    (*props).Wnode.BufferSize = total as u32;
    (*props).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    (*props).Wnode.ClientContext = 2;
    (*props).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    (*props).BufferSize = 64;
    (*props).MinimumBuffers = 8;
    (*props).MaximumBuffers = 48;
    (*props).FlushTimer = 1;
    (*props).LoggerNameOffset = mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    let dst = buf.as_mut_ptr().add((*props).LoggerNameOffset as usize) as *mut u16;
    ptr::copy_nonoverlapping(name_w.as_ptr(), dst, name_w.len());
    buf
}

/// Spawn the ETW consumer thread. Returns immediately.
pub fn start_collector() -> Result<(), String> {
    let _ = stats();
    let status = etw_status();

    thread::Builder::new()
        .name("netscope-etw".into())
        .spawn(move || unsafe {
            let name_w = wide(SESSION_NAME);
            let mut handle: CONTROLTRACE_HANDLE = CONTROLTRACE_HANDLE::default();

            let mut buf = make_props(&name_w);
            let props = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
            let mut rc = StartTraceW(&mut handle, name_w.as_ptr(), props);

            if rc == ERROR_ALREADY_EXISTS {
                let mut stop_buf = make_props(&name_w);
                let stop_props = stop_buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
                ControlTraceW(
                    CONTROLTRACE_HANDLE::default(),
                    name_w.as_ptr(),
                    stop_props,
                    EVENT_TRACE_CONTROL_STOP,
                );
                let mut buf2 = make_props(&name_w);
                let props2 = buf2.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
                rc = StartTraceW(&mut handle, name_w.as_ptr(), props2);
            }

            if rc != ERROR_SUCCESS {
                if let Ok(mut s) = status.lock() {
                    s.error = Some(format!("StartTraceW failed: {}", rc));
                }
                return;
            }

            rc = EnableTraceEx2(
                handle,
                &KERNEL_NETWORK_GUID,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                TRACE_LEVEL_VERBOSE as u8,
                u64::MAX,
                0,
                0,
                ptr::null(),
            );
            if rc != ERROR_SUCCESS {
                if let Ok(mut s) = status.lock() {
                    s.error = Some(format!("EnableTraceEx2 failed: {}", rc));
                }
                return;
            }

            // DNS Client provider (event 3008) for IP -> domain mapping
            // DNS Client provider needs VERBOSE level for DNS-query events.
            EnableTraceEx2(
                handle,
                &DNS_CLIENT_GUID,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                5, // TRACE_LEVEL_VERBOSE
                u64::MAX,
                0,
                0,
                ptr::null(),
            );

            if let Ok(mut s) = status.lock() {
                s.running = true;
                s.error = None;
            }

            let mut lf: EVENT_TRACE_LOGFILEW = mem::zeroed();
            lf.LoggerName = name_w.as_ptr() as *mut u16;
            lf.Anonymous1.ProcessTraceMode =
                PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            lf.Anonymous2.EventRecordCallback = Some(on_event);

            let th = OpenTraceW(&mut lf);
            if th.Value == u64::MAX {
                if let Ok(mut s) = status.lock() {
                    s.error = Some(format!("OpenTraceW failed: {}", GetLastError()));
                    s.running = false;
                }
                return;
            }
            let handles = [th];
            let rc = ProcessTrace(handles.as_ptr(), 1, ptr::null(), ptr::null());
            CloseTrace(th);

            if let Ok(mut s) = status.lock() {
                s.running = false;
                s.error = Some(format!("ProcessTrace exited: {}", rc));
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}
