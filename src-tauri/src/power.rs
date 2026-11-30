//! Per-process CPU/memory sampling via Win32 (no driver, no admin required).
//!
//! Metrics (all user-mode, precise):
//!   - CPU total time  : GetProcessTimes kernel+user (100ns ticks), since process start
//!   - Current CPU cores: delta(CPU ticks) / elapsed_real / 1e7
//!   - Current memory  : GetProcessMemoryInfo WorkingSetSize
//!   - Memory integral : trapezoid  (prev+cur)/2 * interval_sec  (MB·s)

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows_sys::Win32::System::ProcessStatus::{
    EnumProcesses, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Debug, Clone, serde::Serialize)]
pub struct PowerStat {
    pub pid: u32,
    pub name: String,
    pub path: String,
    pub cpu_time_ms: u64,   // cumulative CPU time since process start
    pub cpu_cores: f64,     // current equivalent core count
    pub mem_bytes: u64,     // current working set
    pub mem_integral: f64,  // MB·s accumulated
    pub first_seen_ms: u64,
    pub last_seen_ms: u64,
}

#[derive(Clone)]
pub struct Acc {
    name: String,
    path: String,
    cpu_ticks_100ns: u64,
    mem_bytes: u64,
    mem_integral: f64,
    cpu_cores: f64,
    first_seen_ms: u64,
    last_seen_ms: u64,
}

pub struct PowerState {
    pub procs: HashMap<u32, Acc>,
    last_sample: Option<Instant>,
}

static POWER: OnceLock<Arc<Mutex<PowerState>>> = OnceLock::new();

pub fn state() -> Arc<Mutex<PowerState>> {
    POWER
        .get_or_init(|| {
            Arc::new(Mutex::new(PowerState {
                procs: HashMap::new(),
                last_sample: None,
            }))
        })
        .clone()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn ft_to_ticks(ft: &FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
}

unsafe fn process_name(h: HANDLE, path_buf: &mut [u16]) -> (String, String) {
    let mut len = path_buf.len() as u32;
    let ok = QueryFullProcessImageNameW(
        h,
        0,
        path_buf.as_mut_ptr(),
        &mut len,
    );
    if ok == 0 {
        return (String::new(), String::new());
    }
    let full = String::from_utf16_lossy(&path_buf[..len as usize]);
    let name = full
        .rsplit('\\')
        .next()
        .unwrap_or(&full)
        .to_string();
    (name, full)
}

/// Sample all processes. Call once every 2 seconds.
pub fn sample_all() {
    let mut ids = vec![0u32; 8192];
    let mut needed = 0u32;
    let ok = unsafe { EnumProcesses(ids.as_mut_ptr(), (ids.len() * 4) as u32, &mut needed) };
    if ok == 0 || needed == 0 {
        return;
    }
    let n = (needed / 4) as usize;
    if n > ids.len() {
        return;
    }

    let now = Instant::now();
    let ts = now_ms();
    let st = state();
    let mut guard = match st.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    let dt_sec = guard
        .last_sample
        .map(|t| now.duration_since(t).as_secs_f64())
        .unwrap_or(2.0);
    guard.last_sample = Some(now);

    // Mark which PIDs are still alive.
    let mut live = HashSet::new();

    for &pid in &ids[..n] {
        if pid == 0 {
            continue;
        }
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                continue;
            }

            let mut creation: FILETIME = std::mem::zeroed();
            let mut exit: FILETIME = std::mem::zeroed();
            let mut kernel: FILETIME = std::mem::zeroed();
            let mut user: FILETIME = std::mem::zeroed();
            let times_ok = GetProcessTimes(
                h,
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            );
            let mut mem: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            let mem_ok = GetProcessMemoryInfo(
                h,
                &mut mem,
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            );
            if times_ok == 0 || mem_ok == 0 {
                CloseHandle(h);
                continue;
            }

            let cpu_ticks = ft_to_ticks(&kernel) + ft_to_ticks(&user);
            let mem_bytes = mem.WorkingSetSize as u64;

            let name_path = {
                let mut buf = [0u16; 512];
                process_name(h, &mut buf)
            };
            CloseHandle(h);

            live.insert(pid);
            let (name, path) = name_path;

            let display_name = if name.is_empty() { format!("PID {}", pid) } else { name.clone() };
            let acc = guard.procs.entry(pid).or_insert_with(|| Acc {
                name: display_name.clone(),
                path: path.clone(),
                cpu_ticks_100ns: cpu_ticks,
                mem_bytes,
                mem_integral: 0.0,
                cpu_cores: 0.0,
                first_seen_ms: ts,
                last_seen_ms: ts,
            });
            acc.name = display_name;
            acc.path = path;
            acc.last_seen_ms = ts;

            if dt_sec > 0.0 {
                let delta_ticks = cpu_ticks.saturating_sub(acc.cpu_ticks_100ns);
                acc.cpu_cores = delta_ticks as f64 / 10_000_000.0 / dt_sec;
                // MB·s trapezoid
                let prev_mb = acc.mem_bytes as f64 / 1_048_576.0;
                let cur_mb = mem_bytes as f64 / 1_048_576.0;
                acc.mem_integral += (prev_mb + cur_mb) / 2.0 * dt_sec;
            }
            acc.cpu_ticks_100ns = cpu_ticks;
            acc.mem_bytes = mem_bytes;
        }
    }

    // Remove dead PIDs.
    guard.procs.retain(|pid, _| live.contains(pid));
}

/// Snapshot all tracked processes as serializable list.
pub fn snapshot() -> Vec<PowerStat> {
    let st = state();
    let guard = match st.lock() {
        Ok(g) => g,
        Err(_) => return Vec::new(),
    };
    let mut out: Vec<PowerStat> = guard
        .procs
        .iter()
        .map(|(pid, a)| PowerStat {
            pid: *pid,
            name: a.name.clone(),
            path: a.path.clone(),
            cpu_time_ms: a.cpu_ticks_100ns / 10_000, // 100ns -> ms
            cpu_cores: a.cpu_cores,
            mem_bytes: a.mem_bytes,
            mem_integral: a.mem_integral,
            first_seen_ms: a.first_seen_ms,
            last_seen_ms: a.last_seen_ms,
        })
        .collect();
    out.sort_by(|a, b| b.mem_integral.partial_cmp(&a.mem_integral).unwrap_or(std::cmp::Ordering::Equal));
    out
}
