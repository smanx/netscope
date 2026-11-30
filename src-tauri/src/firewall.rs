//! Windows Firewall control (user-mode, no driver / no certificate).
//! Uses `netsh advfirewall firewall` to add/remove block rules by program path.
//! Requires administrator privileges (the app runs elevated via scheduled task).

use serde::Serialize;
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::Mutex;

/// Prevent child console processes (netsh) from flashing a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// In-memory cache of block state per program path, so switching between
/// processes in the UI does NOT spawn a netsh query every time.
static BLOCK_CACHE: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);

fn cache_get(path: &str) -> Option<bool> {
    BLOCK_CACHE.lock().ok()?.as_ref()?.get(path).copied()
}

fn cache_set(path: &str, blocked: bool) {
    if let Ok(mut g) = BLOCK_CACHE.lock() {
        g.get_or_insert_with(HashMap::new).insert(path.to_string(), blocked);
    }
}

const RULE_PREFIX: &str = "NetScope Block: ";

#[derive(Debug, Clone, Serialize)]
pub struct BlockRule {
    pub path: String,
    pub rule_name: String,
    pub blocked: bool,
}

fn rule_name(path: &str) -> String {
    let suffix = path.replace('\\', "_").replace(' ', "_").replace(':', "_");
    let full = format!("{}{}", RULE_PREFIX, suffix);
    if full.len() > 200 {
        format!("{}{}", RULE_PREFIX, &suffix[..200 - RULE_PREFIX.len()])
    } else {
        full
    }
}

fn run_netsh(args: &[&str]) -> Result<String, String> {
    let output = Command::new("netsh.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("failed to run netsh: {}", e))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        Ok(stdout.to_string())
    } else {
        Err(format!("netsh failed ({}): {} {}", output.status.code().unwrap_or(-1), stdout.trim(), stderr.trim()))
    }
}

/// Block a program (both inbound and outbound) by its executable path.
pub fn block(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("empty program path".into());
    }
    let name = rule_name(path);
    // NOTE: Command::args passes each string as one argv element. netsh parses
    // `name=value` / `program=value` from that argv; do NOT embed literal quotes.
    run_netsh(&[
        "advfirewall", "firewall", "add", "rule",
        &format!("name={}", name),
        "dir=out", "action=block",
        &format!("program={}", path),
        "enable=yes",
    ])?;
    let name_in = format!("{} (in)", name);
    let _ = run_netsh(&[
        "advfirewall", "firewall", "add", "rule",
        &format!("name={}", name_in),
        "dir=in", "action=block",
        &format!("program={}", path),
        "enable=yes",
    ]);
    cache_set(path, true);
    Ok(())
}

/// Unblock a program by removing our rules.
pub fn unblock(path: &str) -> Result<(), String> {
    let name = rule_name(path);
    let name_in = format!("{} (in)", name);
    let _ = run_netsh(&[
        "advfirewall", "firewall", "delete", "rule",
        &format!("name={}", name),
    ]);
    let _ = run_netsh(&[
        "advfirewall", "firewall", "delete", "rule",
        &format!("name={}", name_in),
    ]);
    cache_set(path, false);
    Ok(())
}

/// List all our block rules.
pub fn list_blocked() -> Vec<BlockRule> {
    // List all rules and filter by our prefix (netsh wildcard matching on
    // names containing spaces/colons is unreliable).
    let out = match run_netsh(&["advfirewall", "firewall", "show", "rule"]) {
        Ok(o) => o,
        Err(_) => return Vec::new(),
    };
    let mut rules = Vec::new();
    for line in out.lines() {
        if line.contains("Rule Name:") || line.contains("规则名称:") {
            // splitn(2) preserves colons inside the rule name itself
            let name = line.splitn(2, ':').nth(1).unwrap_or("").trim().to_string();
            if name.starts_with(RULE_PREFIX) {
                rules.push(BlockRule { path: name.clone(), rule_name: name, blocked: true });
            }
        }
    }
    rules
}

/// Remove a block rule by its exact rule name (including the "(in)" variant).
pub fn remove_block_rule(rule_name: &str) -> Result<(), String> {
    let _ = run_netsh(&["advfirewall", "firewall", "delete", "rule", &format!("name={}", rule_name)]);
    let in_name = format!("{} (in)", rule_name);
    let _ = run_netsh(&["advfirewall", "firewall", "delete", "rule", &format!("name={}", in_name)]);
    Ok(())
}

/// Check if a program is blocked.
pub fn is_blocked(path: &str) -> bool {
    // Cache hit: no netsh process spawned.
    if let Some(v) = cache_get(path) {
        return v;
    }
    let name = rule_name(path);
    let blocked = match run_netsh(&["advfirewall", "firewall", "show", "rule", &format!("name={}", name)]) {
        Ok(o) => o.contains("NetScope Block") && o.contains("action=block"),
        Err(_) => false,
    };
    cache_set(path, blocked);
    blocked
}
