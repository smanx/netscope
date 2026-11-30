//! Native Windows title bar dark/light mode via DWM API.
//! Tauri uses the OS-drawn title bar (decorations: true), which by default
//! follows the *system* theme. We override it per-window so it matches the
//! app's own theme toggle.

use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};

/// Set the native title bar to dark (true) or light (false).
/// `hwnd_raw` is the raw HWND pointer from Tauri's `window.hwnd()`.
pub fn set_dark_mode(hwnd_raw: *mut core::ffi::c_void, dark: bool) -> Result<(), String> {
    let value: i32 = if dark { 1 } else { 0 };
    unsafe {
        let hr = DwmSetWindowAttribute(
            hwnd_raw,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &value as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        if hr < 0 {
            return Err(format!("DwmSetWindowAttribute failed: HRESULT {}", hr));
        }
    }
    Ok(())
}
