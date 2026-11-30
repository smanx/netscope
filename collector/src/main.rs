mod etw;

use std::fs::OpenOptions;
use std::io::Write;
use std::ptr;
use std::thread;
use std::time::Duration;
use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};

const LOG_PATH: &str = "C:\\Users\\cc\\AppData\\Local\\Temp\\opencode\\netscope-poc.log";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn self_elevate() {
    let exe = std::env::current_exe().unwrap_or_default();
    let exe_w = wide(&exe.to_string_lossy());
    let verb = wide("runas");
    unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            exe_w.as_ptr(),
            ptr::null(),
            ptr::null(),
            1,
        );
    }
}

fn log(line: &str) {
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(LOG_PATH) {
        let _ = writeln!(f, "{}", line);
    }
    println!("{}", line);
}

fn human(n: u64) -> String {
    const U: &[&str] = &["B", "KB", "MB", "GB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{:.2}{}", v, U[i])
}

fn main() {
    unsafe {
        if IsUserAnAdmin() == 0 {
            println!("[netscope] 需要管理员权限（内核 ETW 采集），正在请求提权...");
            self_elevate();
            return;
        }
    }

    log("============================================================");
    log(" NetScope PoC — Microsoft-Windows-Kernel-Network 实时采集");
    log(&format!(" 日志: {}", LOG_PATH));
    log("============================================================");
    etw::start_collector().expect("启动 ETW 采集失败");

    let stats = etw::stats();
    loop {
        thread::sleep(Duration::from_secs(2));
        let m = stats.lock().unwrap();
        if m.is_empty() {
            log("(暂无数据，等待网络活动...)");
            continue;
        }

        log("");
        log("=== 进程流量（累计，非零远端） ===");
        log(&format!("{:>8} {:>12} {:>12}  {}", "PID", "上行", "下行", "主要远端 IP:端口 (上/下)"));
        let mut rows: Vec<_> = m.values().collect();
        rows.sort_by_key(|p| std::cmp::Reverse(p.tx + p.rx));
        for p in rows.iter().take(20) {
            let top = p
                .remotes
                .iter()
                .max_by_key(|(_, (t, r))| t + r)
                .map(|(k, (t, r))| format!("{} ({}/{})", k, human(*t), human(*r)))
                .unwrap_or_default();
            log(&format!("{:>8} {:>12} {:>12}  {}", p.pid, human(p.tx), human(p.rx), top));
        }
    }
}
