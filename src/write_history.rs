use crate::scanner::hardware_health::HealthReport;
use chrono::{Days, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};

#[derive(Deserialize, Serialize)]
pub struct Reading {
    pub date: NaiveDate,
    pub identity: String,
    pub name: String,
    pub written_tb: f64,
    pub wear: Option<u8>,
}

fn path() -> PathBuf {
    crate::storage::data_dir().join("ssd-write-history.json")
}

pub fn load() -> io::Result<Vec<Reading>> {
    match fs::read(path()) {
        Ok(data) => Ok(serde_json::from_slice(&data)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

pub fn record(report: &HealthReport) -> io::Result<()> {
    let date = Local::now().date_naive();
    let mut history = load()?;
    let mut changed = false;
    for disk in &report.disks {
        let Some((identity, smart)) = disk.identity.as_ref().zip(disk.smart.as_ref()) else {
            continue;
        };
        let Some(written_tb) = smart.written_tb else {
            continue;
        };
        if history
            .iter()
            .any(|r| r.date == date && &r.identity == identity)
        {
            continue;
        }
        history.push(Reading {
            date,
            identity: identity.clone(),
            name: disk.name.clone(),
            written_tb,
            wear: smart.used,
        });
        changed = true;
    }
    if changed {
        let cutoff = date.checked_sub_days(Days::new(90)).unwrap_or(date);
        history.retain(|r| r.date >= cutoff);
        let path = path();
        let temporary = path.with_extension("tmp");
        fs::create_dir_all(path.parent().expect("history directory"))?;
        fs::write(&temporary, serde_json::to_vec(&history)?)?;
        fs::rename(temporary, path)?;
    }
    Ok(())
}

pub fn delta<'a>(rows: &[&'a Reading], days: u64) -> Option<(&'a Reading, f64)> {
    let latest = rows.last()?;
    let cutoff = latest.date.checked_sub_days(Days::new(days))?;
    let baseline = rows
        .iter()
        .find(|row| row.date >= cutoff && row.date < latest.date)?;
    let gb = (latest.written_tb - baseline.written_tb) * 1000.0;
    (gb >= 0.0).then_some((*baseline, gb))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_respects_dates_and_counter_resets() {
        let reading = |day, written_tb| Reading {
            date: NaiveDate::from_ymd_opt(2026, 1, day).unwrap(),
            identity: "drive".into(),
            name: "SSD".into(),
            written_tb,
            wear: None,
        };
        let (old, recent, latest, reset) = (
            reading(1, 1.0),
            reading(7, 1.125),
            reading(10, 1.25),
            reading(11, 0.0),
        );
        assert!(delta(&[&old, &latest], 7).is_none());
        assert_eq!(
            delta(&[&old, &recent, &latest], 7).map(|(_, gb)| gb),
            Some(125.0)
        );
        assert!(delta(&[&latest, &reset], 7).is_none());
    }
}

pub fn trace_dir() -> PathBuf {
    crate::storage::data_dir().join("write-traces")
}

pub fn request_trace() -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
        UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
    };

    let exe: Vec<u16> = std::env::current_exe()?
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut launch = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: windows_sys::w!("runas"),
        lpFile: exe.as_ptr(),
        lpParameters: windows_sys::w!("--record-disk-writes"),
        ..Default::default()
    };
    if unsafe { ShellExecuteExW(&mut launch) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if launch.hProcess.is_null() {
        return Err(io::Error::other("Could not track the recorder process."));
    }
    let mut code = 1;
    unsafe {
        WaitForSingleObject(launch.hProcess, INFINITE);
        GetExitCodeProcess(launch.hProcess, &mut code);
        CloseHandle(launch.hProcess);
    }
    match code {
        0 => Ok(()),
        2 => Err(io::Error::other(
            "Windows Performance Recorder could not start. Check for an active recording.",
        )),
        _ => Err(io::Error::other(
            "Windows Performance Recorder could not save the trace.",
        )),
    }
}

pub fn record_trace() -> i32 {
    use std::io::{Read, Write};
    use std::os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, process::CommandExt};
    use std::process::Command;
    use std::time::Duration;
    use windows_sys::Win32::System::{
        SystemInformation::GetSystemDirectoryW, Threading::CREATE_NO_WINDOW,
    };

    let mut system = [0; 260];
    let length = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
    if length == 0 || length >= system.len() {
        return 2;
    }
    let wpr = PathBuf::from(std::ffi::OsString::from_wide(&system[..length])).join("wpr.exe");
    let directory = trace_dir();
    if fs::create_dir_all(&directory).is_err() {
        return 1;
    }
    let trace = directory.join(format!(
        "Disk writes {}.etl",
        Local::now().format("%Y-%m-%d %H-%M-%S")
    ));
    let run = |args: &[&std::ffi::OsStr]| {
        Command::new(&wpr)
            .args(args)
            .args(["-instancename", "DiskManagementWrites"])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .is_ok_and(|status| status.success())
    };
    let profile = std::env::temp_dir().join(format!(
        "DiskManagement-{}-{}.wprp",
        std::process::id(),
        Local::now().timestamp_millis()
    ));
    let Ok(mut file) = fs::OpenOptions::new()
        .write(true)
        .share_mode(1)
        .create_new(true)
        .open(&profile)
    else {
        return 2;
    };
    let mut argument = profile.as_os_str().to_owned();
    argument.push("!DiskManagementWrites");
    let template = include_bytes!("disk-writes.wprp");
    let written = file.write_all(template).is_ok();
    drop(file);
    let started = written
        && fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&profile)
            .is_ok_and(|mut locked| {
                let mut contents = vec![0; template.len()];
                locked.read_exact(&mut contents).is_ok()
                    && locked.read(&mut [0]).is_ok_and(|size| size == 0)
                    && contents == template
                    && run(&["-start".as_ref(), argument.as_os_str()])
            });
    let _ = fs::remove_file(profile);
    if !started {
        return 2;
    }
    std::thread::sleep(Duration::from_secs(300));
    if run(&[
        "-stop".as_ref(),
        trace.as_os_str(),
        "-skipPdbGen".as_ref(),
        "-compress".as_ref(),
    ]) {
        return 0;
    }
    run(&["-cancel".as_ref()]);
    1
}
