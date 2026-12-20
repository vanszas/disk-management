use crate::{
    models::{JunkItem, JunkRisk},
    storage,
};
use std::{
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

pub const CATEGORY: &str = "Build cache";
const WEEK: Duration = Duration::from_secs(7 * 86400);
const ROOTS: [(&str, &str, &str); 3] = [
    (r"target\debug\incremental", "Cargo.toml", "Rust debug"),
    (r"target\release\incremental", "Cargo.toml", "Rust release"),
    (r".next\cache\webpack", "package.json", "Next.js"),
];

fn identify(dir: &Path) -> Option<(&Path, &'static str, &'static str)> {
    let project = dir.ancestors().nth(3)?;
    ROOTS
        .iter()
        .find(|(suffix, _, _)| dir.ends_with(suffix))
        .map(|&(_, marker, label)| (project, marker, label))
}

pub fn matches_root(dir: &Path) -> bool {
    identify(dir).is_some()
}

fn valid_file(relative: &Path, rust: bool) -> bool {
    let Some(name) = relative.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let depth = relative.components().count();
    if !rust {
        return depth == 2
            && [".pack", ".pack.gz", ".pack.br"].iter().any(|suffix| {
                name.strip_suffix(suffix)
                    .is_some_and(|stem| stem == "index" || stem.parse::<u32>().is_ok())
            });
    }
    depth == 3
        && relative
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|s| s.to_string_lossy().starts_with("s-"))
        && (matches!(
            name,
            "dep-graph.bin" | "query-cache.bin" | "work-products.bin"
        ) || name.strip_suffix(".o").is_some_and(|stem| {
            stem.len() == 25 && stem.bytes().all(|b| b.is_ascii_alphanumeric())
        }))
}

fn inspect(dir: &Path, cutoff: SystemTime) -> Option<Vec<(PathBuf, u64)>> {
    let (project, marker, _) = identify(dir)?;
    let rust = marker == "Cargo.toml";
    if !dir.is_absolute()
        || !storage::local_volume(dir)
        || storage::user_protected(dir, true)
        || storage::safe_file(&project.join(marker)).is_err()
        || storage::normalized(dir) != storage::normalized(&dir.canonicalize().ok()?)
    {
        return None;
    }
    for parent in dir.ancestors().take(4) {
        if fs::symlink_metadata(parent).ok()?.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    if rust {
        let mut files = Vec::new();
        for crate_dir in fs::read_dir(dir).ok()?.flatten() {
            let Ok(meta) = crate_dir.metadata() else {
                continue;
            };
            if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
                continue;
            }
            let Ok(sessions) = fs::read_dir(crate_dir.path()) else {
                continue;
            };
            for session in sessions.flatten() {
                let name = session.file_name();
                let name = name.to_string_lossy();
                if !name.starts_with("s-") || name.ends_with("-working") {
                    continue;
                }
                let Ok(meta) = session.metadata() else {
                    continue;
                };
                if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
                    continue;
                }
                if let Some(entries) = inspect_tree(dir, &session.path(), cutoff, true) {
                    files.extend(entries);
                }
            }
        }
        return (!files.is_empty()).then_some(files);
    }
    inspect_tree(dir, dir, cutoff, false)
}

fn inspect_tree(
    dir: &Path,
    root: &Path,
    cutoff: SystemTime,
    rust: bool,
) -> Option<Vec<(PathBuf, u64)>> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_owned()];
    while let Some(folder) = stack.pop() {
        if folder.metadata().ok()?.modified().ok()? >= cutoff {
            return None;
        }
        for entry in fs::read_dir(folder).ok()? {
            let entry = entry.ok()?;
            let path = entry.path();
            let meta = entry.metadata().ok()?;
            if meta.file_attributes() & 0x400 != 0 || meta.modified().ok()? >= cutoff {
                return None;
            }
            let rel = path.strip_prefix(dir).ok()?;
            if meta.is_dir() {
                if rel.components().count() > if rust { 2 } else { 1 } {
                    return None;
                }
                stack.push(path);
            } else if meta.is_file() && valid_file(rel, rust) {
                files.push((path, meta.len()));
            }
        }
    }
    (!files.is_empty()).then_some(files)
}

pub fn discover<'a>(
    items: &mut Vec<JunkItem>,
    roots: impl Iterator<Item = &'a PathBuf>,
    scope: &Path,
) {
    let cutoff = SystemTime::now() - WEEK;
    for root in roots {
        for (suffix, _, label) in ROOTS {
            if root.file_name() != Path::new(suffix).iter().next() {
                continue;
            }
            let Some(project) = root.parent() else {
                continue;
            };
            let path = project.join(suffix);
            if !path.starts_with(scope) || !path.is_dir() {
                continue;
            }
            let Some(files) = inspect(&path, cutoff) else {
                continue;
            };
            items.retain(|item| item.path != *root);
            items.push(JunkItem {
                name: format!("{label} · {}", project.file_name().unwrap_or_default().to_string_lossy()),
                category: CATEGORY.into(),
                path,
                size_bytes: files.iter().map(|f| f.1).sum(),
                file_count: files.len() as u64,
                risk: JunkRisk::Safe,
                selected: false,
                description: "Eligible cache entries unchanged for over 7 days. Only generated cache files are removed permanently. The next build may take longer.".into(),
            });
        }
    }
}

pub fn clean(
    dir: &Path,
    cutoff: SystemTime,
    selected: impl Fn(&Path) -> bool,
) -> Result<(u64, u64, u64), String> {
    let cutoff = cutoff.min(SystemTime::now() - WEEK);
    let files =
        inspect(dir, cutoff).ok_or("Skipped active, protected or unrecognized build cache")?;
    let mut count = 0;
    let mut freed = 0;
    for (path, size) in &files {
        if !selected(dir) || storage::user_protected(dir, true) {
            break;
        }
        if let Ok(real) = storage::safe_file(path)
            && real
                .metadata()
                .is_ok_and(|m| m.len() == *size && m.modified().is_ok_and(|t| t < cutoff))
            && fs::remove_file(real).is_ok()
        {
            count += 1;
            freed += size;
        }
    }
    Ok((count, files.len() as u64 - count, freed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn only_stale_generated_files_are_removed() -> std::io::Result<()> {
        let project = std::env::temp_dir().join(format!("dm-cache-{}", std::process::id()));
        fs::create_dir(&project)?;
        let old = SystemTime::now() - Duration::from_secs(8 * 86400);
        for (suffix, marker, _) in ROOTS {
            let root = project.join(suffix);
            let generated = root.join(if marker == "Cargo.toml" {
                r"demo-abcdef\s-abc\query-cache.bin"
            } else {
                r"client-production\0.pack"
            });
            fs::create_dir_all(generated.parent().unwrap())?;
            fs::write(&generated, b"cache")?;
            let personal = root.join("notes.txt");
            fs::write(&personal, b"keep")?;
            let age = |path: &Path| {
                fs::OpenOptions::new()
                    .write(true)
                    .custom_flags(0x02000000)
                    .open(path)?
                    .set_modified(old)
            };
            age(&personal)?;
            for p in generated.ancestors().take_while(|p| p.starts_with(&root)) {
                age(p)?;
            }
            assert!(inspect(&root, SystemTime::now() - WEEK).is_none());
            fs::write(project.join(marker), b"manifest")?;
            let mut items = Vec::new();
            discover(
                &mut items,
                [&project.join(suffix.split('\\').next().unwrap())].into_iter(),
                &project,
            );
            assert!(
                items
                    .iter()
                    .any(|item| item.path == root && item.size_bytes == 5)
            );
            if marker == "Cargo.toml" {
                let fresh = root.join(r"demo-abcdef\s-fresh\query-cache.bin");
                fs::create_dir_all(fresh.parent().unwrap())?;
                fs::write(&fresh, b"fresh session")?;
                assert_eq!(inspect(&root, SystemTime::now() - WEEK).unwrap().len(), 1);
            }
            assert!(clean(&root, SystemTime::now() - WEEK * 2, |_| true).is_err());
            assert_eq!(
                clean(&root, SystemTime::now(), |_| false).unwrap(),
                (0, 1, 0)
            );
            fs::write(&generated, b"fresh")?;
            assert!(clean(&root, SystemTime::now(), |_| true).is_err());
            age(&generated)?;
            assert_eq!(
                clean(&root, SystemTime::now(), |_| true).unwrap(),
                (1, 0, 5)
            );
            assert!(!generated.exists());
            assert!(personal.exists());
            fs::remove_file(project.join(marker))?;
        }
        assert!(!matches_root(&project.join(r"target\release")));
        fs::remove_dir_all(project)
    }
}
