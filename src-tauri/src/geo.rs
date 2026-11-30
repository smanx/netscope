//! Offline GeoIP lookup using ip2region v2 xdb (ip2region_v4.xdb).
//!
//! xdb format:
//!   - Header 256 bytes: version(u16), policy(u16), created(u32),
//!     start_index_ptr(u32), end_index_ptr(u32)  [all little-endian]
//!   - Vector index: 256*256 entries of 8 bytes each = [start_ptr(u32), end_ptr(u32)]
//!   - Segment index: 14-byte records [start_ip(u32), end_ip(u32), data_len(u16), data_ptr(u32)]
//!   - Data: UTF-8 "country|province|city|isp|country_code"
//!
//! Query: use first 2 IP bytes to locate the vector-index slot, then binary
//! search the segment index for the range containing the IP.

use std::path::PathBuf;
use std::sync::Mutex;

const HEADER_LEN: usize = 256;
const VEC_ENTRY: usize = 8;
const SEG_SIZE: usize = 14;

/// GeoIP database. Stored as Mutex<Option<>> so it can be imported/reloaded at runtime.
static DB: Mutex<Option<Xdb>> = Mutex::new(None);

struct Xdb {
    data: Vec<u8>,
    vec_start: usize,
}

impl Xdb {
    fn open(path: &PathBuf) -> Option<Self> {
        let data = std::fs::read(path).ok()?;
        if data.len() < HEADER_LEN + 8 {
            return None;
        }
        // Validate version
        let version = u16::from_le_bytes(data[0..2].try_into().ok()?);
        if version != 2 && version != 3 {
            return None;
        }
        Some(Self {
            data,
            vec_start: HEADER_LEN,
        })
    }

    fn lookup(&self, ip: &str) -> Option<(String, String)> {
        let octets = ip.parse::<std::net::Ipv4Addr>().ok()?.octets();
        let ip_num = u32::from_be_bytes(octets);
        let il0 = (ip_num >> 24) & 0xFF;
        let il1 = (ip_num >> 16) & 0xFF;

        // Vector index slot
        let idx = (il0 as usize) * 256 * VEC_ENTRY + (il1 as usize) * VEC_ENTRY;
        let off = self.vec_start + idx;
        if off + VEC_ENTRY > self.data.len() {
            return None;
        }
        let s_ptr = u32::from_le_bytes(self.data[off..off + 4].try_into().ok()?) as usize;
        let e_ptr = u32::from_le_bytes(self.data[off + 4..off + 8].try_into().ok()?) as usize;
        if s_ptr >= e_ptr || e_ptr > self.data.len() {
            return None;
        }
        let count = (e_ptr - s_ptr) / SEG_SIZE;
        if count == 0 {
            return None;
        }

        // Binary search: find the LAST record whose start_ip <= ip
        let mut lo = 0usize;
        let mut hi = count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let p = s_ptr + mid * SEG_SIZE;
            if p + SEG_SIZE > self.data.len() {
                break;
            }
            let start_ip = u32::from_le_bytes(self.data[p..p + 4].try_into().ok()?);
            if start_ip <= ip_num {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == 0 {
            return None;
        }
        let p = s_ptr + (lo - 1) * SEG_SIZE;
        if p + SEG_SIZE > self.data.len() {
            return None;
        }
        let end_ip = u32::from_le_bytes(self.data[p + 4..p + 8].try_into().ok()?);
        if ip_num > end_ip {
            return None;
        }
        let data_len = u16::from_le_bytes(self.data[p + 8..p + 10].try_into().ok()?) as usize;
        let data_ptr = u32::from_le_bytes(self.data[p + 10..p + 14].try_into().ok()?) as usize;
        if data_ptr + data_len > self.data.len() {
            return None;
        }
        let region = std::str::from_utf8(&self.data[data_ptr..data_ptr + data_len]).ok()?;

        // Format: country|province|city|isp|country_code
        let parts: Vec<&str> = region.split('|').collect();
        let country = parts.get(0).copied().unwrap_or("").trim();
        let province = parts.get(1).copied().unwrap_or("").trim();
        let city = parts.get(2).copied().unwrap_or("").trim();
        let isp = parts.get(3).copied().unwrap_or("").trim();
        let code = parts.get(4).copied().unwrap_or("").trim();

        // Build a readable location string.
        let mut loc = String::new();
        if !country.is_empty() {
            loc.push_str(country);
        }
        if !province.is_empty() && province != country {
            if !loc.is_empty() { loc.push('–'); }
            loc.push_str(province);
        }
        if !city.is_empty() && city != province {
            if !loc.is_empty() { loc.push('–'); }
            loc.push_str(city);
        }
        // For overseas (country in English), append ISP if meaningful
        if code != "CN" && !isp.is_empty() && isp != "0" {
            if !loc.is_empty() { loc.push(' '); }
            loc.push_str(isp);
        }
        // For China, keep province/city; append country code marker for clarity
        if loc.is_empty() {
            return None;
        }
        Some((loc, String::new()))
    }
}

/// Load / replace the GeoIP DB from a path. Safe to call repeatedly at runtime.
/// Returns true if the database was loaded successfully.
pub fn load(path: &PathBuf) -> bool {
    match Xdb::open(path) {
        Some(db) => {
            if let Ok(mut guard) = DB.lock() {
                *guard = Some(db);
                return true;
            }
            false
        }
        None => false,
    }
}

/// Whether a GeoIP database is currently loaded.
pub fn is_loaded() -> bool {
    DB.lock().map(|g| g.is_some()).unwrap_or(false)
}

/// Unload the GeoIP database from memory (file on disk is left untouched unless removed separately).
pub fn unload() {
    if let Ok(mut guard) = DB.lock() {
        *guard = None;
    }
}

/// Lookup (location, detail) for an IPv4 address.
pub fn lookup(ip: &str) -> Option<(String, String)> {
    let guard = DB.lock().ok()?;
    let db = guard.as_ref()?;
    db.lookup(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_xdb_lookup() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ip2region_v4.xdb");
        if !path.exists() {
            eprintln!("ip2region_v4.xdb not present, skipping");
            return;
        }
        load(&path);
        for ip in ["8.8.8.8", "1.1.1.1", "114.114.114.114", "223.5.5.5", "36.152.44.95", "58.251.87.189", "150.171.28.11"] {
            println!("{} -> {:?}", ip, lookup(ip));
        }
    }
}
