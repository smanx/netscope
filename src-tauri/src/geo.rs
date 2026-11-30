//! Offline GeoIP lookup using ip2region xdb (v4 and v6).
//!
//! xdb format (v2/v3):
//!   - Header 256 bytes: version(u16@0), policy(u16@2), created(u32@4),
//!     start_ptr(u32@8), end_ptr(u32@12), ip_version(u16@16), ptr_bytes(u16@18)
//!   - Vector index: 256*256 entries of 8 bytes [start_ptr(u32), end_ptr(u32)]
//!   - Segment index: v4 = 14 bytes [start(4), end(4), len(2), ptr(4)]
//!                    v6 = 38 bytes [start(16), end(16), len(2), ptr(4)]
//!   - Data: UTF-8 "country|province|city|isp|country_code"
//!
//! IP bytes use network (big-endian) order and compare byte-wise.

use std::path::PathBuf;
use std::sync::Mutex;

const HEADER_LEN: usize = 256;
const VEC_ENTRY: usize = 8;

/// GeoIP databases. Stored as Mutex<Option<>> so they can be imported at runtime.
/// v4 library handles IPv4; v6 library handles IPv6 (and IPv4-mapped).
static DB4: Mutex<Option<Xdb>> = Mutex::new(None);
static DB6: Mutex<Option<Xdb>> = Mutex::new(None);

struct Xdb {
    data: Vec<u8>,
    vec_start: usize,
    ip_version: u8,
    seg_size: usize,
}

impl Xdb {
    fn open(path: &PathBuf) -> Option<Self> {
        let data = std::fs::read(path).ok()?;
        if data.len() < HEADER_LEN + VEC_ENTRY {
            return None;
        }
        let version = u16::from_le_bytes(data[0..2].try_into().ok()?);
        if version != 2 && version != 3 {
            return None;
        }
        // ip_version field was introduced with v3; older v4 files store 0/4 there.
        let ip_version = if data.len() >= 18 {
            u16::from_le_bytes(data[16..18].try_into().ok()?) as u8
        } else {
            4
        };
        let ip_version = if ip_version == 6 { 6 } else { 4 };
        let seg_size = if ip_version == 6 { 38 } else { 14 };
        // Minimum vector-index size sanity check.
        if data.len() < HEADER_LEN + 256 * 256 * VEC_ENTRY {
            return None;
        }
        Some(Self {
            data,
            vec_start: HEADER_LEN,
            ip_version,
            seg_size,
        })
    }

    fn ip_bytes(&self, ip: &str) -> Option<Vec<u8>> {
        match ip.parse::<std::net::IpAddr>().ok()? {
            std::net::IpAddr::V4(v4) => {
                let b = v4.octets().to_vec();
                if self.ip_version == 6 {
                    // IPv4-mapped IPv6 for the v6 library.
                    let mut v6 = vec![0u8; 16];
                    v6[10] = 0xff;
                    v6[11] = 0xff;
                    v6[12..16].copy_from_slice(&b);
                    Some(v6)
                } else {
                    Some(b)
                }
            }
            std::net::IpAddr::V6(v6) => {
                if self.ip_version == 6 {
                    Some(v6.octets().to_vec())
                } else {
                    None
                }
            }
        }
    }

    fn lookup(&self, ip: &str) -> Option<(String, String)> {
        let ipb = self.ip_bytes(ip)?;
        let n = ipb.len();
        let il0 = ipb[0] as usize;
        let il1 = ipb[1] as usize;

        let idx = il0 * 256 * VEC_ENTRY + il1 * VEC_ENTRY;
        let off = self.vec_start + idx;
        if off + VEC_ENTRY > self.data.len() {
            return None;
        }
        let s_ptr = u32::from_le_bytes(self.data[off..off + 4].try_into().ok()?) as usize;
        let e_ptr = u32::from_le_bytes(self.data[off + 4..off + 8].try_into().ok()?) as usize;
        if s_ptr == 0 || e_ptr == 0 || s_ptr >= e_ptr || e_ptr > self.data.len() {
            return None;
        }
        let count = (e_ptr - s_ptr) / self.seg_size;
        if count == 0 {
            return None;
        }

        // Binary search: find the LAST record whose start_ip <= ip (byte-wise).
        let mut lo = 0usize;
        let mut hi = count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let p = s_ptr + mid * self.seg_size;
            if p + self.seg_size > self.data.len() {
                break;
            }
            let start = &self.data[p..p + n];
            if start <= ipb.as_slice() {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == 0 {
            return None;
        }
        let p = s_ptr + (lo - 1) * self.seg_size;
        if p + self.seg_size > self.data.len() {
            return None;
        }
        let end = &self.data[p + n..p + 2 * n];
        if ipb.as_slice() > end {
            return None;
        }
        let dpos = p + 2 * n;
        let data_len = u16::from_le_bytes(self.data[dpos..dpos + 2].try_into().ok()?) as usize;
        let data_ptr = u32::from_le_bytes(self.data[dpos + 2..dpos + 6].try_into().ok()?) as usize;
        if data_ptr + data_len > self.data.len() {
            return None;
        }
        let region = std::str::from_utf8(&self.data[data_ptr..data_ptr + data_len]).ok()?;

        let parts: Vec<&str> = region.split('|').collect();
        let country = parts.get(0).copied().unwrap_or("").trim();
        let province = parts.get(1).copied().unwrap_or("").trim();
        let city = parts.get(2).copied().unwrap_or("").trim();
        let isp = parts.get(3).copied().unwrap_or("").trim();
        let code = parts.get(4).copied().unwrap_or("").trim();

        let mut loc = String::new();
        if !country.is_empty() && country != "0" {
            loc.push_str(country);
        }
        if !province.is_empty() && province != "0" && province != country {
            if !loc.is_empty() { loc.push('–'); }
            loc.push_str(province);
        }
        if !city.is_empty() && city != "0" && city != province {
            if !loc.is_empty() { loc.push('–'); }
            loc.push_str(city);
        }
        if code != "CN" && !isp.is_empty() && isp != "0" {
            if !loc.is_empty() { loc.push(' '); }
            loc.push_str(isp);
        }
        if loc.is_empty() {
            return None;
        }
        Some((loc, String::new()))
    }
}

/// Load / replace a GeoIP DB from a path. Auto-detects v4/v6 from the header.
/// Returns true if loaded successfully.
pub fn load(path: &PathBuf) -> bool {
    match Xdb::open(path) {
        Some(db) => {
            let is_v6 = db.ip_version == 6;
            let target = if is_v6 { &DB6 } else { &DB4 };
            if let Ok(mut guard) = target.lock() {
                *guard = Some(db);
                return true;
            }
            false
        }
        None => false,
    }
}

/// Whether any GeoIP database is loaded.
pub fn is_loaded() -> bool {
    DB4.lock().map(|g| g.is_some()).unwrap_or(false)
        || DB6.lock().map(|g| g.is_some()).unwrap_or(false)
}

/// Unload all GeoIP databases from memory.
pub fn unload() {
    if let Ok(mut g) = DB4.lock() { *g = None; }
    if let Ok(mut g) = DB6.lock() { *g = None; }
}

/// Unload one GeoIP database (4 or 6) from memory.
pub fn unload_one(version: u8) {
    if version == 6 {
        if let Ok(mut g) = DB6.lock() { *g = None; }
    } else {
        if let Ok(mut g) = DB4.lock() { *g = None; }
    }
}

/// Lookup (location, detail). Tries v4 library first for IPv4, then v6.
pub fn lookup(ip: &str) -> Option<(String, String)> {
    let is_v6 = ip.parse::<std::net::IpAddr>()
        .map(|a| matches!(a, std::net::IpAddr::V6(_)))
        .unwrap_or(false);
    if !is_v6 {
        if let Ok(g) = DB4.lock() {
            if let Some(db) = g.as_ref() {
                if let Some(r) = db.lookup(ip) { return Some(r); }
            }
        }
    }
    if let Ok(g) = DB6.lock() {
        if let Some(db) = g.as_ref() {
            if let Some(r) = db.lookup(ip) { return Some(r); }
        }
    }
    None
}
