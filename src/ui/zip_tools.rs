use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

pub(super) fn is_zip(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

const MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
type ZipResult<T> = Result<T, Box<dyn std::error::Error>>;

fn inspect(path: &Path) -> ZipResult<(usize, Vec<String>, bool)> {
    let mut archive = zip::ZipArchive::new(File::open(path)?)?;
    let encrypted =
        (0..archive.len()).any(|i| archive.by_index_raw(i).is_ok_and(|entry| entry.encrypted()));
    Ok((
        archive.len(),
        archive.file_names().take(200).map(str::to_owned).collect(),
        encrypted,
    ))
}

fn safe_path(path: &Path) -> bool {
    path.components().all(|part| {
        let Component::Normal(name) = part else {
            return false;
        };
        let name = name.to_string_lossy();
        let base = name
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        !name.ends_with(['.', ' '])
            && !name
                .chars()
                .any(|c| c.is_ascii_control() || ":<>|?*\"".contains(c))
            && !matches!(
                base.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            && !base
                .strip_prefix("COM")
                .or_else(|| base.strip_prefix("LPT"))
                .is_some_and(|n| {
                    matches!(
                        n,
                        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
    })
}

fn extract(path: &Path, password: &str) -> ZipResult<PathBuf> {
    let mut archive = zip::ZipArchive::new(File::open(path)?)?;
    if archive.len() > 20_000 {
        return Err("ZIP exceeds the 20,000-entry limit.".into());
    }
    let parent = path.parent().ok_or("ZIP has no parent folder.")?;
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("Archive");
    let stem: String = stem.chars().take(100).collect();
    let output = (1..=100)
        .find_map(|n| {
            let name = if n == 1 {
                format!("{stem} (extracted)")
            } else {
                format!("{stem} (extracted {n})")
            };
            let folder = parent.join(name);
            match fs::create_dir(&folder) {
                Ok(()) => Some(Ok(folder)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => None,
                Err(error) => Some(Err(error)),
            }
        })
        .ok_or("No unused extraction folder name available.")??;
    let result = (|| -> ZipResult<()> {
        let mut remaining = MAX_BYTES;
        for i in 0..archive.len() {
            let mut entry = if password.is_empty() {
                archive.by_index(i)?
            } else {
                archive.by_index_decrypt(i, password.as_bytes())?
            };
            let relative = entry
                .enclosed_name()
                .filter(|path| safe_path(path))
                .ok_or("ZIP contains an unsafe path.")?;
            if relative.as_os_str().is_empty() || entry.is_symlink() {
                return Err("ZIP contains an empty path or symbolic link.".into());
            }
            let destination = output.join(relative);
            if entry.is_dir() {
                fs::create_dir_all(destination)?;
                continue;
            }
            let expected = entry.size();
            if expected > remaining {
                return Err("ZIP exceeds the 4 GiB extraction limit.".into());
            }
            fs::create_dir_all(destination.parent().ok_or("Invalid output path.")?)?;
            let mut file = File::create_new(destination)?;
            let bytes = io::copy(&mut entry.by_ref().take(remaining + 1), &mut file)?;
            if bytes != expected {
                return Err("ZIP entry size does not match its contents.".into());
            }
            remaining -= bytes;
        }
        Ok(())
    })();
    if let Err(error) = result {
        return match fs::remove_dir_all(&output) {
            Ok(()) => Err(error),
            Err(cleanup) => {
                Err(format!("{error} Partial output at {}: {cleanup}", output.display()).into())
            }
        };
    }
    Ok(output)
}

fn create_zip(path: &Path, password: &str) -> ZipResult<PathBuf> {
    use std::os::windows::fs::MetadataExt;
    use zip::write::SimpleFileOptions;

    let parent = path
        .parent()
        .ok_or("Select a file or folder below the drive root.")?;
    let name = path
        .file_name()
        .ok_or("Cannot archive a drive root.")?
        .to_string_lossy();
    let (output, file) = (1..=100)
        .find_map(|n| {
            let output = parent.join(if n == 1 {
                format!("{name}.zip")
            } else {
                format!("{name} ({n}).zip")
            });
            match File::create_new(&output) {
                Ok(file) => Some(Ok((output, file))),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                Err(e) => Some(Err(e)),
            }
        })
        .ok_or("No unused ZIP name available.")??;
    let result = (|| -> ZipResult<()> {
        let mut zip = zip::ZipWriter::new(file);
        let mut queue = vec![path.to_owned()];
        let mut count = 0;
        while let Some(source) = queue.pop() {
            count += 1;
            if count > 20_000 || queue.len() > 20_000 {
                return Err("ZIP exceeds the 20,000-entry limit.".into());
            }
            let meta = fs::symlink_metadata(&source)?;
            if meta.file_attributes() & 0x400 != 0 {
                return Err("Linked or redirected files cannot be archived.".into());
            }
            let relative = source.strip_prefix(parent)?;
            if !safe_path(relative) {
                return Err("Invalid archive entry name.".into());
            }
            let relative = relative.to_string_lossy().replace('\\', "/");
            if meta.is_dir() {
                zip.add_directory(format!("{relative}/"), SimpleFileOptions::default())?;
                for child in fs::read_dir(source)? {
                    queue.push(child?.path());
                    if queue.len() + count > 20_000 {
                        return Err("ZIP exceeds the 20,000-entry limit.".into());
                    }
                }
            } else {
                let mut options = SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated)
                    .large_file(meta.len() >= u32::MAX as u64);
                if !password.is_empty() {
                    options = options.with_aes_encryption(zip::AesMode::Aes256, password);
                }
                zip.start_file(relative, options)?;
                io::copy(&mut File::open(source)?, &mut zip)?;
            }
        }
        zip.finish()?.sync_all()?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&output);
        return Err(error);
    }
    Ok(output)
}

#[derive(Clone, Copy)]
enum Operation {
    Browse,
    Extract,
    Create,
}

enum Update {
    Contents(usize, Vec<String>, bool),
    Extracted(PathBuf),
    Created(PathBuf),
}

#[derive(Default)]
pub(super) struct ZipTools {
    request: Option<Receiver<Result<Update, String>>>,
    contents: Option<(usize, Vec<String>, bool)>,
    operation: Option<Operation>,
    create_open: bool,
    password: String,
    confirm_password: String,
    created: Option<PathBuf>,
    extracted: Option<PathBuf>,
    error: Option<String>,
}

impl ZipTools {
    pub(super) fn open(&mut self, ctx: &egui::Context, path: &Path, folder: bool) {
        if !folder && is_zip(path) {
            self.start(ctx, path, Operation::Browse);
        } else {
            self.create_open = true;
        }
    }

    fn start(&mut self, ctx: &egui::Context, path: &Path, operation: Operation) {
        let path = path.to_owned();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        let password = std::mem::take(&mut self.password);
        self.confirm_password.clear();
        self.operation = Some(operation);
        self.error = None;
        self.request = Some(rx);
        std::thread::spawn(move || {
            let result = match operation {
                Operation::Browse => inspect(&path)
                    .map(|(count, names, encrypted)| Update::Contents(count, names, encrypted)),
                Operation::Extract => extract(&path, &password).map(Update::Extracted),
                Operation::Create => create_zip(&path, &password).map(Update::Created),
            };
            let _ = tx.send(result.map_err(|error| error.to_string()));
            ctx.request_repaint();
        });
    }

    pub(super) fn render(&mut self, ui: &mut egui::Ui, path: &Path, allow_write: bool) {
        if let Some(receiver) = &self.request {
            match receiver.try_recv() {
                Ok(result) => {
                    self.request = None;
                    match result {
                        Ok(Update::Contents(count, names, encrypted)) => {
                            self.contents = Some((count, names, encrypted))
                        }
                        Ok(Update::Created(path)) => self.created = Some(path),
                        Ok(Update::Extracted(folder)) => self.extracted = Some(folder),
                        Err(error) => self.error = Some(error),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.request = None;
                    self.error = Some("ZIP operation stopped early.".into());
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let is_zip = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
            && !path.is_dir();
        if self.request.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(match self.operation {
                    Some(Operation::Extract) => "Extracting ZIP…",
                    Some(Operation::Create) => "Creating ZIP…",
                    _ => "Reading ZIP…",
                });
            });
        } else if is_zip {
            if self.contents.is_none() && ui.button("Browse ZIP").clicked() {
                self.start(ui.ctx(), path, Operation::Browse);
            }
        } else if allow_write && path.parent().is_some() && self.created.is_none() {
            if self.create_open {
                ui.label("Create ZIP next to this item");
                ui.add(
                    egui::TextEdit::singleline(&mut self.password)
                        .password(true)
                        .hint_text("Password (optional, AES-256)"),
                );
                if !self.password.is_empty() {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.confirm_password)
                            .password(true)
                            .hint_text("Confirm password"),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            self.password == self.confirm_password,
                            egui::Button::new("Create ZIP"),
                        )
                        .clicked()
                    {
                        self.start(ui.ctx(), path, Operation::Create);
                    }
                    if ui.button("Cancel").clicked() {
                        self.create_open = false;
                        self.password.clear();
                        self.confirm_password.clear();
                    }
                });
            } else if ui.button("Create ZIP").clicked() {
                self.create_open = true;
            }
        }
        if let Some(output) = &self.created {
            ui.horizontal_wrapped(|ui| {
                ui.label("ZIP created.");
                if ui.button("Show archive").clicked() {
                    crate::actions::open_in_explorer(output);
                }
            });
        }
        if let Some((count, names, encrypted)) = &self.contents {
            ui.label(format!("{} entries · showing {}", count, names.len()));
            egui::ScrollArea::vertical()
                .id_salt("spotlight_zip_contents")
                .max_height((ui.ctx().content_rect().height() * 0.24).clamp(50.0, 180.0))
                .show(ui, |ui| {
                    for name in names {
                        ui.label(name);
                    }
                });
            let encrypted = *encrypted;
            if encrypted && self.extracted.is_none() && self.request.is_none() {
                ui.add(
                    egui::TextEdit::singleline(&mut self.password)
                        .password(true)
                        .hint_text("ZIP password"),
                );
            }
            if self.extracted.is_none()
                && ui
                    .add_enabled(
                        allow_write
                            && self.request.is_none()
                            && (!encrypted || !self.password.is_empty()),
                        egui::Button::new("Extract next to ZIP"),
                    )
                    .clicked()
            {
                self.start(ui.ctx(), path, Operation::Extract);
            }
        }
        if let Some(folder) = &self.extracted {
            ui.horizontal_wrapped(|ui| {
                ui.label("ZIP extracted.");
                if ui.button("Open output folder").clicked() {
                    crate::actions::open_in_explorer(folder);
                }
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(super::theme::status_warn(), error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn zip_preview_extracts_and_rejects_traversal() {
        let dir = std::env::temp_dir().join(format!(
            "dm-zip-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let result = (|| -> ZipResult<()> {
            for (archive_name, entry_name) in [
                ("good.zip", "nested/report.txt"),
                ("bad.zip", "../escape.txt"),
            ] {
                let path = dir.join(archive_name);
                let mut writer = zip::ZipWriter::new(File::create(&path)?);
                writer.start_file(
                    entry_name,
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated),
                )?;
                writer.write_all(b"test")?;
                writer.finish()?;
                assert_eq!(inspect(&path)?, (1, vec![entry_name.to_owned()], false));
                if archive_name == "good.zip" {
                    let first = extract(&path, "")?;
                    assert_eq!(fs::read(first.join("nested/report.txt"))?, b"test");
                    assert_ne!(extract(&path, "")?, first);
                } else {
                    assert!(extract(&path, "").is_err());
                    assert!(!dir.join("escape.txt").exists());
                    assert!(!dir.join("bad (extracted)").exists());
                }
            }
            let source = dir.join("secret.txt");
            fs::write(&source, b"example")?;
            let encrypted = create_zip(&source, "test-password")?;
            assert!(inspect(&encrypted)?.2);
            assert!(extract(&encrypted, "wrong").is_err());
            let output = extract(&encrypted, "test-password")?;
            assert_eq!(fs::read(output.join("secret.txt"))?, b"example");
            assert!(!safe_path(Path::new("file.txt:stream")));
            assert!(!safe_path(Path::new("NUL.txt")));
            Ok(())
        })();
        fs::remove_dir_all(dir).unwrap();
        result.unwrap();
    }
}
