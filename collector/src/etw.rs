//! Kernel-Network ETW collector.
//!
//! Provider: Microsoft-Windows-Kernel-Network {7DD42A49-5329-4832-8DFD-43D979153A88}
//! Event layout (all transfer/lifecycle events):
//!   PID(4) | Size(4) | DAddr(4|16) | SAddr(4|16) | DPort(2, network order) | SPort(2, network order)
//! DAddr:DPort is the remote end, SAddr:SPort is the local socket.
//!
//! Event IDs:
//!   TCP v4: 10 send, 11 recv, 12 connect, 13 close, 14 retransmit, 15 established, 16 reconnect, 17 fail
//!   UDP v4: 42 send, 43 recv
//!   TCP v6: 26..34 (= v4 id + 16), 49 fail
//!   UDP v6: 58/59 (= 42/43 + 16)

use std::collections::HashMap;
use std::mem;
use std::net::Ipv6Addr;
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS};
use windows_sys::Win32::System::Diagnostics::Etw::*;

const KERNEL_NETWORK_GUID: GUID = GUID {
    data1: 0x7DD42A49,
    data2: 0x5329,
    data3: 0x4832,
    data4: [0x8D, 0xFD, 0x43, 0xD9, 0x79, 0x15, 0x3A, 0x88],
};

const SESSION_NAME: &str = "NetScopeEtwSession";

#[derive(Debug, Clone)]
pub struct ProcStat {
    pub pid: u32,
    pub tx: u64,
    pub rx: u64,
    /// remote "ip:port" -> (tx, rx)
    pub remotes: HashMap<String, (u64, u64)>,
    pub last_seen_ms: u64,
}

impl ProcStat {
    fn new(pid: u32) -> Self {
        Self { pid, tx: 0, rx: 0, remotes: HashMap::new(), last_seen_ms: 0 }
    }
}

pub type StatsMap = HashMap<u32, ProcStat>;

static STATS: OnceLock<Arc<Mutex<StatsMap>>> = OnceLock::new();

pub fn stats() -> Arc<Mutex<StatsMap>> {
    STATS.get_or_init(|| Arc::new(Mutex::new(HashMap::new()))).clone()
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
        if a[0] == 0xff {
            return true;
        }
        if (a[0] & 0xfe) == 0xfc {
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

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    let r = &*record;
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

    // Map event ID -> (v6, udp, op)
    let (v6, _udp, op) = if (26..=34).contains(&id) {
        (true, false, id - 16)
    } else if id == 58 || id == 59 {
        (true, true, id - 16)
    } else if id == 42 || id == 43 {
        (false, true, id)
    } else if (10..=16).contains(&id) {
        (false, false, id)
    } else {
        return; // 17/49 failures and others: no address fields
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

    // UDP receive events are literal: the sender is the remote end.
    if op == 43 {
        std::mem::swap(&mut daddr, &mut saddr);
        std::mem::swap(&mut dport, &mut sport);
    }

    if is_local(daddr, v6) {
        return;
    }

    let is_tx = op == 10 || op == 42;
    let is_rx = op == 11 || op == 43;
    if !is_tx && !is_rx {
        return;
    }

    let remote = format!("{}:{}", ip_str(daddr, v6), dport);
    let bytes = size as u64;
    let ts = now_ms();

    if let Some(map) = STATS.get() {
        if let Ok(mut m) = map.lock() {
            let entry = m.entry(pid).or_insert_with(|| ProcStat::new(pid));
            entry.last_seen_ms = ts;
            let r = entry.remotes.entry(remote).or_insert((0, 0));
            if is_tx {
                entry.tx += bytes;
                r.0 += bytes;
            } else {
                entry.rx += bytes;
                r.1 += bytes;
            }
        }
    }
}

unsafe fn make_props(name_w: &[u16]) -> Vec<u8> {
    let total = mem::size_of::<EVENT_TRACE_PROPERTIES>() + 512;
    let mut buf = vec![0u8; total];
    let props = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
    (*props).Wnode.BufferSize = total as u32;
    (*props).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    (*props).Wnode.ClientContext = 2; // system timestamps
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
    let _ = stats(); // init map before events arrive

    thread::Builder::new()
        .name("netscope-etw".into())
        .spawn(|| unsafe {
            let name_w = wide(SESSION_NAME);
            let mut handle: CONTROLTRACE_HANDLE = CONTROLTRACE_HANDLE::default();

            let mut buf = make_props(&name_w);
            let props = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
            let mut rc = StartTraceW(&mut handle, name_w.as_ptr(), props);

            if rc == ERROR_ALREADY_EXISTS {
                // Clean up a stale session from a previous crashed run.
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
                eprintln!("[etw] StartTraceW failed: {}", rc);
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
                eprintln!("[etw] EnableTraceEx2 failed: {}", rc);
                return;
            }
            println!("[etw] Kernel-Network provider enabled, session='{}'", SESSION_NAME);

            let mut lf: EVENT_TRACE_LOGFILEW = mem::zeroed();
            lf.LoggerName = name_w.as_ptr() as *mut u16;
            lf.Anonymous1.ProcessTraceMode =
                PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            lf.Anonymous2.EventRecordCallback = Some(on_event);

            let th = OpenTraceW(&mut lf);
            if th.Value == u64::MAX {
                eprintln!("[etw] OpenTraceW failed: {}", windows_sys::Win32::Foundation::GetLastError());
                return;
            }
            let handles = [th];
            let rc = ProcessTrace(handles.as_ptr(), 1, ptr::null(), ptr::null());
            CloseTrace(th);
            eprintln!("[etw] ProcessTrace exited: {}", rc);
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}
