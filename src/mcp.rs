use crate::actions::clean_cache_or_bloat_dir;
use crate::models::{format_bytes, JunkRisk};
use crate::safety::{classify_path_safety, PathSafety};
use crate::scanner::{apps, drives, duplicates, files, gpu, junk, network, ram, services, snapshot, startup};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn tool_definitions() -> Value {
    json!([
        {
            "name": "get_system_overview",
            "description": "Get current Windows fixed drive capacities (used/free/total) and live physical/commit RAM usage.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "get_ram_usage",
            "description": "Inspect live Windows RAM usage and top memory-consuming processes (Working Set & Private Bytes).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of top processes to return (default 25).",
                        "default": 25
                    },
                    "group_by_app": {
                        "type": "boolean",
                        "description": "Group multi-process apps like Chrome/Edge/Code together (default true).",
                        "default": true
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "get_gpu_usage",
            "description": "Inspect live Windows GPU utilization, VRAM usage, temperature/power (NVIDIA), and top VRAM-consuming processes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of top GPU processes to return (default 20).",
                        "default": 20
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "get_network_connections",
            "description": "Inspect active Windows TCP/UDP sockets and listening ports mapped to processes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "established_only": {
                        "type": "boolean",
                        "description": "Only return ESTABLISHED connections (default false).",
                        "default": false
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum connections to return (default 40).",
                        "default": 40
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "scan_junk_and_caches",
            "description": "Scan well-known Windows temp, Windows Update, GPU shader, browser, and dev package caches.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "list_unused_apps",
            "description": "Audit installed Windows applications with UserAssist/Prefetch activity signals to identify unused or rarely opened apps.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "only_unused_or_rare": {
                        "type": "boolean",
                        "description": "Only return apps marked Unused or Rare (>30d) (default false).",
                        "default": false
                    },
                    "include_protected": {
                        "type": "boolean",
                        "description": "Include protected Windows runtimes/drivers (default false).",
                        "default": false
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "scan_drive_heavy_files",
            "description": "Scan a drive for top folders, heavy files (>50 MB), and dev bloat (node_modules, target, .venv).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "drive": {
                        "type": "string",
                        "description": "Drive root path to scan, e.g. 'C:\\\\' or 'D:\\\\' (default 'C:\\\\').",
                        "default": "C:\\"
                    },
                    "fast_mode": {
                        "type": "boolean",
                        "description": "Skip deep Windows OS internals like WinSxS & System32 (default true).",
                        "default": true
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Max heavy files and top folders to return (default 30).",
                        "default": 30
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "list_startup_apps",
            "description": "List Windows startup applications (HKCU/HKLM Run keys and Startup folder) with their Enabled/Disabled status.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "find_duplicate_files",
            "description": "Find exact SHA-256 duplicate files. Defaults to User Libraries (Downloads, Desktop, Documents, Videos, Pictures) >= 5 MB.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scope": {
                        "type": "string",
                        "enum": ["libraries", "profile", "drive"],
                        "description": "Scan scope: 'libraries' (default), 'profile', or 'drive'.",
                        "default": "libraries"
                    },
                    "drive": {
                        "type": "string",
                        "description": "Drive root when scope='drive', e.g. 'C:\\\\'.",
                        "default": "C:\\"
                    },
                    "min_size_mb": {
                        "type": "integer",
                        "description": "Minimum file size in MB (default 5).",
                        "default": 5
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Max duplicate groups to return (default 20).",
                        "default": 20
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "list_background_tasks",
            "description": "Audit 3rd-party Windows Scheduled Tasks and non-OS Windows Services.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "include_protected": {
                        "type": "boolean",
                        "description": "Include protected Windows core services (default false).",
                        "default": false
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "compare_storage_snapshot",
            "description": "Load the latest saved storage snapshot for a drive to inspect previous top folder sizes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "drive": {
                        "type": "string",
                        "description": "Drive root, e.g. 'C:\\\\' (default 'C:\\\\').",
                        "default": "C:\\"
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "trim_idle_ram",
            "description": "Trim idle working-set memory from non-protected user processes using Win32 EmptyWorkingSet. Defaults to dry_run=true.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dry_run": {
                        "type": "boolean",
                        "description": "If true, only report current RAM summary without trimming (default true).",
                        "default": true
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "clean_safe_caches",
            "description": "Safely clean allowlisted Safe-risk Windows/app caches to the Recycle Bin. Defaults to dry_run=true.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dry_run": {
                        "type": "boolean",
                        "description": "Preview what would be cleaned without deleting (default true).",
                        "default": true
                    },
                    "paths": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional specific allowlisted cache paths to clean; if omitted, targets all Safe-risk caches."
                    }
                },
                "additionalProperties": false
            }
        }
    ])
}

fn call_tool(name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "get_system_overview" => {
            let drive_list = drives::list_drives();
            let ram_summary = ram::get_ram_summary();
            Ok(json!({
                "drives": drive_list.iter().map(|d| json!({
                    "letter": d.letter,
                    "label": d.label,
                    "total_human": format_bytes(d.total_bytes),
                    "used_human": format_bytes(d.used_bytes),
                    "free_human": format_bytes(d.free_bytes),
                    "used_pct": (d.used_ratio() * 100.0).round() as u32,
                    "total_bytes": d.total_bytes,
                    "free_bytes": d.free_bytes,
                })).collect::<Vec<_>>(),
                "ram": {
                    "total_human": format_bytes(ram_summary.total_phys_bytes),
                    "used_human": format_bytes(ram_summary.used_phys_bytes),
                    "free_human": format_bytes(ram_summary.avail_phys_bytes),
                    "load_pct": ram_summary.memory_load_pct,
                    "commit_used_human": format_bytes(ram_summary.used_page_bytes),
                    "commit_total_human": format_bytes(ram_summary.total_page_bytes),
                }
            }))
        }
        "get_ram_usage" => {
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(25) as usize;
            let group_by_app = args
                .get("group_by_app")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let snap = ram::capture_ram_snapshot();

            let procs_json: Vec<Value> = if group_by_app {
                let mut grouped: HashMap<String, (String, usize, u64, u64, bool)> = HashMap::new();
                for p in &snap.processes {
                    let key = p.name.to_lowercase();
                    grouped
                        .entry(key)
                        .and_modify(|g| {
                            g.1 += 1;
                            g.2 = g.2.saturating_add(p.working_set_bytes);
                            g.3 = g.3.saturating_add(p.private_bytes);
                            g.4 = g.4 || p.protected_reason.is_some();
                        })
                        .or_insert_with(|| {
                            (
                                p.name.clone(),
                                1,
                                p.working_set_bytes,
                                p.private_bytes,
                                p.protected_reason.is_some(),
                            )
                        });
                }
                let mut list: Vec<_> = grouped.into_values().collect();
                list.sort_by(|a, b| b.2.cmp(&a.2));
                list.into_iter()
                    .take(limit)
                    .map(|(name, count, ws, priv_b, protected)| {
                        json!({
                            "name": name,
                            "process_count": count,
                            "working_set_human": format_bytes(ws),
                            "private_human": format_bytes(priv_b),
                            "working_set_bytes": ws,
                            "protected": protected,
                        })
                    })
                    .collect()
            } else {
                snap.processes
                    .iter()
                    .take(limit)
                    .map(|p| {
                        json!({
                            "pid": p.pid,
                            "name": p.name,
                            "exe_path": p.exe_path,
                            "working_set_human": format_bytes(p.working_set_bytes),
                            "private_human": format_bytes(p.private_bytes),
                            "working_set_bytes": p.working_set_bytes,
                            "protected_reason": p.protected_reason,
                        })
                    })
                    .collect()
            };

            Ok(json!({
                "summary": {
                    "total_human": format_bytes(snap.summary.total_phys_bytes),
                    "used_human": format_bytes(snap.summary.used_phys_bytes),
                    "free_human": format_bytes(snap.summary.avail_phys_bytes),
                    "load_pct": snap.summary.memory_load_pct,
                    "total_processes": snap.processes.len(),
                },
                "top_processes": procs_json,
            }))
        }
        "get_gpu_usage" => {
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
            let snap = gpu::capture_gpu_snapshot();
            Ok(json!({
                "gpu": {
                    "name": snap.summary.name,
                    "driver_version": snap.summary.driver_version,
                    "utilization_pct": snap.summary.utilization_pct,
                    "vram_used_human": format_bytes(snap.summary.vram_used_bytes),
                    "vram_total_human": format_bytes(snap.summary.vram_total_bytes),
                    "temperature_c": snap.summary.temperature_c,
                    "power_watts": snap.summary.power_watts,
                },
                "top_processes": snap.processes.iter().take(limit).map(|p| json!({
                    "pid": p.pid,
                    "name": p.name,
                    "dedicated_vram_human": format_bytes(p.dedicated_vram_bytes),
                    "shared_vram_human": format_bytes(p.shared_vram_bytes),
                    "gpu_util_pct": p.gpu_util_pct,
                    "protected_reason": p.protected_reason,
                })).collect::<Vec<_>>(),
            }))
        }
        "get_network_connections" => {
            let established_only = args
                .get("established_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(40) as usize;
            let snap = network::capture_net_snapshot();
            let filtered: Vec<_> = snap
                .connections
                .into_iter()
                .filter(|c| !established_only || c.state == "ESTABLISHED")
                .take(limit)
                .collect();
            Ok(json!({
                "established_count": snap.established_count,
                "listening_count": snap.listening_count,
                "connections": filtered.iter().map(|c| json!({
                    "process": c.process_name,
                    "pid": c.pid,
                    "protocol": c.protocol,
                    "local": c.local_addr,
                    "remote": c.remote_addr,
                    "state": c.state,
                })).collect::<Vec<_>>(),
            }))
        }
        "scan_junk_and_caches" => {
            let items = junk::scan_known_junk();
            let total_bytes: u64 = items.iter().map(|i| i.size_bytes).sum();
            Ok(json!({
                "total_human": format_bytes(total_bytes),
                "total_bytes": total_bytes,
                "items": items.iter().map(|i| json!({
                    "name": i.name,
                    "category": i.category,
                    "path": i.path,
                    "size_human": format_bytes(i.size_bytes),
                    "size_bytes": i.size_bytes,
                    "file_count": i.file_count,
                    "risk": format!("{:?}", i.risk),
                })).collect::<Vec<_>>(),
            }))
        }
        "list_unused_apps" => {
            let only_unused = args
                .get("only_unused_or_rare")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let include_protected = args
                .get("include_protected")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let all = apps::scan_installed_apps();
            let filtered: Vec<_> = all
                .into_iter()
                .filter(|a| include_protected || a.protected_reason.is_none())
                .filter(|a| {
                    !only_unused
                        || matches!(
                            a.status,
                            crate::models::UsageStatus::NeverRecorded
                                | crate::models::UsageStatus::RarelyUsed
                        )
                })
                .collect();
            Ok(json!({
                "count": filtered.len(),
                "apps": filtered.iter().map(|a| json!({
                    "name": a.name,
                    "version": a.version,
                    "publisher": a.publisher,
                    "status": a.status.label(),
                    "run_count": a.run_count,
                    "last_used": a.last_used.map(|d| d.format("%Y-%m-%d").to_string()),
                    "estimated_size_human": format_bytes(a.estimated_size_bytes),
                    "estimated_size_bytes": a.estimated_size_bytes,
                    "protected_reason": a.protected_reason,
                })).collect::<Vec<_>>(),
            }))
        }
        "scan_drive_heavy_files" => {
            let drive = args
                .get("drive")
                .and_then(|v| v.as_str())
                .unwrap_or(r"C:\");
            let fast_mode = args
                .get("fast_mode")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(30) as usize;
            let cancel = Arc::new(AtomicBool::new(false));
            let res = files::scan_drive(&PathBuf::from(drive), fast_mode, &cancel, None, |_, _, _, _| {});
            Ok(json!({
                "drive": drive,
                "fast_mode": fast_mode,
                "total_scanned_human": format_bytes(res.total_bytes),
                "total_files": res.total_files,
                "skipped_entries": res.skipped_entries,
                "top_folders": res.top_folders.iter().take(limit).map(|f| json!({
                    "name": f.name,
                    "path": f.path,
                    "size_human": format_bytes(f.size_bytes),
                    "file_count": f.file_count,
                })).collect::<Vec<_>>(),
                "heavy_files": res.heavy_files.iter().take(limit).map(|f| json!({
                    "name": f.name,
                    "path": f.path,
                    "size_human": format_bytes(f.size_bytes),
                    "protected_reason": f.protected_reason,
                })).collect::<Vec<_>>(),
                "dev_bloat": res.dev_bloat.iter().take(limit).map(|b| json!({
                    "name": b.name,
                    "path": b.path,
                    "size_human": format_bytes(b.size_bytes),
                    "file_count": b.file_count,
                })).collect::<Vec<_>>(),
            }))
        }
        "list_startup_apps" => {
            let items = startup::list_startup_apps();
            let enabled = items.iter().filter(|a| a.enabled).count();
            Ok(json!({
                "total": items.len(),
                "enabled": enabled,
                "disabled": items.len().saturating_sub(enabled),
                "apps": items.iter().map(|a| json!({
                    "name": a.name,
                    "scope": a.scope.label(),
                    "command": a.command,
                    "enabled": a.enabled,
                    "protected_reason": a.protected_reason,
                })).collect::<Vec<_>>(),
            }))
        }
        "find_duplicate_files" => {
            let scope = args
                .get("scope")
                .and_then(|v| v.as_str())
                .unwrap_or("libraries");
            let drive = args
                .get("drive")
                .and_then(|v| v.as_str())
                .unwrap_or(r"C:\");
            let min_mb = args
                .get("min_size_mb")
                .and_then(|v| v.as_u64())
                .unwrap_or(5);
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;

            let roots = match scope {
                "profile" => std::env::var_os("USERPROFILE")
                    .map(|p| vec![PathBuf::from(p)])
                    .unwrap_or_else(|| vec![PathBuf::from(drive)]),
                "drive" => vec![PathBuf::from(drive)],
                _ => {
                    let libs = duplicates::user_library_roots();
                    if libs.is_empty() {
                        vec![PathBuf::from(drive)]
                    } else {
                        libs
                    }
                }
            };

            let cancel = Arc::new(AtomicBool::new(false));
            let groups =
                duplicates::find_duplicates(&roots, min_mb * 1024 * 1024, &cancel, |_, _| {});
            let total_wasted: u64 = groups.iter().map(|g| g.wasted_bytes).sum();
            Ok(json!({
                "scope": scope,
                "total_groups": groups.len(),
                "total_wasted_human": format_bytes(total_wasted),
                "groups": groups.iter().take(limit).map(|g| json!({
                    "size_human": format_bytes(g.size_bytes),
                    "wasted_human": format_bytes(g.wasted_bytes),
                    "files": g.files.iter().map(|f| json!({
                        "path": f.path,
                        "protected_reason": f.protected_reason,
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            }))
        }
        "list_background_tasks" => {
            let include_protected = args
                .get("include_protected")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let items = services::list_background_items();
            let filtered: Vec<_> = items
                .into_iter()
                .filter(|i| include_protected || i.protected_reason.is_none())
                .collect();
            Ok(json!({
                "count": filtered.len(),
                "items": filtered.iter().map(|i| json!({
                    "id": i.id,
                    "name": i.display_name,
                    "kind": i.kind.label(),
                    "status": i.status_label,
                    "enabled": i.enabled,
                    "command": i.command_or_path,
                    "protected_reason": i.protected_reason,
                })).collect::<Vec<_>>(),
            }))
        }
        "compare_storage_snapshot" => {
            let drive = args
                .get("drive")
                .and_then(|v| v.as_str())
                .unwrap_or(r"C:\");
            if let Some(snap) = snapshot::load_storage_snapshot(drive) {
                Ok(json!({
                    "found": true,
                    "drive": snap.drive,
                    "saved_at": snap.saved_at.format("%Y-%m-%d %H:%M:%S").to_string(),
                    "total_scanned_human": format_bytes(snap.total_scanned_bytes),
                    "top_folders": snap.folders.iter().take(25).map(|f| json!({
                        "name": f.name,
                        "path": f.path,
                        "size_human": format_bytes(f.size_bytes),
                    })).collect::<Vec<_>>(),
                }))
            } else {
                Ok(json!({
                    "found": false,
                    "drive": drive,
                    "message": "No saved snapshot found for this drive yet. Run a scan and click Save Snapshot in Overview."
                }))
            }
        }
        "trim_idle_ram" => {
            let dry_run = args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if dry_run {
                let s = ram::get_ram_summary();
                Ok(json!({
                    "dry_run": true,
                    "used_human": format_bytes(s.used_phys_bytes),
                    "free_human": format_bytes(s.avail_phys_bytes),
                    "load_pct": s.memory_load_pct,
                }))
            } else {
                let (count, freed) = ram::trim_idle_working_sets();
                let s = ram::get_ram_summary();
                Ok(json!({
                    "dry_run": false,
                    "trimmed_processes": count,
                    "reclaimed_human": format_bytes(freed),
                    "used_human": format_bytes(s.used_phys_bytes),
                    "free_human": format_bytes(s.avail_phys_bytes),
                    "load_pct": s.memory_load_pct,
                }))
            }
        }
        "clean_safe_caches" => {
            let dry_run = args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let explicit_paths: Option<Vec<String>> = args
                .get("paths")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                });

            let targets: Vec<PathBuf> = if let Some(paths) = explicit_paths {
                paths.into_iter().map(PathBuf::from).collect()
            } else {
                junk::scan_known_junk()
                    .into_iter()
                    .filter(|j| j.risk == JunkRisk::Safe)
                    .map(|j| j.path)
                    .collect()
            };

            let mut results = Vec::new();
            let mut total_freed = 0u64;

            for p in targets {
                if classify_path_safety(&p) != PathSafety::AllowedCache {
                    results.push(json!({
                        "path": p,
                        "status": "blocked_not_allowlisted_cache"
                    }));
                    continue;
                }
                let (before_bytes, before_files) = junk::dir_size_safe(&p);
                if dry_run {
                    results.push(json!({
                        "path": p,
                        "dry_run": true,
                        "reclaimable_human": format_bytes(before_bytes),
                        "file_count": before_files,
                    }));
                } else {
                    match clean_cache_or_bloat_dir(&p, false) {
                        Ok((deleted, locked, rem_bytes)) => {
                            let freed = before_bytes.saturating_sub(rem_bytes);
                            total_freed += freed;
                            results.push(json!({
                                "path": p,
                                "deleted_entries": deleted,
                                "locked_skipped": locked,
                                "freed_human": format_bytes(freed),
                            }));
                        }
                        Err(err) => {
                            results.push(json!({
                                "path": p,
                                "error": err,
                            }));
                        }
                    }
                }
            }

            Ok(json!({
                "dry_run": dry_run,
                "total_freed_human": format_bytes(total_freed),
                "results": results,
            }))
        }
        _ => Err(format!("Unknown tool: {name}")),
    }
}

pub fn run_stdio_server() {
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                let _ = writeln!(stdout, "{err_resp}");
                let _ = stdout.flush();
                continue;
            }
        };

        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");

        // Notifications have no id (or id is null and method starts with notifications/)
        if req.get("id").is_none() || method.starts_with("notifications/") {
            continue;
        }

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "disk-management",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_definitions() }
            }),
            "tools/call" => {
                let params = req.get("params").cloned().unwrap_or(json!({}));
                let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                match call_tool(name, &args) {
                    Ok(payload) => {
                        let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{ "type": "text", "text": text }],
                                "isError": false
                            }
                        })
                    }
                    Err(err) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": err }],
                            "isError": true
                        }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        };

        let _ = writeln!(stdout, "{response}");
        let _ = stdout.flush();
    }
}
