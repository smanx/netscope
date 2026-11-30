pub mod dns_cache;
pub mod etw;
pub mod firewall;
pub mod geo;
pub mod geo_coords;
pub mod icon;
pub mod power;
pub mod process;
pub mod store;
pub mod titlebar;

use etw::{snapshot, EtwStatus, ProcStat};
use process::ProcResolver;
use serde::Serialize;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use store::Store;
use tauri::{Emitter, Manager, State};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder};

#[derive(Serialize, Clone)]
pub struct ProcessView {
    pub pid: u32,
    pub name: String,
    pub path: String,
    pub tx: u64,
    pub rx: u64,
    pub remotes: Vec<etw::RemoteStat>,
    pub last_seen_ms: u64,
}

pub struct AppState {
    pub store: Store,
    pub resolver: ProcResolver,
}

/// Data retention in days. 0 = keep forever.
static RETENTION_DAYS: AtomicI64 = AtomicI64::new(0);

fn retention_file(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("retention.txt"))
}

fn load_retention(app: &tauri::AppHandle) -> i64 {
    let days = retention_file(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0);
    RETENTION_DAYS.store(days.max(0), Ordering::Relaxed);
    days.max(0)
}

fn build_views(resolver: &ProcResolver) -> Vec<ProcessView> {
    snapshot()
        .into_iter()
        .map(|p: ProcStat| {
            let (name, path) = resolver
                .resolve(p.pid)
                .unwrap_or_else(|| (format!("PID {}", p.pid), String::new()));
            ProcessView {
                pid: p.pid,
                name,
                path,
                tx: p.tx,
                rx: p.rx,
                remotes: p.remotes,
                last_seen_ms: p.last_seen_ms,
            }
        })
        .collect()
}

#[tauri::command]
fn get_processes(state: State<'_, AppState>) -> Vec<ProcessView> {
    build_views(&state.resolver)
}

#[tauri::command]
fn get_etw_status() -> EtwStatus {
    etw::etw_status().lock().unwrap().clone()
}

#[tauri::command]
fn get_totals(state: State<'_, AppState>, days: i64) -> Vec<serde_json::Value> {
    let since = chrono::Utc::now().timestamp_millis() - days * 24 * 3600 * 1000;
    match state.store.totals_since(since) {
        Ok(rows) => rows
            .into_iter()
            .map(|(id, name, up, down)| {
                serde_json::json!({
                    "id": id,
                    "name": name,
                    "up": up,
                    "down": down,
                })
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

fn bucket_width(hours: i64) -> i64 {
    // Bucket width: 5min for <=1day, 1hour for <=3days, 4hours for 7days.
    if hours <= 24 {
        5 * 60 * 1000
    } else if hours <= 72 {
        60 * 60 * 1000
    } else {
        4 * 60 * 60 * 1000
    }
}

/// Traffic time series for the given range (hours). Returns
/// { points: [{t, up, down}], bucketMs }.
#[tauri::command]
fn get_traffic_series(state: State<'_, AppState>, hours: i64) -> serde_json::Value {
    let now = chrono::Utc::now().timestamp_millis();
    let from = now - hours * 3600 * 1000;
    let bucket_ms = bucket_width(hours);
    let points = match state.store.series(from, bucket_ms) {
        Ok(rows) => rows
            .into_iter()
            .map(|(t, up, down)| serde_json::json!({ "t": t, "up": up, "down": down }))
            .collect::<Vec<_>>(),
        Err(_) => Vec::new(),
    };
    serde_json::json!({ "points": points, "bucketMs": bucket_ms, "from": from, "to": now })
}

/// Traffic time series for one process in the given range (hours).
#[tauri::command]
fn get_process_series(state: State<'_, AppState>, pid: u32, hours: i64) -> serde_json::Value {
    let now = chrono::Utc::now().timestamp_millis();
    let from = now - hours * 3600 * 1000;
    let bucket_ms = bucket_width(hours);
    let points = match state.store.series_pid(pid, from, bucket_ms) {
        Ok(rows) => rows
            .into_iter()
            .map(|(t, up, down)| serde_json::json!({ "t": t, "up": up, "down": down }))
            .collect::<Vec<_>>(),
        Err(_) => Vec::new(),
    };
    serde_json::json!({ "points": points, "bucketMs": bucket_ms })
}

/// All historical processes (including exited ones) with traffic totals.
#[tauri::command]
fn get_historical_processes(state: State<'_, AppState>) -> Vec<serde_json::Value> {
    match state.store.historical_processes() {
        Ok(rows) => rows
            .into_iter()
            .map(|(pid, name, path, up, down, last_seen)| {
                serde_json::json!({
                    "pid": pid, "name": name, "path": path,
                    "tx": up, "rx": down, "last_seen_ms": last_seen,
                })
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Historical connections for a process (including closed ones).
#[tauri::command]
fn get_connection_history(state: State<'_, AppState>, pid: u32) -> Vec<serde_json::Value> {
    match state.store.connections_for_pid(pid, 500) {
        Ok(rows) => rows
            .into_iter()
            .map(|(ip, port, started, ended, up, down)| {
                let domain = etw::lookup_domain(&ip);
                let location = crate::geo::lookup(&ip).map(|(c, city)| {
                    if city.is_empty() || c == city { c } else { format!("{} {}", c, city) }
                });
                serde_json::json!({
                    "ip": ip, "port": port,
                    "started_at": started, "ended_at": ended,
                    "tx": up, "rx": down,
                    "domain": domain, "location": location,
                })
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Connection duration stats for a process: count, avg seconds, max seconds.
#[tauri::command]
fn get_connection_stats(state: State<'_, AppState>, pid: u32) -> serde_json::Value {
    match state.store.connection_stats(pid) {
        Ok((count, avg, max)) => serde_json::json!({ "count": count, "avgSec": avg, "maxSec": max }),
        Err(_) => serde_json::json!({ "count": 0, "avgSec": 0, "maxSec": 0 }),
    }
}

/// Resource totals for all processes within a time range (hours).
#[tauri::command]
fn get_power_totals_range(state: State<'_, AppState>, hours: i64) -> Vec<serde_json::Value> {
    let now = chrono::Utc::now().timestamp_millis();
    let from = now - hours * 3600 * 1000;
    match state.store.power_totals_range(from, now) {
        Ok(rows) => rows
            .into_iter()
            .map(|(pid, name, path, cpu, cores, mem, integral)| {
                serde_json::json!({
                    "pid": pid, "name": name, "path": path,
                    "cpuTimeMs": cpu, "cpuCores": cores,
                    "memBytes": mem as i64, "memIntegral": integral,
                })
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Snapshot of all processes' CPU/memory stats.
#[tauri::command]
fn get_power_processes() -> Vec<serde_json::Value> {
    power::snapshot()
        .into_iter()
        .map(|p| serde_json::json!({
            "pid": p.pid, "name": p.name, "path": p.path,
            "cpuTimeMs": p.cpu_time_ms, "cpuCores": p.cpu_cores,
            "memBytes": p.mem_bytes, "memIntegral": p.mem_integral,
            "firstSeenMs": p.first_seen_ms, "lastSeenMs": p.last_seen_ms,
        }))
        .collect()
}

/// Power (resource) time series for one process in the given range (hours).
#[tauri::command]
fn get_power_series(state: State<'_, AppState>, pid: u32, hours: i64) -> serde_json::Value {
    let now = chrono::Utc::now().timestamp_millis();
    let from = now - hours * 3600 * 1000;
    let bucket = bucket_width(hours);
    let points = match state.store.power_series(pid, from, bucket) {
        Ok(rows) => rows
            .into_iter()
            .map(|(t, cores, mem, integral)| {
                serde_json::json!({ "t": t, "cores": cores, "mem": mem, "integral": integral })
            })
            .collect::<Vec<_>>(),
        Err(_) => Vec::new(),
    };
    serde_json::json!({ "points": points, "bucketMs": bucket })
}

/// Database file info: path, size on disk, sample count and time span.
#[tauri::command]
fn get_db_info(app: tauri::AppHandle, state: State<'_, AppState>) -> serde_json::Value {
    let data_dir = app.path().app_data_dir().ok();
    let path = data_dir.as_ref().map(|d| d.join("netscope.db"));
    let size = path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()).unwrap_or(0);
    // Include the WAL file (uncommitted-to-main but valid data).
    let wal_size = path.as_ref()
        .map(|p| p.with_extension("db-wal"))
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .unwrap_or(0);
    let (samples, first, last) = state.store.stats().unwrap_or((0, None, None));
    serde_json::json!({
        "path": path.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        "size": size,
        "walSize": wal_size,
        "samples": samples,
        "firstTs": first,
        "lastTs": last,
    })
}

/// Get current data retention days (0 = forever).
#[tauri::command]
fn get_retention_days() -> i64 {
    RETENTION_DAYS.load(Ordering::Relaxed)
}

/// Set data retention days and immediately purge old samples. 0 = forever.
#[tauri::command]
fn set_retention_days(app: tauri::AppHandle, state: State<'_, AppState>, days: i64) -> Result<(), String> {
    let days = days.max(0);
    RETENTION_DAYS.store(days, Ordering::Relaxed);
    if let Some(p) = retention_file(&app) {
        std::fs::write(p, days.to_string()).map_err(|e| e.to_string())?;
    }
    if days > 0 {
        let cutoff = chrono::Utc::now().timestamp_millis() - days * 24 * 3600 * 1000;
        state.store.purge_before(cutoff)?;
    }
    Ok(())
}

/// Per-process totals within the given range (hours).
#[tauri::command]
fn get_totals_range(state: State<'_, AppState>, hours: i64) -> Vec<serde_json::Value> {
    let now = chrono::Utc::now().timestamp_millis();
    let from = now - hours * 3600 * 1000;
    match state.store.totals_range(from, now) {
        Ok(rows) => rows
            .into_iter()
            .map(|(pid, name, up, down)| {
                serde_json::json!({ "pid": pid, "name": name, "up": up, "down": down })
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Extract an executable's icon as a base64 PNG data URL.
#[tauri::command]
fn get_process_icon(path: String) -> Option<String> {
    icon::get_icon(&path)
}

#[tauri::command]
fn block_process(path: String) -> Result<(), String> {
    firewall::block(&path)
}

#[tauri::command]
fn unblock_process(path: String) -> Result<(), String> {
    firewall::unblock(&path)
}

/// Remove a firewall block rule by its rule name (from list_blocked).
#[tauri::command]
fn remove_block_rule(rule_name: String) -> Result<(), String> {
    firewall::remove_block_rule(&rule_name)
}

#[tauri::command]
fn list_blocked() -> Vec<firewall::BlockRule> {
    firewall::list_blocked()
}

#[tauri::command]
fn is_blocked(path: String) -> bool {
    firewall::is_blocked(&path)
}

/// Sync the native title bar theme with the app theme. `dark` = true for dark mode.
#[tauri::command]
fn set_titlebar_theme(app: tauri::AppHandle, dark: bool) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        let hwnd = window.hwnd().map_err(|e| e.to_string())?;
        // Tauri's HWND (windows crate) wraps the raw pointer in field .0
        titlebar::set_dark_mode(hwnd.0, dark)
    } else {
        Ok(())
    }
}

/// Whether a GeoIP database is currently loaded.
#[tauri::command]
fn get_geo_status() -> bool {
    geo::is_loaded()
}

/// Build a localization-friendly error: "code|detail". The frontend maps the
/// code to a localized message and appends the (technical) detail.
fn gerr(code: &str, detail: impl std::fmt::Display) -> String {
    format!("{}|{}", code, detail)
}

/// Detect xdb IP version from the header: 4, 6, or 0 (invalid).
fn xdb_version(path: &std::path::Path) -> u8 {
    let head = match std::fs::read(path) {
        Ok(h) if h.len() >= 18 => h,
        _ => return 0,
    };
    let version = u16::from_le_bytes([head[0], head[1]]);
    if version != 2 && version != 3 {
        return 0;
    }
    let ip_ver = u16::from_le_bytes([head[16], head[17]]);
    if ip_ver == 6 { 6 } else { 4 }
}

/// Import a GeoIP xdb file from a user-selected path into the app data directory,
/// then load it into memory. Auto-detects v4/v6 and stores under the right name.
#[tauri::command]
fn import_geo_database(app: tauri::AppHandle, path: String) -> Result<bool, String> {
    let src = std::path::PathBuf::from(&path);
    if !src.is_file() {
        return Err(gerr("file_not_found", ""));
    }
    let ver = xdb_version(&src);
    if ver == 0 {
        return Err(gerr("bad_format", ""));
    }
    let data_dir = app.path().app_data_dir().map_err(|e| gerr("io", e))?;
    std::fs::create_dir_all(&data_dir).map_err(|e| gerr("io", e))?;
    let name = if ver == 6 { "ip2region_v6.xdb" } else { "ip2region_v4.xdb" };
    let dst = data_dir.join(name);
    std::fs::copy(&src, &dst).map_err(|e| gerr("io", e))?;
    if geo::load(&dst) {
        Ok(true)
    } else {
        Err(gerr("bad_format", ""))
    }
}

/// Download an ip2region xdb (streaming, with progress events), install it into
/// app data and load it into memory. `file_name` decides v4 vs v6 storage.
async fn download_xdb(app: &tauri::AppHandle, urls: &[&str], file_name: &str, expect_ver: u8) -> Result<bool, String> {
    use std::io::Write;

    const MIN_LEN: u64 = 256 + 8; // header + at least one vector-index entry

    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(20))
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| gerr("network", e))?;

    let data_dir = app.path().app_data_dir().map_err(|e| gerr("io", e))?;
    std::fs::create_dir_all(&data_dir).map_err(|e| gerr("io", e))?;
    let tmp_name = format!("{}.downloading", file_name);
    let tmp = data_dir.join(&tmp_name);

    let mut last_error = String::new();
    let mut succeeded = false;

    for url in urls {
        let resp = match client.get(*url).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_error = gerr("http", r.status());
                continue;
            }
            Err(e) => {
                last_error = gerr("network", e);
                continue;
            }
        };

        let total = resp.content_length().unwrap_or(0);
        let mut file = match std::fs::File::create(&tmp) {
            Ok(f) => f,
            Err(e) => {
                last_error = gerr("io", e);
                continue;
            }
        };

        let mut resp = resp;
        let mut downloaded: u64 = 0;
        let mut io_error = None;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(e) = file.write_all(&chunk) {
                        io_error = Some(gerr("io", e));
                        break;
                    }
                    downloaded += chunk.len() as u64;
                    let _ = app.emit(
                        "geo-download-progress",
                        serde_json::json!({ "downloaded": downloaded, "total": total }),
                    );
                }
                Ok(None) => break,
                Err(e) => {
                    io_error = Some(gerr("network", e));
                    break;
                }
            }
        }
        drop(file);

        if let Some(e) = io_error {
            last_error = e;
            let _ = std::fs::remove_file(&tmp);
            continue;
        }
        if downloaded < MIN_LEN {
            last_error = gerr("too_small", downloaded);
            let _ = std::fs::remove_file(&tmp);
            continue;
        }
        succeeded = true;
        break;
    }

    if !succeeded {
        let _ = std::fs::remove_file(&tmp);
        return Err(last_error);
    }

    if xdb_version(&tmp) != expect_ver {
        let _ = std::fs::remove_file(&tmp);
        return Err(gerr("bad_format", "unexpected ip version"));
    }
    if !geo::load(&tmp) {
        let _ = std::fs::remove_file(&tmp);
        return Err(gerr("load_failed", ""));
    }

    let dst = data_dir.join(file_name);
    std::fs::copy(&tmp, &dst).map_err(|e| gerr("io", e))?;
    let _ = std::fs::remove_file(&tmp);

    if !geo::load(&dst) {
        return Err(gerr("bad_format", ""));
    }
    Ok(true)
}

/// Download the latest ip2region v4 xdb.
#[tauri::command]
async fn download_geo_database(app: tauri::AppHandle) -> Result<bool, String> {
    const URLS: &[&str] = &[
        "https://cdn.jsdelivr.net/gh/lionsoul2014/ip2region@master/data/ip2region_v4.xdb",
        "https://raw.githubusercontent.com/lionsoul2014/ip2region/master/data/ip2region_v4.xdb",
    ];
    download_xdb(&app, URLS, "ip2region_v4.xdb", 4).await
}

/// Download the latest ip2region v6 xdb (for IPv6 geolocation).
#[tauri::command]
async fn download_geo_database_v6(app: tauri::AppHandle) -> Result<bool, String> {
    const URLS: &[&str] = &[
        "https://cdn.jsdelivr.net/gh/lionsoul2014/ip2region@master/data/ip2region_v6.xdb",
        "https://raw.githubusercontent.com/lionsoul2014/ip2region/master/data/ip2region_v6.xdb",
    ];
    download_xdb(&app, URLS, "ip2region_v6.xdb", 6).await
}

/// Remove one GeoIP database (v4 or v6) from app data and unload it.
#[tauri::command]
fn remove_geo_database(app: tauri::AppHandle, which: String) -> Result<(), String> {
    let data_dir = app.path().app_data_dir().map_err(|e| gerr("io", e))?;
    let name = if which == "v6" { "ip2region_v6.xdb" } else { "ip2region_v4.xdb" };
    let path = data_dir.join(name);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| gerr("io", e))?;
    }
    geo::unload_one(if which == "v6" { 6 } else { 4 });
    Ok(())
}

/// Manually (re)load one GeoIP database from app data (no file dialog).
#[tauri::command]
fn load_geo_database(app: tauri::AppHandle, which: String) -> Result<bool, String> {
    let data_dir = app.path().app_data_dir().map_err(|e| gerr("io", e))?;
    let name = if which == "v6" { "ip2region_v6.xdb" } else { "ip2region_v4.xdb" };
    let path = data_dir.join(name);
    if !path.exists() {
        return Err(gerr("no_file", ""));
    }
    if geo::load(&path) {
        Ok(true)
    } else {
        Err(gerr("bad_format", ""))
    }
}

/// GeoIP database info for both v4 and v6 libraries.
#[tauri::command]
fn get_geo_info(app: tauri::AppHandle) -> serde_json::Value {
    let data_dir = app.path().app_data_dir().ok();
    let info = |name: &str| -> serde_json::Value {
        let path = data_dir.as_ref().map(|d| d.join(name));
        let file_exists = path.as_ref().map(|p| p.is_file()).unwrap_or(false);
        let size = path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()).unwrap_or(0);
        serde_json::json!({
            "fileExists": file_exists,
            "size": size,
            "path": path.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        })
    };
    serde_json::json!({
        "loaded": geo::is_loaded(),
        "v4": info("ip2region_v4.xdb"),
        "v6": info("ip2region_v6.xdb"),
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // A second instance was launched: focus the existing window.
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .setup(|app| {
            let handle = app.handle().clone();

            // System tray icon with Show / Quit menu.
            let show_item = MenuItem::with_id(app, "show", "显示窗口", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;
            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().cloned().ok_or("no window icon")?)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let tauri::tray::TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        if let Some(w) = tray.app_handle().get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                })
                .build(app)?;

            // Minimize to tray on window close instead of quitting.
            if let Some(window) = app.get_webview_window("main") {
                let w = window.clone();
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = w.hide();
                    }
                });
            }

            // Dynamically size the window to a target PHYSICAL size, adapting to
            // whatever DPI scaling the user currently has (100%, 125%, 150%, ...).
            // Tauri's width/height config is in logical pixels, which get scaled
            // by Windows. We compute logical = physical / scale so the window
            // appears at the same physical size regardless of display scaling.
            const TARGET_PHYSICAL_W: f64 = 1200.0;
            const TARGET_PHYSICAL_H: f64 = 800.0;
            if let Ok(Some(monitor)) = handle.primary_monitor() {
                let scale = monitor.scale_factor();
                if scale > 0.0 {
                    if let Some(window) = handle.get_webview_window("main") {
                        let lw = (TARGET_PHYSICAL_W / scale).round() as u32;
                        let lh = (TARGET_PHYSICAL_H / scale).round() as u32;
                        let _ = window.set_size(tauri::LogicalSize::new(lw, lh));
                    }
                }
            }

            // Open SQLite under app data dir
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to resolve app data dir");
            std::fs::create_dir_all(&data_dir).ok();
            let db_path = data_dir.join("netscope.db");
            let store = Store::open(db_path).expect("failed to open database");

            // Load data retention setting and apply once at startup.
            let retention = load_retention(app.handle());
            if retention > 0 {
                let cutoff = chrono::Utc::now().timestamp_millis() - retention * 24 * 3600 * 1000;
                let _ = store.purge_before(cutoff);
            }

            // Initialize offline GeoIP database: prefer next to the executable,
            // then app data directory.
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()));
            let mut geo_candidates = vec![
                exe_dir.clone().map(|d| d.join("ip2region_v4.xdb")),
                Some(data_dir.join("ip2region_v4.xdb")),
            ];
            for name in ["ip2region_v6.xdb"] {
                geo_candidates.push(exe_dir.clone().map(|d| d.join(name)));
                geo_candidates.push(Some(data_dir.join(name)));
            }
            for candidate in geo_candidates.into_iter().flatten() {
                if candidate.exists() {
                    geo::load(&candidate);
                }
            }

            let state = AppState {
                store,
                resolver: ProcResolver::new(),
            };
            app.manage(state);

            // Start ETW collector (requires admin; handled gracefully)
            if let Err(e) = etw::start_collector() {
                eprintln!("[netscope] failed to start ETW: {}", e);
            }

            // Initial CPU/memory sample so the resource view is populated.
            power::sample_all();

            // Recover domain names from the OS DNS resolver cache at startup.
            dns_cache::refresh(&etw::dns_map());
            dns_cache::refresh_hosts(&etw::dns_map());

            // Background ticker: emit realtime process list + persist samples
            let resolver_for_tick = Arc::new(ProcResolver::new());
            let resolver_tick = resolver_for_tick.clone();
            std::thread::spawn(move || {
                let mut last_tx: std::collections::HashMap<u32, (u64, u64)> =
                    std::collections::HashMap::new();
                let mut ticks = 0u64;
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    ticks += 1;

                    // Sample per-process CPU/memory and persist power samples.
                    power::sample_all();
                    if let Some(st) = handle.try_state::<AppState>() {
                        let now = chrono::Utc::now().timestamp_millis();
                        for p in power::snapshot() {
                            let _ = st.store.upsert_process(p.pid, &p.name, &p.path, now);
                            let _ = st.store.add_power_sample(
                                now, p.pid, p.cpu_time_ms as i64,
                                p.cpu_cores, p.mem_bytes as i64, p.mem_integral,
                            );
                        }
                    }

                    // Refresh DNS cache every 30s to recover cached resolutions.
                    if ticks % 15 == 1 {
                        dns_cache::refresh(&etw::dns_map());
                        dns_cache::refresh_hosts(&etw::dns_map());
                    }
                    // Purge expired samples once per hour (1800 ticks).
                    if ticks % 1800 == 0 {
                        let days = RETENTION_DAYS.load(Ordering::Relaxed);
                        if days > 0 {
                            if let Some(st) = handle.try_state::<AppState>() {
                                let cutoff = chrono::Utc::now().timestamp_millis() - days * 24 * 3600 * 1000;
                                let _ = st.store.purge_before(cutoff);
                            }
                        }
                    }
                    let views = build_views(&resolver_tick);
                    let _ = handle.emit("traffic-update", &views);

                    // Persist deltas to SQLite via app state
                    if let Some(st) = handle.try_state::<AppState>() {
                        let now = chrono::Utc::now().timestamp_millis();
                        for v in &views {
                            let prev = last_tx.get(&v.pid).copied().unwrap_or((0, 0));
                            let up = v.tx.saturating_sub(prev.0);
                            let down = v.rx.saturating_sub(prev.1);
                            if up > 0 || down > 0 {
                                let _ = st.store.upsert_process(v.pid, &v.name, &v.path, now);
                                let _ = st.store.add_sample(now, v.pid, up, down);
                            }
                            last_tx.insert(v.pid, (v.tx, v.rx));

                            // Persist connection snapshots every 10s for history.
                            if ticks % 5 == 0 {
                                let _ = st.store.upsert_process(v.pid, &v.name, &v.path, now);
                                for r in &v.remotes {
                                    let ended = if r.state == "closed" {
                                        Some(r.last_seen_ms as i64)
                                    } else {
                                        None
                                    };
                                    let proto = if r.state == "udp" { 1 } else { 0 };
                                    let _ = st.store.upsert_connection(
                                        v.pid, proto, &r.ip, r.port,
                                        r.first_seen_ms as i64, ended,
                                        r.tx as i64, r.rx as i64,
                                    );
                                }
                            }
                        }
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_processes,
            get_etw_status,
            get_totals,
            get_traffic_series,
            get_process_series,
            get_db_info,
            get_power_processes,
            get_power_totals_range,
            get_power_series,
            get_historical_processes,
            get_connection_history,
            get_connection_stats,
            get_retention_days,
            set_retention_days,
            get_totals_range,
            get_process_icon,
            block_process,
            unblock_process,
            remove_block_rule,
            list_blocked,
            is_blocked,
            set_titlebar_theme,
            get_geo_status,
            import_geo_database,
            download_geo_database,
            download_geo_database_v6,
            remove_geo_database,
            load_geo_database,
            get_geo_info
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
