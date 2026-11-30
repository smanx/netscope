//! Extract a Windows executable's icon and return it as a base64 PNG data URL.
//! Uses SHGetFileInfoW -> HICON -> GetIconInfo -> HBITMAP -> DIB bits -> PNG.

use base64::Engine;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::Mutex;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW,
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::UI::Shell::{SHGetFileInfoW, SHGFI_ICON, SHGFI_SMALLICON};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

static ICON_CACHE: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

fn to_wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

unsafe fn extract_icon_png(path: &str) -> Option<String> {
    let wide = to_wide(OsStr::new(path));
    let mut info = std::mem::zeroed::<windows_sys::Win32::UI::Shell::SHFILEINFOW>();
    let ret = SHGetFileInfoW(
        wide.as_ptr(),
        0,
        &mut info,
        std::mem::size_of::<windows_sys::Win32::UI::Shell::SHFILEINFOW>() as u32,
        SHGFI_ICON | SHGFI_SMALLICON,
    );
    if ret == 0 || info.hIcon.is_null() {
        return None;
    }
    let hicon = info.hIcon;

    // HICON -> ICONINFO -> HBITMAP (color)
    let mut ii: ICONINFO = std::mem::zeroed();
    if GetIconInfo(hicon, &mut ii) == 0 {
        return None;
    }
    let hbm = ii.hbmColor;
    if hbm.is_null() {
        // Fall back to mask
        if ii.hbmMask.is_null() {
            return None;
        }
        let _ = DeleteObject(ii.hbmMask as *mut core::ffi::c_void);
        return None;
    }

    let mut bitmap: BITMAP = std::mem::zeroed();
    let got = GetObjectW(
        hbm as *mut core::ffi::c_void,
        std::mem::size_of::<BITMAP>() as i32,
        &mut bitmap as *mut _ as *mut core::ffi::c_void,
    );
    if got == 0 {
        let _ = DeleteObject(hbm as *mut core::ffi::c_void);
        let _ = DeleteObject(ii.hbmMask as *mut core::ffi::c_void);
        return None;
    }
    let w = bitmap.bmWidth;
    let h = bitmap.bmHeight;
    if w <= 0 || h <= 0 {
        let _ = DeleteObject(hbm as *mut core::ffi::c_void);
        let _ = DeleteObject(ii.hbmMask as *mut core::ffi::c_void);
        return None;
    }

    let hdc = CreateCompatibleDC(std::ptr::null_mut());
    if hdc.is_null() {
        let _ = DeleteObject(hbm as *mut core::ffi::c_void);
        let _ = DeleteObject(ii.hbmMask as *mut core::ffi::c_void);
        return None;
    }

    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h, // top-down
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        biSizeImage: 0,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };

    let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
    let ok = GetDIBits(
        hdc,
        hbm,
        0,
        h as u32,
        pixels.as_mut_ptr() as *mut core::ffi::c_void,
        &mut bi,
        DIB_RGB_COLORS,
    );
    DeleteDC(hdc);
    let _ = DeleteObject(hbm as *mut core::ffi::c_void);
    let _ = DeleteObject(ii.hbmMask as *mut core::ffi::c_void);
    if ok == 0 {
        return None;
    }

    // BGRA -> RGBA
    let count = (w as usize) * (h as usize);
    let mut rgba = vec![0u8; count * 4];
    for i in 0..count {
        let si = i * 4;
        let di = i * 4;
        rgba[di] = pixels[si + 2];     // R
        rgba[di + 1] = pixels[si + 1]; // G
        rgba[di + 2] = pixels[si];     // B
        // Use mask alpha if needed; 32-bit icons already carry alpha
        rgba[di + 3] = pixels[si + 3];
    }

    let mut png_buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_buf, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png_buf);
    Some(format!("data:image/png;base64,{}", b64))
}

/// Get an icon data URL for an executable path. Cached. None if unavailable.
pub fn get_icon(path: &str) -> Option<String> {
    {
        let guard = ICON_CACHE.lock().ok()?;
        if let Some(map) = guard.as_ref() {
            if let Some(v) = map.get(path) {
                return v.clone();
            }
        }
    }
    let result = unsafe { extract_icon_png(path) };
    if let Ok(mut guard) = ICON_CACHE.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        map.insert(path.to_string(), result.clone());
    }
    result
}
