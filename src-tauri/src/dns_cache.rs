//! Recover domain names for IPs that were resolved before NetScope started,
//! or whose DNS-Client ETW event 3008 never fired (answer came from cache).
//!
//! Strategy: enumerate cached host names via DnsGetCacheDataTable (the Name
//! field is reliable), then resolve each name with DnsQueryW from the local
//! resolver cache (DNS_QUERY_NO_WIRE_QUERY) to obtain its A/AAAA addresses.
//! This builds an IP -> domain map that complements the ETW DNS collector.

use std::collections::HashSet;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

#[repr(C)]
struct DnsCacheEntry {
    next: *const DnsCacheEntry,
    name: *const u16,
    ty: u16,
    data_length: u16,
    data: [u8; 1],
}

#[repr(C)]
struct DnsRecord {
    next: *const DnsRecord,
    p_name: *const u16,
    w_type: u16,
    w_data_length: u16,
    // A: 4-byte IPv4 at data[0..4]; AAAA: 16-byte IPv6 at data[0..16].
    data: [u8; 16],
}

#[link(name = "dnsapi")]
extern "system" {
    fn DnsGetCacheDataTable(cache: *mut *const DnsCacheEntry) -> i32;
    #[link_name = "DnsQuery_W"]
    fn DnsQueryW(
        name: *const u16,
        ty: u16,
        options: u32,
        servers: *const core::ffi::c_void,
        result: *mut *const DnsRecord,
        reserved: *mut core::ffi::c_void,
    ) -> i32;
    fn DnsFree(data: *const core::ffi::c_void, free_type: u32);
}

const DNS_FREE_FLAT: u32 = 0;
const DNS_FREE_RECORD_LIST: u32 = 1;
const DNS_TYPE_A: u16 = 1;
const DNS_TYPE_AAAA: u16 = 28;
const DNS_QUERY_NO_WIRE_QUERY: u32 = 0x0000_0010;

unsafe fn wide_to_string(p: *const u16) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let mut len = 0usize;
    while *p.add(len) != 0 {
        len += 1;
        if len > 512 {
            return None;
        }
    }
    Some(OsString::from_wide(std::slice::from_raw_parts(p, len)).to_string_lossy().into_owned())
}

/// Refresh the IP -> domain map from the OS DNS resolver cache.
/// Returns the number of A/AAAA entries added.
pub fn refresh(map: &std::sync::Mutex<std::collections::HashMap<String, (String, u64)>>) -> usize {
    let mut head: *const DnsCacheEntry = std::ptr::null();
    if unsafe { DnsGetCacheDataTable(&mut head) } == 0 || head.is_null() {
        return 0;
    }

    // 1. Collect unique host names from the cache table.
    let mut names: HashSet<String> = HashSet::new();
    let mut cur = head;
    let mut guard = 0usize;
    unsafe {
        while !cur.is_null() && guard < 100000 {
            guard += 1;
            let e = &*cur;
            if let Some(name) = wide_to_string(e.name) {
                if !name.is_empty()
                    && !name.ends_with("in-addr.arpa")
                    && !name.ends_with("ip6.arpa")
                    && !name.contains('\u{0}')
                {
                    names.insert(name);
                }
            }
            cur = e.next;
        }
        DnsFree(head as *const core::ffi::c_void, DNS_FREE_FLAT);
    }

    // 2. Resolve each cached name from cache (no wire query) to get its IPs.
    let now = crate::etw::now_ms();
    let mut count = 0usize;
    for name in &names {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        for ty in [DNS_TYPE_A, DNS_TYPE_AAAA] {
            let mut result: *const DnsRecord = std::ptr::null();
            let status = unsafe {
                DnsQueryW(
                    wide.as_ptr(),
                    ty,
                    DNS_QUERY_NO_WIRE_QUERY,
                    std::ptr::null(),
                    &mut result,
                    std::ptr::null_mut(),
                )
            };
            if status != 0 || result.is_null() {
                continue;
            }
            unsafe {
                let mut r = result;
                let mut rguard = 0usize;
                while !r.is_null() && rguard < 64 {
                    rguard += 1;
                    let rec = &*r;
                    let ip: Option<String> = match rec.w_type {
                        DNS_TYPE_A if rec.w_data_length >= 4 => {
                            let b = &rec.data[..4];
                            Some(format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]))
                        }
                        DNS_TYPE_AAAA if rec.w_data_length >= 16 => {
                            let mut arr = [0u8; 16];
                            arr.copy_from_slice(&rec.data[..16]);
                            Some(std::net::Ipv6Addr::from(arr).to_string())
                        }
                        _ => None,
                    };
                    if let Some(ip) = ip {
                        if let Ok(mut m) = map.lock() {
                            let fresh = m.get(&ip).map(|(_, ts)| now.saturating_sub(*ts) < 60_000).unwrap_or(false);
                            if !fresh {
                                m.insert(ip, (name.clone(), now));
                                count += 1;
                            }
                        }
                    }
                    r = rec.next;
                }
                DnsFree(result as *const core::ffi::c_void, DNS_FREE_RECORD_LIST);
            }
        }
    }
    count
}

/// Load IP -> domain mappings from the Windows hosts file. This complements
/// DNS cache recovery for names resolved via hosts (which never emit DNS ETW).
pub fn refresh_hosts(map: &std::sync::Mutex<std::collections::HashMap<String, (String, u64)>>) -> usize {
    let hosts = std::path::PathBuf::from(
        std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()),
    )
    .join("System32\\drivers\\etc\\hosts");
    let content = match std::fs::read_to_string(&hosts) {
        Ok(c) => c,
        Err(_) => return 0,
    };
    let now = crate::etw::now_ms();
    let mut count = 0usize;
    for line in content.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let ip = match parts.next() {
            Some(ip) => ip,
            None => continue,
        };
        // Validate IP; skip localhost noise optionally but keep it (harmless).
        if ip.parse::<std::net::IpAddr>().is_err() {
            continue;
        }
        for domain in parts {
            if domain.is_empty() {
                continue;
            }
            if let Ok(mut m) = map.lock() {
                if !m.contains_key(ip) {
                    m.insert(ip.to_string(), (domain.to_string(), now));
                    count += 1;
                }
            }
            break; // one domain per IP is enough
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[test]
    fn test_refresh_dns_cache() {
        let map: Mutex<HashMap<String, (String, u64)>> = Mutex::new(HashMap::new());
        let n = refresh(&map);
        eprintln!("DNS cache entries added: {}", n);
        for (ip, (domain, _)) in map.lock().unwrap().iter().take(10) {
            eprintln!("  {} -> {}", ip, domain);
        }
        assert!(n > 0, "expected some cached DNS entries on a normal Windows desktop");
    }
}
