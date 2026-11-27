use crate::models::{NetConnection, NetSnapshot};
use crate::scanner::ram::{capture_ram_snapshot, classify_process_safety};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::process::Command;

pub fn capture_net_snapshot() -> NetSnapshot {
    let Ok(out) = Command::new("netstat")
        .creation_flags(0x08000000)
        .args(["-ano"])
        .output()
    else {
        return NetSnapshot::default();
    };

    if !out.status.success() {
        return NetSnapshot::default();
    }

    let ram_snap = capture_ram_snapshot();
    let proc_map: HashMap<u32, (String, String)> = ram_snap
        .processes
        .into_iter()
        .map(|p| (p.pid, (p.name, p.exe_path)))
        .collect();

    let txt = String::from_utf8_lossy(&out.stdout);
    let mut connections = Vec::new();
    let mut established_count = 0usize;
    let mut listening_count = 0usize;

    for line in txt.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }
        let proto = parts[0];
        if proto != "TCP" && proto != "UDP" {
            continue;
        }

        let (local_addr, remote_addr, state, pid_str) = if proto == "TCP" && parts.len() >= 5 {
            (parts[1], parts[2], parts[3], parts[4])
        } else {
            (parts[1], parts[2], "STATELESS", parts[3])
        };

        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };

        if state.eq_ignore_ascii_case("ESTABLISHED") {
            established_count += 1;
        } else if state.eq_ignore_ascii_case("LISTENING") {
            listening_count += 1;
        }

        let (process_name, exe_path) = proc_map
            .get(&pid)
            .cloned()
            .unwrap_or_else(|| (format!("PID {pid}"), String::new()));
        let protected_reason = classify_process_safety(pid, &process_name).map(str::to_string);

        connections.push(NetConnection {
            protocol: proto.to_string(),
            local_addr: local_addr.to_string(),
            remote_addr: remote_addr.to_string(),
            state: state.to_string(),
            pid,
            process_name,
            exe_path,
            protected_reason,
        });
    }

    // Established first, then Listening, then others
    connections.sort_by(|a, b| {
        let rank = |s: &str| match s {
            "ESTABLISHED" => 0,
            "LISTENING" => 1,
            _ => 2,
        };
        rank(&a.state)
            .cmp(&rank(&b.state))
            .then_with(|| a.process_name.to_lowercase().cmp(&b.process_name.to_lowercase()))
    });

    NetSnapshot {
        connections,
        established_count,
        listening_count,
    }
}

pub fn flush_dns_cache() -> Result<String, String> {
    let out = Command::new("ipconfig")
        .creation_flags(0x08000000)
        .arg("/flushdns")
        .output()
        .map_err(|e| format!("Failed to run ipconfig: {e}"))?;

    if out.status.success() {
        Ok("Flushed Windows DNS resolver cache.".to_string())
    } else {
        Err("Failed to flush DNS cache.".to_string())
    }
}
