use crate::models::{JunkItem, JunkRisk};
use rayon::prelude::*;
use std::env;
use std::path::{Path, PathBuf};

struct KnownTarget {
    name: &'static str,
    category: &'static str,
    path: PathBuf,
    risk: JunkRisk,
    description: &'static str,
}

pub fn dir_size_safe(path: &Path) -> (u64, u64) {
    if !path.exists() {
        return (0, 0);
    }
    if path.is_file() {
        return (path.metadata().map(|m| m.len()).unwrap_or(0), 1);
    }

    let (bytes, files, _) = walk_size(path);
    (bytes, files)
}

fn walk_size(path: &Path) -> (u64, u64, bool) {
    let mut total_size = 0u64;
    let mut file_count = 0u64;
    let mut partial = false;
    let mut stack = vec![path.to_path_buf()];

    while let Some(dir) = stack.pop() {
        if super::win_walk::read_dir_win32(&dir, |e| {
            if e.is_reparse {
                partial = true;
            } else if e.is_dir {
                stack.push(dir.join(e.name_os()));
            } else {
                total_size = total_size.saturating_add(e.size);
                file_count += 1;
            }
            true
        }).is_err() {
            partial = true;
        }
    }

    (total_size, file_count, partial)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CleanupSize {
    Measured { bytes: u64, partial: bool },
    Missing,
    Unavailable,
}

pub(crate) fn measure_cleanup_location(path: &Path) -> CleanupSize {
    use std::os::windows::fs::MetadataExt;

    if !crate::storage::local_volume(path) {
        return CleanupSize::Unavailable;
    }
    match path.symlink_metadata() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => CleanupSize::Missing,
        Ok(meta) if meta.is_dir() && meta.file_attributes() & 0x400 == 0
            && path.canonicalize().is_ok_and(|real| {
                crate::storage::normalized(path) == crate::storage::normalized(&real)
            }) =>
        {
            let (bytes, _, partial) = walk_size(path);
            CleanupSize::Measured { bytes, partial }
        }
        _ => CleanupSize::Unavailable,
    }
}

fn known_targets() -> Vec<KnownTarget> {
    let local_app = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let app_data = env::var_os("APPDATA").map(PathBuf::from);
    let user_profile = env::var_os("USERPROFILE").map(PathBuf::from);
    let temp = env::var_os("TEMP").map(PathBuf::from);

    let mut targets: Vec<KnownTarget> = Vec::new();

    if let Some(t) = temp {
        targets.push(KnownTarget {
            name: "User Temp Files",
            category: "System Temp",
            path: t,
            risk: JunkRisk::Safe,
            description: "Temporary files created by user applications",
        });
    }

    targets.push(KnownTarget {
        name: "Windows Temp",
        category: "System Temp",
        path: PathBuf::from(r"C:\Windows\Temp"),
        risk: JunkRisk::Safe,
        description: "System-wide temporary installer & service files",
    });

    targets.push(KnownTarget {
        name: "Windows Update Cache",
        category: "Windows Update",
        path: PathBuf::from(r"C:\Windows\SoftwareDistribution\Download"),
        risk: JunkRisk::Safe,
        description: "Downloaded Windows Update installers already processed",
    });

    targets.push(KnownTarget {
        name: "Delivery Optimization Cache",
        category: "Windows Update",
        path: PathBuf::from(r"C:\Windows\ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache"),
        risk: JunkRisk::Safe,
        description: "Peer-to-peer Windows Update delivery cache",
    });

    if let Some(ref la) = local_app {
        targets.push(KnownTarget {
            name: "Crash Dumps",
            category: "Logs & Dumps",
            path: la.join("CrashDumps"),
            risk: JunkRisk::Safe,
            description: "Application crash memory dumps",
        });
        targets.push(KnownTarget {
            name: "DirectX Shader Cache",
            category: "GPU Cache",
            path: la.join("D3DSCache"),
            risk: JunkRisk::Safe,
            description: "Compiled DirectX shaders (rebuilt automatically when needed)",
        });
        targets.push(KnownTarget {
            name: "NVIDIA DXCache",
            category: "GPU Cache",
            path: la.join(r"NVIDIA\DXCache"),
            risk: JunkRisk::Safe,
            description: "NVIDIA shader cache",
        });
        targets.push(KnownTarget {
            name: "NVIDIA GLCache",
            category: "GPU Cache",
            path: la.join(r"NVIDIA\GLCache"),
            risk: JunkRisk::Safe,
            description: "NVIDIA OpenGL/Vulkan shader cache",
        });
        targets.push(KnownTarget {
            name: "AMD DxCache",
            category: "GPU Cache",
            path: la.join(r"AMD\DxCache"),
            risk: JunkRisk::Safe,
            description: "AMD DirectX shader cache",
        });
        targets.push(KnownTarget {
            name: "Google Chrome Cache",
            category: "Browser Cache",
            path: la.join(r"Google\Chrome\User Data\Default\Cache\Cache_Data"),
            risk: JunkRisk::Safe,
            description: "Chrome web cache",
        });
        targets.push(KnownTarget {
            name: "Google Chrome Code Cache",
            category: "Browser Cache",
            path: la.join(r"Google\Chrome\User Data\Default\Code Cache"),
            risk: JunkRisk::Safe,
            description: "Chrome compiled JavaScript & WASM cache",
        });
        targets.push(KnownTarget {
            name: "Microsoft Edge Cache",
            category: "Browser Cache",
            path: la.join(r"Microsoft\Edge\User Data\Default\Cache\Cache_Data"),
            risk: JunkRisk::Safe,
            description: "Edge web cache",
        });
        targets.push(KnownTarget {
            name: "Brave Browser Cache",
            category: "Browser Cache",
            path: la.join(r"BraveSoftware\Brave-Browser\User Data\Default\Cache\Cache_Data"),
            risk: JunkRisk::Safe,
            description: "Brave web cache",
        });
        targets.push(KnownTarget {
            name: "pip Cache",
            category: "Dev Cache",
            path: la.join(r"pip\Cache"),
            risk: JunkRisk::Safe,
            description: "Python pip wheel cache. Safe: existing Python environments keep working; re-downloads on new installs.",
        });
        targets.push(KnownTarget {
            name: "npm Cache",
            category: "Dev Cache",
            path: la.join("npm-cache"),
            risk: JunkRisk::Safe,
            description: "Node.js npm/npx archive cache. Safe: existing node_modules keep working; re-downloads on new npm install.",
        });
        targets.push(KnownTarget {
            name: "Docker WSL2 Virtual Disk",
            category: "Virtualization",
            path: la.join(r"Docker\wsl\disk"),
            risk: JunkRisk::Review,
            description: "Docker Desktop ext4.vhdx virtual disk. Review: DO NOT delete directly if using Docker; prune/compact via Docker.",
        });
        targets.push(KnownTarget {
            name: "Unreal Engine Common DDC",
            category: "Creative Cache",
            path: la.join(r"UnrealEngine\Common\DerivedDataCache"),
            risk: JunkRisk::Safe,
            description: "Shared Unreal Engine derived data cache. Safe: rebuilt automatically (next UE project open will recompile shaders).",
        });
        targets.push(KnownTarget {
            name: "uv Python Cache",
            category: "Dev Cache",
            path: la.join(r"uv\cache"),
            risk: JunkRisk::Safe,
            description: "Astral uv package/wheel cache. Safe: existing .venv projects keep working; only re-downloads on new installs.",
        });
        targets.push(KnownTarget {
            name: "pnpm Store",
            category: "Dev Cache",
            path: la.join(r"pnpm\store"),
            risk: JunkRisk::Review,
            description: "pnpm content-addressable store. Review: prefer `pnpm store prune` instead of deleting the whole store.",
        });
    }

    if let Some(ref ad) = app_data {
        targets.push(KnownTarget {
            name: "npm Cache (Roaming)",
            category: "Dev Cache",
            path: ad.join("npm-cache"),
            risk: JunkRisk::Safe,
            description: "Node.js npm roaming cache",
        });
        targets.push(KnownTarget {
            name: "Adobe Media Cache Files",
            category: "Creative Cache",
            path: ad.join(r"Adobe\Common\Media Cache Files"),
            risk: JunkRisk::Safe,
            description: "Adobe Premiere / After Effects / Substance media cache",
        });
        targets.push(KnownTarget {
            name: "Adobe Media Cache",
            category: "Creative Cache",
            path: ad.join(r"Adobe\Common\Media Cache"),
            risk: JunkRisk::Safe,
            description: "Adobe Common media peak & conformed audio cache",
        });
        targets.push(KnownTarget {
            name: "Discord Web & Code Cache",
            category: "App Cache",
            path: ad.join(r"discord\Cache\Cache_Data"),
            risk: JunkRisk::Safe,
            description: "Discord cached media thumbnails & embeds (keeps logins)",
        });
        targets.push(KnownTarget {
            name: "Discord GPU & Code Cache",
            category: "App Cache",
            path: ad.join(r"discord\Code Cache"),
            risk: JunkRisk::Safe,
            description: "Discord Chromium code cache",
        });
    }

    let steam_candidates = [
        PathBuf::from(r"C:\Program Files (x86)\Steam"),
        PathBuf::from(r"D:\Steam"),
        PathBuf::from(r"D:\SteamLibrary"),
    ];
    for steam_root in steam_candidates {
        if steam_root.exists() {
            targets.push(KnownTarget {
                name: "Steam HTTP & UI Cache",
                category: "Game Launcher Cache",
                path: steam_root.join(r"appcache\httpcache"),
                risk: JunkRisk::Safe,
                description: "Steam storefront browser cache",
            });
            targets.push(KnownTarget {
                name: "Steam Shader Cache",
                category: "Game Launcher Cache",
                path: steam_root.join(r"steamapps\shadercache"),
                risk: JunkRisk::Review,
                description: "Pre-compiled Vulkan/DX shaders (next game launch may re-compile shaders)",
            });
            targets.push(KnownTarget {
                name: "Steam Staging Downloads",
                category: "Game Launcher Cache",
                path: steam_root.join(r"steamapps\downloading"),
                risk: JunkRisk::Review,
                description: "Interrupted or temporary Steam patch downloads",
            });
        }
    }

    if let Some(ref la) = local_app {
        let epic_web = la.join(r"EpicGamesLauncher\Saved\webcache_4430");
        if epic_web.exists() {
            targets.push(KnownTarget {
                name: "Epic Games Web Cache",
                category: "Game Launcher Cache",
                path: epic_web,
                risk: JunkRisk::Safe,
                description: "Epic Games Launcher Chromium web cache",
            });
        }
        let ff_profiles = la.join(r"Mozilla\Firefox\Profiles");
        if let Ok(entries) = std::fs::read_dir(ff_profiles) {
            for ent in entries.flatten().take(3) {
                let c2 = ent.path().join("cache2");
                if c2.exists() {
                    targets.push(KnownTarget {
                        name: "Firefox Profile Cache",
                        category: "Browser Cache",
                        path: c2,
                        risk: JunkRisk::Safe,
                        description: "Mozilla Firefox web cache",
                    });
                    break;
                }
            }
        }
    }

    if let Some(ref up) = user_profile {
        targets.push(KnownTarget {
            name: "Cargo Registry Cache",
            category: "Dev Cache",
            path: up.join(r".cargo\registry\cache"),
            risk: JunkRisk::Safe,
            description: "Rust .crate archive cache. Safe: existing builds stay intact; Cargo re-downloads crates on fresh builds.",
        });
        targets.push(KnownTarget {
            name: "NuGet Package Cache",
            category: "Dev Cache",
            path: up.join(r".nuget\packages"),
            risk: JunkRisk::Review,
            description: ".NET NuGet global packages. Review: next dotnet restore will re-download required packages.",
        });
        targets.push(KnownTarget {
            name: "Gradle Cache",
            category: "Dev Cache",
            path: up.join(r".gradle\caches"),
            risk: JunkRisk::Review,
            description: "Android/Java Gradle dependency cache. Review: next Gradle build will re-download dependencies.",
        });
        targets.push(KnownTarget {
            name: "HuggingFace Hub Cache",
            category: "AI Cache",
            path: up.join(r".cache\huggingface"),
            risk: JunkRisk::Review,
            description: "HuggingFace AI model weights. Review: deleting removes downloaded models (must re-download to use).",
        });
        targets.push(KnownTarget {
            name: "PyTorch Hub Cache",
            category: "AI Cache",
            path: up.join(r".cache\torch"),
            risk: JunkRisk::Review,
            description: "PyTorch pretrained checkpoints. Review: deleting requires re-downloading models when needed.",
        });
        targets.push(KnownTarget {
            name: "Ollama Local Models",
            category: "AI Cache",
            path: up.join(r".ollama\models"),
            risk: JunkRisk::Review,
            description: "Local Ollama LLM weights. Review: deleting removes your local AI models (must `ollama pull` again).",
        });
    }

    targets
}

pub fn daily_cleanup_targets() -> Vec<(&'static str, PathBuf)> {
    known_targets()
        .into_iter()
        .filter(|target| target.risk == JunkRisk::Safe && crate::actions::is_watchdog_eligible_dir(&target.path))
        .map(|target| (target.name, target.path))
        .collect()
}

pub fn scan_known_junk() -> Vec<JunkItem> {
    let mut items: Vec<JunkItem> = known_targets()
        .into_par_iter()
        .filter_map(|t| {
            if !t.path.exists() {
                return None;
            }
            let (size_bytes, file_count) = dir_size_safe(&t.path);
            if size_bytes < 1024 * 1024 {
                return None; // Skip < 1 MB noise
            }
            Some(JunkItem {
                name: t.name.to_string(),
                category: t.category.to_string(),
                path: t.path,
                size_bytes,
                file_count,
                risk: t.risk,
                description: t.description.to_string(),
                selected: false,
            })
        })
        .collect();

    items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    items
}
