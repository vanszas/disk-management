use crate::models::{RamSnapshot, RamSummary};
use crate::scanner::ram;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusProfile {
    #[default]
    Standard,
    AiLocal,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FocusReclaimStats {
    pub closed: u32,
    pub failed: u32,
    pub trimmed: u32,
    pub freed_bytes: u64,
}

const STANDARD_CANDIDATES: &[&str] = &[
    "steam.exe",
    "steamwebhelper.exe",
    "epicgameslauncher.exe",
    "epicwebhelper.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "discord.exe",
    "spotify.exe",
    "whatsapp.root.exe",
    "whatsapp.exe",
    "teams.exe",
    "ms-teams.exe",
    "robloxplayerbeta.exe",
    "onedrive.exe",
    "copilotapp.exe",
];

/// Extra idle launchers, overlays, and desktop widgets safe to close when freeing RAM/VRAM for AI.
/// Deliberately excludes browsers (user tabs) and recording tools (OBS).
const AI_EXTRA_CANDIDATES: &[&str] = &[
    "battle.net.exe",
    "ubisoftconnect.exe",
    "eadesktop.exe",
    "eaapp.exe",
    "galaxyclient.exe",
    "overwolf.exe",
    "wallpaper32.exe",
    "wallpaper64.exe",
    "nvidia overlay.exe",
    "geforceexperience.exe",
    "nvsphelper64.exe",
    "xboxapp.exe",
    "gamebar.exe",
    "gamebarftserver.exe",
    "phoneexperiencehost.exe",
    "yourphone.exe",
    "widgets.exe",
    "widgetservice.exe",
    "slack.exe",
    "telegram.exe",
];

/// Local AI runtimes, dev hosts, and terminals kept untouched in Focus for AI mode across all devices.
const AI_PROTECTED: &[&str] = &[
    "llama-server.exe",
    "llama-cli.exe",
    "ollama.exe",
    "ollama_llama_server.exe",
    "lmstudio.exe",
    "koboldcpp.exe",
    "python.exe",
    "pythonw.exe",
    "python3.13.exe",
    "node.exe",
    "hermes.exe",
    "codex.exe",
    "antigravity.exe",
    "code.exe",
    "windowsterminal.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
];

impl FocusProfile {
    pub const ALL: [FocusProfile; 2] = [FocusProfile::Standard, FocusProfile::AiLocal];

    pub fn label(self) -> &'static str {
        match self {
            FocusProfile::Standard => "Standard",
            FocusProfile::AiLocal => "Focus for AI",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            FocusProfile::Standard => "Focus Mode",
            FocusProfile::AiLocal => "Focus AI",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            FocusProfile::Standard => {
                "Close non-critical launchers & chat apps (Steam, Discord, Spotify, Riot, WhatsApp, etc.) to reclaim RAM."
            }
            FocusProfile::AiLocal => {
                "Close idle launchers, overlays & widgets + trim working sets to maximize RAM/VRAM for local AI. Protects llama-server, Ollama, Python, Hermes, Codex & terminals."
            }
        }
    }

    pub fn is_protected(self, name: &str) -> bool {
        if self != FocusProfile::AiLocal {
            return false;
        }
        let lc = name.to_lowercase();
        AI_PROTECTED.contains(&lc.as_str())
    }

    pub fn is_candidate(self, name: &str) -> bool {
        let lc = name.to_lowercase();
        if self.is_protected(&lc) {
            return false;
        }
        if STANDARD_CANDIDATES.contains(&lc.as_str()) {
            return true;
        }
        match self {
            FocusProfile::Standard => false,
            FocusProfile::AiLocal => AI_EXTRA_CANDIDATES.contains(&lc.as_str()),
        }
    }

    pub fn trims_working_sets(self) -> bool {
        self == FocusProfile::AiLocal
    }
}

pub fn collect_targets(snapshot: &RamSnapshot, profile: FocusProfile) -> Vec<(u32, String, u64)> {
    snapshot
        .processes
        .iter()
        .filter(|p| p.protected_reason.is_none() && profile.is_candidate(&p.name))
        .map(|p| (p.pid, p.name.clone(), p.working_set_bytes))
        .collect()
}

pub fn run_reclaim(profile: FocusProfile, targets: Vec<(u32, String)>) -> (FocusReclaimStats, RamSnapshot) {
    let before: RamSummary = ram::get_ram_summary();
    let mut stats = FocusReclaimStats::default();

    for (pid, name) in targets {
        if profile.is_protected(&name) {
            stats.failed += 1;
            continue;
        }
        if ram::terminate_process_safe(pid, &name).is_ok() {
            stats.closed += 1;
        } else {
            stats.failed += 1;
        }
    }

    if profile.trims_working_sets() {
        let (trimmed, _) = ram::trim_idle_working_sets();
        stats.trimmed = trimmed;
    }

    std::thread::sleep(std::time::Duration::from_millis(350));
    let snap = ram::capture_ram_snapshot();
    stats.freed_bytes = snap
        .summary
        .avail_phys_bytes
        .saturating_sub(before.avail_phys_bytes);
    (stats, snap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ProcessRamInfo;

    fn proc_entry(pid: u32, name: &str, protected: Option<&str>) -> ProcessRamInfo {
        ProcessRamInfo {
            pid,
            name: name.to_string(),
            exe_path: String::new(),
            working_set_bytes: 100 * 1024 * 1024,
            private_bytes: 100 * 1024 * 1024,
            protected_reason: protected.map(str::to_string),
        }
    }

    #[test]
    fn ai_profile_is_superset_and_protects_ai_runtimes() {
        assert!(FocusProfile::Standard.is_candidate("steam.exe"));
        assert!(FocusProfile::AiLocal.is_candidate("steam.exe"));
        assert!(!FocusProfile::Standard.is_candidate("wallpaper64.exe"));
        assert!(FocusProfile::AiLocal.is_candidate("wallpaper64.exe"));
        assert!(FocusProfile::AiLocal.is_candidate("NVIDIA Overlay.exe"));

        // Never kill AI runtimes, dev hosts, browsers, or OBS
        for safe in [
            "llama-server.exe",
            "ollama.exe",
            "python.exe",
            "hermes.exe",
            "chrome.exe",
            "obs64.exe",
        ] {
            assert!(!FocusProfile::AiLocal.is_candidate(safe), "must protect {safe}");
        }
    }

    #[test]
    fn collect_targets_respects_os_and_ai_protection() {
        let snap = RamSnapshot {
            summary: RamSummary::default(),
            processes: vec![
                proc_entry(100, "discord.exe", None),
                proc_entry(101, "wallpaper32.exe", None),
                proc_entry(102, "llama-server.exe", None),
                proc_entry(103, "steam.exe", Some("System")),
            ],
        };
        let std_targets = collect_targets(&snap, FocusProfile::Standard);
        assert_eq!(std_targets.len(), 1);
        assert_eq!(std_targets[0].1, "discord.exe");

        let ai_targets = collect_targets(&snap, FocusProfile::AiLocal);
        assert_eq!(ai_targets.len(), 2);
        assert!(ai_targets.iter().any(|t| t.1 == "discord.exe"));
        assert!(ai_targets.iter().any(|t| t.1 == "wallpaper32.exe"));
    }
}
