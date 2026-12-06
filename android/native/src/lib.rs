use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

type Rect = [f32; 4];

pub fn sha256_file_hex(path: &Path) -> std::io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    Ok(out)
}

pub fn walk_dir_tsv(root: &Path, max_entries: usize) -> String {
    let mut out = String::new();
    if !root.exists() {
        return out;
    }
    let mut queue: VecDeque<PathBuf> = VecDeque::new();
    queue.push_back(root.to_path_buf());
    let mut count = 0usize;

    while let Some(dir) = queue.pop_front() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for item in rd.flatten() {
            if count >= max_entries {
                return out;
            }
            let path = item.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            let is_dir = meta.is_dir();
            let size = if is_dir { 0 } else { meta.len() };
            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let p_str = path.to_string_lossy().replace(['\t', '\n', '\r'], " ");
            use std::fmt::Write;
            let _ = writeln!(
                out,
                "{p_str}\t{size}\t{mtime_ms}\t{}",
                if is_dir { 1 } else { 0 }
            );
            count += 1;
            if is_dir {
                queue.push_back(path);
            }
        }
    }
    out
}

pub fn layout(weights: &[i64]) -> Vec<Rect> {
    let mut result = vec![[0.0; 4]; weights.len()];
    let entries: Vec<_> = weights
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, size)| *size > 0)
        .collect();
    split(&entries, [0.0, 0.0, 1.0, 1.0], &mut result);
    result
}

fn split(entries: &[(usize, i64)], rect: Rect, result: &mut [Rect]) {
    match entries {
        [] => return,
        [(index, _)] => {
            result[*index] = rect;
            return;
        }
        _ => {}
    }
    let sum: f64 = entries.iter().map(|(_, weight)| *weight as f64).sum();
    let mut left = 0.0;
    let mut middle = 0;
    while middle + 1 < entries.len() && left < sum / 2.0 {
        left += entries[middle].1 as f64;
        middle += 1;
    }
    let [x, y, width, height] = rect;
    let ratio = (left / sum) as f32;
    let (a, b) = if width >= height {
        let w = width * ratio;
        ([x, y, w, height], [x + w, y, width - w, height])
    } else {
        let h = height * ratio;
        ([x, y, width, h], [x, y + h, width, height - h])
    };
    split(&entries[..middle], a, result);
    split(&entries[middle..], b, result);
}

#[cfg(target_os = "android")]
mod bridge {
    use jni::{
        JNIEnv,
        objects::{JClass, JLongArray, JString},
        sys::{jfloatArray, jstring},
    };
    use std::path::Path;

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_diskmanagement_mobile_Treemap_layout(
        env: JNIEnv<'_>,
        _class: JClass<'_>,
        input: JLongArray<'_>,
    ) -> jfloatArray {
        let result = (|| {
            let mut weights = vec![0; env.get_array_length(&input)? as usize];
            env.get_long_array_region(&input, 0, &mut weights)?;
            let values: Vec<_> = super::layout(&weights).into_iter().flatten().collect();
            let output = env.new_float_array(values.len() as i32)?;
            env.set_float_array_region(&output, 0, &values)?;
            Ok::<_, jni::errors::Error>(output.into_raw())
        })();
        result.unwrap_or(std::ptr::null_mut())
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_diskmanagement_mobile_NativeCore_sha256File(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        path: JString<'_>,
    ) -> jstring {
        let res = (|| -> Result<jstring, jni::errors::Error> {
            let jstr = env.get_string(&path)?;
            let p = Path::new(jstr.to_str().unwrap_or_default());
            match super::sha256_file_hex(p) {
                Ok(hex) => Ok(env.new_string(hex)?.into_raw()),
                Err(_) => Ok(std::ptr::null_mut()),
            }
        })();
        res.unwrap_or(std::ptr::null_mut())
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_diskmanagement_mobile_NativeCore_walkDirTsv(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        root: JString<'_>,
        max_entries: i32,
    ) -> jstring {
        let res = (|| -> Result<jstring, jni::errors::Error> {
            let jstr = env.get_string(&root)?;
            let p = Path::new(jstr.to_str().unwrap_or_default());
            let out = super::walk_dir_tsv(p, max_entries.max(1) as usize);
            Ok(env.new_string(out)?.into_raw())
        })();
        res.unwrap_or(std::ptr::null_mut())
    }
}

#[test]
fn test_area_and_empty() {
    assert!(layout(&[]).is_empty());
    let result = layout(&[60, 25, 15, 0]);
    for (tile, expected) in result.iter().zip([0.6, 0.25, 0.15, 0.0]) {
        assert!((tile[2] * tile[3] - expected).abs() < 0.0001);
        assert!(tile[0] + tile[2] <= 1.0001 && tile[1] + tile[3] <= 1.0001);
    }
}

#[test]
fn test_sha256_and_walk_tsv() {
    let dir = std::env::temp_dir().join(format!("dm-jni-test-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let sample = dir.join("hello.txt");
    fs::write(&sample, b"abc").unwrap();

    let hex = sha256_file_hex(&sample).unwrap();
    assert_eq!(
        hex,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    let tsv = walk_dir_tsv(&dir, 100);
    assert!(tsv.contains("hello.txt\t3\t"));

    let _ = fs::remove_dir_all(&dir);
}
