use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
    mpsc::{self, Receiver},
};

pub(super) fn is_zip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

pub(super) fn existing_locked_replacement(source: &Path) -> Option<PathBuf> {
    let parent = source.parent()?;
    let mut name = source.file_name()?.to_owned();
    name.push(".dmlock");
    let vault = parent.join(name);
    if source.try_exists().ok()? || !vault.is_file() {
        return None;
    }
    Some(vault)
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

pub(super) fn is_vault(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("dmlock"))
}

#[derive(serde::Serialize, serde::Deserialize, PartialEq)]
struct LockedEntry {
    name: String,
    folder: bool,
    #[serde(default)]
    streams: Vec<String>,
}

fn vault_entries(source: &Path, original_name: &str) -> ZipResult<Vec<(PathBuf, LockedEntry)>> {
    use std::os::windows::fs::MetadataExt;
    let mut entries = Vec::new();
    let mut queue = vec![source.to_owned()];
    while let Some(path) = queue.pop() {
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_attributes() & 0x400 != 0
            || crate::safety::classify_path_safety(&path)
                .protected_reason()
                .is_some()
            || crate::storage::user_protected(&path, metadata.is_dir())
        {
            return Err("Protected or redirected items cannot be locked.".into());
        }
        let mut relative = PathBuf::from(original_name);
        let suffix = path.strip_prefix(source)?;
        if !suffix.as_os_str().is_empty() {
            relative.push(suffix);
        }
        let name = relative
            .to_str()
            .filter(|_| safe_path(&relative))
            .ok_or("Unsupported file name.")?
            .replace('\\', "/");
        if metadata.is_dir() {
            for child in fs::read_dir(&path)? {
                queue.push(child?.path());
                if entries.len() + queue.len() >= 20_000 {
                    return Err("Too many items to lock.".into());
                }
            }
        }
        let streams = if metadata.is_dir() {
            Vec::new()
        } else {
            vault_file_streams(&File::open(&path)?)?
        };
        entries.push((
            path,
            LockedEntry {
                name,
                folder: metadata.is_dir(),
                streams,
            },
        ));
    }
    entries.sort_by(|a, b| a.1.name.cmp(&b.1.name));
    Ok(entries)
}

fn digest(reader: &mut impl Read) -> ZipResult<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    io::copy(reader, &mut hash)?;
    Ok(hash.finalize().into())
}

struct CountedRead<R, F> {
    reader: R,
    count: F,
}

impl<R: Read, F: FnMut(u64)> Read for CountedRead<R, F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let bytes = self.reader.read(buffer)?;
        (self.count)(bytes as u64);
        Ok(bytes)
    }
}

fn progress_in_range(done: u64, total: u64, start: u8, end: u8) -> u8 {
    start + (done.min(total) * u64::from(end - start) / total.max(1)) as u8
}

fn lock_item(source: &Path, password: &str, mut progress: impl FnMut(u8)) -> ZipResult<PathBuf> {
    progress(0);
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    if password.chars().count() < 8 {
        return Err("Use at least 8 password characters.".into());
    }
    let parent = source
        .parent()
        .ok_or("Select a file or folder below the drive root.")?;
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Unsupported source name.")?;
    let canonical = source.canonicalize()?;
    if !crate::storage::local_volume(&canonical)
        || crate::storage::normalized(source) != crate::storage::normalized(&canonical)
    {
        return Err("Only direct local paths can be locked.".into());
    }

    let entries = vault_entries(source, name)?;
    let mut total = 0u64;
    for (path, entry) in entries.iter().filter(|(_, entry)| !entry.folder) {
        total = total.saturating_add(fs::metadata(path)?.len());
        for stream in &entry.streams {
            total = total.saturating_add(fs::metadata(stream_path(path, stream)?)?.len());
        }
    }
    if total > MAX_BYTES {
        return Err("Lock supports up to 4 GiB per item.".into());
    }
    let output = parent.join(format!("{name}.dmlock"));
    let file = File::create_new(&output)?;
    let result = (|| -> ZipResult<()> {
        progress(5);
        let mut encrypted_bytes = 0u64;
        let mut writer = zip::ZipWriter::new(file);
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .large_file(true)
            .with_aes_encryption(zip::AesMode::Aes256, password);
        writer.start_file("index", options)?;
        writer.write_all(&serde_json::to_vec(
            &entries.iter().map(|(_, meta)| meta).collect::<Vec<_>>(),
        )?)?;
        for (i, (path, entry)) in entries.iter().enumerate() {
            if !entry.folder {
                writer.start_file(i.to_string(), options)?;
                let mut input = File::open(path)?;
                if vault_file_streams(&input)? != entry.streams {
                    return Err("NTFS streams changed while locking.".into());
                }
                io::copy(
                    &mut CountedRead {
                        reader: &mut input,
                        count: |size| {
                            encrypted_bytes += size;
                            progress(progress_in_range(encrypted_bytes, total, 5, 59));
                        },
                    },
                    &mut writer,
                )?;
                for (stream_index, stream) in entry.streams.iter().enumerate() {
                    writer.start_file(format!("{i}-s{stream_index}"), options)?;
                    let reader = File::open(stream_path(path, stream)?)?;
                    io::copy(
                        &mut CountedRead {
                            reader,
                            count: |size| {
                                encrypted_bytes += size;
                                progress(progress_in_range(encrypted_bytes, total, 5, 59));
                            },
                        },
                        &mut writer,
                    )?;
                }
            }
        }
        writer.finish()?.sync_all()?;
        progress(60);
        let mut verified_bytes = 0u64;
        let mut archive = zip::ZipArchive::new(File::open(&output)?)?;
        let index = vault_index(&mut archive, password)?;
        if index.iter().ne(entries.iter().map(|(_, meta)| meta)) {
            return Err("Vault index verification failed.".into());
        }
        for (i, (path, entry)) in entries.iter().enumerate() {
            if entry.folder {
                continue;
            }
            let source = digest(&mut File::open(path)?)?;
            let reader = archive.by_name_decrypt(&i.to_string(), password.as_bytes())?;
            let verified = digest(&mut CountedRead {
                reader,
                count: |size| {
                    verified_bytes += size;
                    progress(progress_in_range(verified_bytes, total, 60, 89));
                },
            })?;
            if source != verified {
                return Err("Source changed or verification failed.".into());
            }
            for (stream_index, stream) in entry.streams.iter().enumerate() {
                let source = digest(&mut File::open(stream_path(path, stream)?)?)?;
                let reader = archive
                    .by_name_decrypt(&format!("{i}-s{stream_index}"), password.as_bytes())?;
                let verified = digest(&mut CountedRead {
                    reader,
                    count: |size| {
                        verified_bytes += size;
                        progress(progress_in_range(verified_bytes, total, 60, 89));
                    },
                })?;
                if source != verified {
                    return Err("NTFS stream verification failed.".into());
                }
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&output);
        return Err(error);
    }
    progress(90);
    // Keep the verified vault even if Windows prevents removing part of the original.
    if vault_entries(source, name)? != entries {
        return Err(format!(
            "Source changed. Originals kept; verified vault: {}",
            output.display()
        )
        .into());
    }
    let removal =
        (|| -> ZipResult<()> {
            let mut archive = zip::ZipArchive::new(File::open(&output)?)?;
            for (i, (path, entry)) in entries.iter().enumerate() {
                if !entry.folder {
                    let expected =
                        digest(&mut archive.by_name_decrypt(&i.to_string(), password.as_bytes())?)?;
                    remove_verified_file(path, expected, &entry.streams, |stream_index| {
                        digest(&mut archive.by_name_decrypt(
                            &format!("{i}-s{stream_index}"),
                            password.as_bytes(),
                        )?)
                    })?;
                    progress(progress_in_range(
                        i as u64 + 1,
                        entries.len() as u64,
                        90,
                        99,
                    ));
                }
            }
            // Remove only known empty directories; new or unverified data stays in place.
            for (path, entry) in entries.iter().rev() {
                if entry.folder {
                    fs::remove_dir(path)?;
                }
            }
            Ok(())
        })();
    removal.map_err(|error| {
        format!(
            "Original content remains: {error}. Verified vault: {}",
            output.display()
        )
    })?;
    progress(100);
    Ok(output)
}

fn vault_file_streams(file: &File) -> ZipResult<Vec<String>> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FileStreamInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    if info.nNumberOfLinks != 1 || info.dwFileAttributes & 0x400 != 0 {
        return Err("Hard-linked or redirected files cannot be locked.".into());
    }
    // FILE_STREAM_INFO starts with NextEntryOffset and StreamNameLength.
    let mut streams = [0u64; 8192];
    let success = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStreamInfo,
            streams.as_mut_ptr().cast(),
            std::mem::size_of_val(&streams) as u32,
        )
    };
    if success == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let data: &[u8] = unsafe {
        std::slice::from_raw_parts(streams.as_ptr().cast(), std::mem::size_of_val(&streams))
    };
    let mut result = Vec::new();
    let mut offset = 0;
    loop {
        let header = data
            .get(offset..offset + 24)
            .ok_or("Invalid NTFS stream metadata.")?;
        let next = u32::from_le_bytes(header[..4].try_into()?) as usize;
        let length = u32::from_le_bytes(header[4..8].try_into()?) as usize;
        let raw = data
            .get(offset + 24..offset + 24 + length)
            .ok_or("Invalid NTFS stream name.")?;
        if length == 0 || length % 2 != 0 {
            return Err("Invalid NTFS stream name.".into());
        }
        let utf16: Vec<_> = raw
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        let name = String::from_utf16(&utf16)?;
        if name != "::$DATA" {
            let stream = name
                .strip_prefix(':')
                .and_then(|name| name.strip_suffix(":$DATA"))
                .ok_or("Unsupported NTFS stream type.")?;
            if !safe_stream_name(stream) {
                return Err("Unsupported NTFS stream name.".into());
            }
            result.push(stream.to_owned());
        }
        if next == 0 {
            break;
        }
        if next < 24 + length || next > data.len() - offset {
            return Err("Invalid NTFS stream offsets.".into());
        }
        offset += next;
    }
    result.sort_unstable();
    Ok(result)
}

fn safe_stream_name(stream: &str) -> bool {
    !stream.is_empty()
        && stream.len() <= 255
        && !stream
            .chars()
            .any(|c| c.is_control() || ":/\\<>|?*\"".contains(c))
}

fn stream_path(path: &Path, stream: &str) -> ZipResult<PathBuf> {
    if !safe_stream_name(stream) {
        return Err("Unsafe NTFS stream name.".into());
    }
    let mut name = path.as_os_str().to_owned();
    name.push(":");
    name.push(stream);
    name.push(":$DATA");
    Ok(name.into())
}

fn remove_verified_file(
    path: &Path,
    expected: [u8; 32],
    streams: &[String],
    mut stream_digest: impl FnMut(usize) -> ZipResult<[u8; 32]>,
) -> ZipResult<()> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FileDispositionInfo, SetFileInformationByHandle,
    };
    let mut file = fs::OpenOptions::new()
        .access_mode(0x8000_0000 | 0x0001_0000) // GENERIC_READ | DELETE
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if vault_file_streams(&file)? != streams || digest(&mut file)? != expected {
        return Err(format!("Source changed: {}", path.display()).into());
    }
    let mut verified_streams = Vec::with_capacity(streams.len());
    for (i, stream) in streams.iter().enumerate() {
        let mut file_stream = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .open(stream_path(path, stream)?)?;
        if digest(&mut file_stream)? != stream_digest(i)? {
            return Err(format!("NTFS stream changed: {}", path.display()).into());
        }
        verified_streams.push(file_stream);
    }
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    let success = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of_val(&disposition) as u32,
        )
    };
    if success == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

fn vault_index(archive: &mut zip::ZipArchive<File>, password: &str) -> ZipResult<Vec<LockedEntry>> {
    let mut index = archive.by_name_decrypt("index", password.as_bytes())?;
    if !index.encrypted() || index.size() > 16 * 1024 * 1024 {
        return Err("Invalid locked item index.".into());
    }
    let mut bytes = Vec::new();
    (&mut index)
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    let entries: Vec<LockedEntry> = serde_json::from_slice(&bytes)?;
    if entries.is_empty() || entries.len() > 20_000 || bytes.len() as u64 != index.size() {
        return Err("Invalid locked item index.".into());
    }
    Ok(entries)
}

fn unlock_item(source: &Path, password: &str) -> ZipResult<UnlockedSession> {
    let mut archive = zip::ZipArchive::new(File::open(source)?)?;
    let entries = vault_index(&mut archive, password)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let output = std::env::temp_dir().join(format!("dm-view-{}-{stamp}", std::process::id()));
    fs::create_dir(&output)?;
    let session = UnlockedSession { folder: output.clone(), files: Vec::new() };
    let result = (|| -> ZipResult<()> {
        let mut remaining = MAX_BYTES;
        for (i, entry) in entries.iter().enumerate() {
            let relative = Path::new(&entry.name);
            if relative.as_os_str().is_empty() || !safe_path(relative) {
                return Err("Unsafe path in locked item.".into());
            }
            let destination = output.join(relative);
            if entry.folder {
                fs::create_dir_all(destination)?;
            } else {
                let mut file = archive.by_name_decrypt(&i.to_string(), password.as_bytes())?;
                if !file.encrypted() || file.size() > remaining {
                    return Err("Invalid or oversized locked content.".into());
                }
                fs::create_dir_all(destination.parent().ok_or("Invalid output path.")?)?;
                let expected = file.size();
                let bytes = io::copy(
                    &mut (&mut file).take(remaining + 1),
                    &mut File::create_new(&destination)?,
                )?;
                if bytes != expected {
                    return Err("Locked item verification failed.".into());
                }
                remaining -= bytes;
                drop(file);
                for (stream_index, stream) in entry.streams.iter().enumerate() {
                    let mut content = archive
                        .by_name_decrypt(&format!("{i}-s{stream_index}"), password.as_bytes())?;
                    let expected = content.size();
                    if !content.encrypted() || expected > remaining {
                        return Err("Invalid or oversized NTFS stream.".into());
                    }
                    let path = stream_path(&destination, stream)?;
                    let mut output_stream = File::create_new(&path)?;
                    let written =
                        io::copy(&mut (&mut content).take(remaining + 1), &mut output_stream)?;
                    if written != expected {
                        return Err("NTFS stream extraction verification failed.".into());
                    }
                    remaining -= written;
                }
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        if let Err(cleanup) = fs::remove_dir_all(&output) {
            return Err(format!(
                "{error}. Could not remove partial output at {}: {cleanup}",
                output.display()
            )
            .into());
        }
        return Err(error);
    }
    Ok(session)
}

fn collect_unlocked_files(root: &Path) -> Vec<(String, PathBuf)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                walk(root, &path, out);
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, path));
            }
        }
    }
    let mut files = Vec::new();
    walk(root, root, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

struct UnlockedSession {
    folder: PathBuf,
    files: Vec<(String, PathBuf)>,
}

impl UnlockedSession {
    fn open(&mut self) -> Result<(), String> {
        self.files = collect_unlocked_files(&self.folder);
        if self.files.len() == 1 {
            crate::actions::open_with_app_chooser(&self.files[0].1)?;
        }
        Ok(())
    }

    fn close(&mut self) -> io::Result<()> {
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

impl Drop for UnlockedSession {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[derive(Clone, Copy)]
enum Operation {
    Browse,
    Extract,
    Create,
    Lock,
    Unlock,
}

enum Update {
    Contents(usize, Vec<String>, bool),
    Extracted(PathBuf),
    Unlocked(UnlockedSession),
    Created(PathBuf),
}

pub(crate) fn open_password_popup(path: PathBuf) -> eframe::Result<()> {
    eframe::run_native(
        "DiskManagement Unlock",
        eframe::NativeOptions {
            centered: true,
            viewport: egui::ViewportBuilder::default()
                .with_title("Unlock file")
                .with_inner_size([480.0, 320.0])
                .with_resizable(true)
                .with_maximize_button(false)
                .with_icon(super::icons::app_window_icon()),
            ..Default::default()
        },
        Box::new(move |cc| {
            cc.egui_ctx.set_theme(egui::ThemePreference::System);
            Ok(Box::new(PasswordPopup { path, tools: ZipTools::default() }))
        }),
    )
}

struct PasswordPopup {
    path: PathBuf,
    tools: ZipTools,
}

impl eframe::App for PasswordPopup {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let native_close = ui.input(|input| input.viewport().close_requested());
        if native_close && !self.tools.can_close_window() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }

        ui.add_space(8.0);
        ui.heading("Enter password");
        let name = self.path.file_name().unwrap_or(self.path.as_os_str()).to_string_lossy();
        ui.add(egui::Label::new(name.as_ref()).truncate())
            .on_hover_text(name.as_ref());
        ui.add_space(8.0);
        if is_vault(&self.path) {
            self.tools.render(ui, &self.path, true);
        } else {
            ui.label("This file is not a DiskManagement locked item.");
        }
        let idle = !self.tools.operation_busy();
        let cancel = ui.add_enabled(idle, egui::Button::new("Cancel")).clicked()
            || (idle && ui.input(|input| input.key_pressed(egui::Key::Escape)));
        if cancel || (self.tools.session_finished && self.tools.error.is_none()) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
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
    lock_open: bool,
    password_focused: bool,
    lock_progress: Arc<AtomicU8>,
    lock_confirmed: bool,
    locked_item: Option<PathBuf>,
    extracted: Option<PathBuf>,
    unlocked: Option<UnlockedSession>,
    session_finished: bool,
    error: Option<String>,
}

impl ZipTools {
    pub(super) fn operation_busy(&self) -> bool {
        self.request.is_some() || self.unlocked.is_some()
    }

    pub(super) fn can_close_window(&mut self) -> bool {
        if matches!(self.operation, Some(Operation::Unlock)) && self.request.is_some() {
            return false;
        }
        if let Some(session) = self.unlocked.as_mut() {
            if let Err(error) = session.close() {
                self.error = Some(format!("Could not remove temporary copy: {error}"));
                return false;
            }
            self.unlocked = None;
        }
        true
    }

    pub(super) fn lock_busy(&self) -> bool {
        matches!(self.operation, Some(Operation::Lock)) && self.request.is_some()
    }

    pub(super) fn take_locked_item(&mut self) -> Option<PathBuf> {
        self.locked_item.take()
    }

    pub(super) fn open_lock(&mut self) {
        self.lock_open = true;
    }

    pub(super) fn open(&mut self, ctx: &egui::Context, path: &Path, folder: bool) {
        if !folder && is_zip(path) {
            self.start(ctx, path, Operation::Browse);
        } else if !is_vault(path) {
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
        self.lock_progress.store(0, Ordering::Relaxed);
        let lock_progress = Arc::clone(&self.lock_progress);
        self.error = None;
        self.session_finished = false;
        self.request = Some(rx);
        std::thread::spawn(move || {
            let result = match operation {
                Operation::Browse => inspect(&path)
                    .map(|(count, names, encrypted)| Update::Contents(count, names, encrypted)),
                Operation::Extract => extract(&path, &password).map(Update::Extracted),
                Operation::Create => create_zip(&path, &password).map(Update::Created),
                Operation::Lock => lock_item(&path, &password, |percent| {
                    if lock_progress.swap(percent, Ordering::Relaxed) != percent {
                        ctx.request_repaint();
                    }
                })
                .map(Update::Created),
                Operation::Unlock => unlock_item(&path, &password).map(Update::Unlocked),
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
                        Ok(Update::Created(path)) => {
                            if matches!(self.operation, Some(Operation::Lock)) {
                                self.locked_item = Some(path.clone());
                            }
                            self.created = Some(path);
                        }
                        Ok(Update::Extracted(folder)) => self.extracted = Some(folder),
                        Ok(Update::Unlocked(mut session)) => {
                            if let Err(error) = session.open() {
                                self.error = Some(error);
                            }
                            self.unlocked = Some(session);
                        }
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
        if self.request.is_some() && matches!(self.operation, Some(Operation::Lock)) {
            let percent = self.lock_progress.load(Ordering::Relaxed).min(99);
            let phase = match percent {
                0..=4 => "Preparing files",
                5..=59 => "Encrypting",
                60..=89 => "Verifying encrypted copy",
                _ => "Replacing original",
            };
            ui.add(
                egui::ProgressBar::new(f32::from(percent) / 100.0)
                    .text(format!("{phase} · {percent}%")),
            );
        } else if self.request.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(match self.operation {
                    Some(Operation::Extract) => "Extracting ZIP…",
                    Some(Operation::Create) => "Creating ZIP…",
                    Some(Operation::Lock) => "Encrypting and verifying…",
                    Some(Operation::Unlock) => "Unlocking…",
                    _ => "Reading ZIP…",
                });
            });
        } else if is_vault(path) {
            if let Some(session) = self.unlocked.as_mut() {
                ui.label("Unlocked session · choose any installed app to open");
                ui.weak("Temporary copy is removed when you click Close and lock.");
                if session.files.is_empty() {
                    ui.weak("This vault contains no files.");
                } else {
                    egui::ScrollArea::vertical()
                        .max_height(150.0)
                        .show(ui, |ui| {
                            for (label, file_path) in &session.files {
                                ui.horizontal(|ui| {
                                    ui.add(egui::Label::new(label.as_str()).truncate())
                                        .on_hover_text(label.as_str());
                                    if ui.button("Choose App...").clicked() {
                                        match crate::actions::open_with_app_chooser(file_path) {
                                            Ok(()) => self.error = None,
                                            Err(error) => self.error = Some(error),
                                        }
                                    }
                                    if ui.button("Default").clicked() {
                                        match crate::actions::open_with_default_app(file_path) {
                                            Ok(()) => self.error = None,
                                            Err(error) => self.error = Some(error),
                                        }
                                    }
                                });
                            }
                        });
                }
                if ui.button("Close and lock").clicked() {
                    match session.close() {
                        Ok(()) => {
                            self.unlocked = None;
                            self.session_finished = true;
                            self.error = None;
                        }
                        Err(error) => {
                            self.error = Some(format!(
                                "Close the external app first, then click Close and lock ({error})"
                            ));
                        }
                    }
                }
            } else {
                ui.weak("Unlocks to a temporary copy until you click Close and lock.");
                let password = ui.add(
                    egui::TextEdit::singleline(&mut self.password)
                        .password(true)
                        .hint_text("Password"),
                );
                if !self.password_focused {
                    password.request_focus();
                    self.password_focused = true;
                }
                let submit =
                    password.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let allowed = allow_write && !self.password.is_empty();
                if ui
                    .add_enabled(allowed, egui::Button::new("Unlock and open…"))
                    .clicked()
                    || (allowed && submit)
                {
                    self.password_focused = false;
                    self.start(ui.ctx(), path, Operation::Unlock);
                }
            }
        } else if is_zip {
            if self.contents.is_none() && ui.button("Browse ZIP").clicked() {
                self.start(ui.ctx(), path, Operation::Browse);
            }
        } else if allow_write
            && path.parent().is_some()
            && self.created.is_none()
            && !self.lock_open
        {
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
        if allow_write
            && !is_vault(path)
            && self.request.is_none()
            && self.created.is_none()
            && !self.create_open
        {
            if self.lock_open {
                ui.label("Lock with password");
                ui.weak("After verifying the encrypted copy, DiskManagement removes the original outside the Recycle Bin. Keep your password. Existing copies and cached previews are unaffected.");
                ui.add(
                    egui::TextEdit::singleline(&mut self.password)
                        .password(true)
                        .hint_text("Password (8+ characters)"),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.confirm_password)
                        .password(true)
                        .hint_text("Confirm password"),
                );
                ui.checkbox(
                    &mut self.lock_confirmed,
                    "Replace the original with the encrypted copy",
                );
                if ui
                    .add_enabled(
                        self.lock_confirmed
                            && self.password.chars().count() >= 8
                            && self.password == self.confirm_password,
                        egui::Button::new("Lock item"),
                    )
                    .clicked()
                {
                    self.lock_confirmed = false;
                    self.start(ui.ctx(), path, Operation::Lock);
                }
                if ui.button("Cancel lock").clicked() {
                    self.lock_open = false;
                    self.lock_confirmed = false;
                    self.password.clear();
                    self.confirm_password.clear();
                }
            } else if ui.button("Lock with password…").clicked() {
                self.lock_open = true;
            }
        }
        if self.created.is_some() && matches!(self.operation, Some(Operation::Lock)) {
            ui.add(egui::ProgressBar::new(1.0).text("Locked · 100%"));
        }
        if let Some(output) = &self.created {
            ui.horizontal_wrapped(|ui| {
                ui.label(if is_vault(output) {
                    "Item locked."
                } else {
                    "ZIP created."
                });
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
                ui.label(if is_vault(path) {
                    "Readable copy exported."
                } else {
                    "ZIP extracted."
                });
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
    fn vault_preserves_download_metadata_stream() {
        let root = std::env::temp_dir().join(format!("dm-vault-stream-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let file = root.join("download.jpg");
        let metadata = b"[ZoneTransfer]\r\nZoneId=3\r\n";
        fs::write(&file, b"image payload").unwrap();
        fs::write(stream_path(&file, "Zone.Identifier").unwrap(), metadata).unwrap();
        let vault = lock_item(&file, "fixture-password", |_| {}).unwrap();
        assert!(!file.exists());
        assert!(unlock_item(&vault, "wrong-password").is_err());
        let session = unlock_item(&vault, "fixture-password").unwrap();
        let exported = session.folder.join("download.jpg");
        assert_eq!(fs::read(&exported).unwrap(), b"image payload");
        assert_eq!(
            fs::read(stream_path(&exported, "Zone.Identifier").unwrap()).unwrap(),
            metadata
        );
        drop(session);
        assert!(!exported.exists());
        assert!(vault.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn lock_progress_renders_percentage_before_and_after_success() {
        let (tx, rx) = mpsc::channel();
        let mut tools = ZipTools {
            request: Some(rx),
            operation: Some(Operation::Lock),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut labels = || {
            let mut frame = ctx.run_ui(Default::default(), |ui| {
                tools.render(ui, Path::new("test.jpg"), true)
            });
            frame.textures_delta.clear();
            frame
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(labels().iter().any(|label| label == "Preparing files · 0%"));
        tx.send(Ok(Update::Created(PathBuf::from("test.jpg.dmlock"))))
            .unwrap();
        assert!(labels().iter().any(|label| label == "Locked · 100%"));
    }

    #[test]
    fn vault_hides_names_rejects_wrong_password_and_restores_nested_files() {
        let root = std::env::temp_dir().join(format!("dm-vault-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let folder = root.join("album");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("secret.jpg"), b"image-payload").unwrap();
        let mut progress = Vec::new();
        let vault = lock_item(&folder, "fixture-password", |percent| {
            progress.push(percent)
        })
        .unwrap();
        assert_eq!(progress.first(), Some(&0));
        assert_eq!(progress.last(), Some(&100));
        assert!(progress.windows(2).all(|pair| pair[0] <= pair[1]));
        for phase in [5, 59, 60, 89, 90] {
            assert!(progress.contains(&phase));
        }
        assert!(!folder.exists());
        let bytes = fs::read(&vault).unwrap();
        assert!(
            !bytes
                .windows(b"secret.jpg".len())
                .any(|part| part == b"secret.jpg")
        );
        assert!(unlock_item(&vault, "wrong-password").is_err());
        assert!(!vault.with_extension("unlocked").exists());
        let output = unlock_item(&vault, "fixture-password").unwrap();
        assert_eq!(
            fs::read(output.folder.join("album/secret.jpg")).unwrap(),
            b"image-payload"
        );
        assert_ne!(unlock_item(&vault, "fixture-password").unwrap().folder, output.folder);
        let temporary = output.folder.clone();
        drop(output);
        assert!(!temporary.exists());
        assert!(vault.exists());
        fs::remove_dir_all(root).unwrap();
    }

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

    #[test]
    fn collect_unlocked_files_sorts_relative_paths_and_close_cleans_up() {
        let dir = std::env::temp_dir().join(format!(
            "dm-unlock-files-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let nested = dir.join("sub");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("b.mp3"), b"audio").unwrap();
        fs::write(dir.join("a.mp4"), b"video").unwrap();

        let collected = collect_unlocked_files(&dir);
        let labels: Vec<&str> = collected.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(labels, vec!["a.mp4", "sub/b.mp3"]);

        let mut session = UnlockedSession {
            folder: dir.clone(),
            files: collected,
        };
        session.close().unwrap();
        assert!(!dir.exists());
    }
}
