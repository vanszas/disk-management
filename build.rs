use std::path::PathBuf;
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(status) = Command::new("rc.exe").arg("/?").output() {
        if status.status.success() || !status.stdout.is_empty() || !status.stderr.is_empty() {
            return Some(PathBuf::from("rc.exe"));
        }
    }
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = std::fs::read_dir(&kits) {
        let mut candidates: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path().join("x64").join("rc.exe"))
            .filter(|p| p.is_file())
            .collect();
        candidates.sort();
        return candidates.pop();
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=assets/app_icon.ico");
    println!("cargo:rerun-if-changed=assets/app_icon.rc");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let rc_file = PathBuf::from("assets/app_icon.rc");
    let ico_file = PathBuf::from("assets/app_icon.ico");
    if !rc_file.is_file() || !ico_file.is_file() {
        return;
    }

    let Some(rc_exe) = find_rc_exe() else {
        return;
    };
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR set"));
    let res_path = out_dir.join("app_icon.res");

    let status = Command::new(rc_exe)
        .args(["/nologo", "/d"])
        .arg(format!("APP_VERSION={},0", env!("CARGO_PKG_VERSION").replace('.', ",")))
        .arg("/d")
        .arg(format!("APP_VERSION_TEXT=\"{}\"", env!("CARGO_PKG_VERSION")))
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_file)
        .status();

    if matches!(status, Ok(s) if s.success()) && res_path.is_file() {
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    }
}
