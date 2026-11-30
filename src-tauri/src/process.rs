//! Resolve PID -> executable name/path via Win32.

use std::collections::HashMap;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

pub struct ProcResolver {
    cache: Mutex<HashMap<u32, Option<(String, String)>>>,
}

impl ProcResolver {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// Return (name, full_path) for a PID, or None if it exited / access denied.
    pub fn resolve(&self, pid: u32) -> Option<(String, String)> {
        // cached?
        if let Ok(map) = self.cache.lock() {
            if let Some(v) = map.get(&pid) {
                return v.clone();
            }
        }

        let result = unsafe { query_process(pid) };

        if let Ok(mut map) = self.cache.lock() {
            map.insert(pid, result.clone());
        }
        result
    }
}

unsafe fn query_process(pid: u32) -> Option<(String, String)> {
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if handle.is_null() {
        return None;
    }

    let mut buf = [0u16; 32768];
    let mut size = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
    CloseHandle(handle);

    if ok == 0 || size == 0 {
        return None;
    }

    let path = String::from_utf16_lossy(&buf[..size as usize]);
    let name = path
        .rsplit('\\')
        .next()
        .unwrap_or(&path)
        .to_string();
    Some((name, path))
}
