#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};

const TASK_NAME: &str = "NetScope";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn to_wide(s: &OsString) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Whether the elevated scheduled task is registered.
fn task_installed() -> bool {
    Command::new("schtasks.exe")
        .args(["/query", "/tn", TASK_NAME, "/fo", "csv", "/nh"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Launch the elevated instance via the pre-registered scheduled task (no UAC prompt).
fn launch_via_task() -> bool {
    Command::new("schtasks.exe")
        .args(["/run", "/tn", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Fallback: self-elevate with a UAC prompt (only when no task is installed).
fn self_elevate() {
    let exe = std::env::current_exe().unwrap_or_default();
    let mut exe_w = to_wide(&exe.into_os_string());

    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let args_joined = args
        .iter()
        .map(|a| a.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ");
    let mut args_w: Vec<u16> = args_joined.encode_utf16().chain(std::iter::once(0)).collect();

    let verb: Vec<u16> = "runas".encode_utf16().chain(std::iter::once(0)).collect();

    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            exe_w.as_mut_ptr(),
            args_w.as_mut_ptr(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        );
    }
}

fn main() {
    unsafe {
        if IsUserAnAdmin() == 0 {
            // Preferred: start via the already-elevated scheduled task (no UAC).
            if task_installed() && launch_via_task() {
                return;
            }
            // Fallback: no task installed, self-elevate once with UAC.
            self_elevate();
            return;
        }
    }

    netscope::run()
}
