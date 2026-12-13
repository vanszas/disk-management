use serde::Deserialize;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW, SEE_MASK_NOASYNC};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct DiskHealth {
    pub name: String,
    pub media: String,
    pub status: String,
    pub diagnostic: Option<String>,
    pub temperature: Option<u64>,
    pub wear: Option<u64>,
    pub hours: Option<u64>,
    pub read_errors: Option<u64>,
    pub write_errors: Option<u64>,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct HealthReport {
    pub disks: Vec<DiskHealth>,
    pub memory_diagnostic: String,
    pub display_recovery: String,
}

pub fn read_health() -> io::Result<HealthReport> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let exe: Vec<u16> = std::env::current_exe()?.as_os_str().encode_wide().chain(Some(0)).collect();
    let verb: Vec<u16> = "runas".encode_utf16().chain(Some(0)).collect();
    let args: Vec<u16> = format!("--check-drive-health {}", listener.local_addr()?.port())
        .encode_utf16().chain(Some(0)).collect();
    let mut launch = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: verb.as_ptr(),
        lpFile: exe.as_ptr(),
        lpParameters: args.as_ptr(),
        nShow: 0,
        ..Default::default()
    };
    if unsafe { ShellExecuteExW(&mut launch) } == 0 {
        let error = io::Error::last_os_error();
        return Err(if error.raw_os_error() == Some(1223) {
            io::Error::other("Administrator approval was cancelled. Click Check drives to try again.")
        } else {
            error
        });
    }
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        match listener.accept() {
            Ok((client, _)) => {
                client.set_read_timeout(Some(Duration::from_secs(20)))?;
                let mut bytes = Vec::new();
                client.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
                if bytes.len() > 1024 * 1024 {
                    return Err(io::Error::other("Drive health response was too large."));
                }
                let result: Result<HealthReport, String> = serde_json::from_slice(&bytes)?;
                return result.map_err(io::Error::other);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "Administrator drive check did not respond."));
            }
            Err(error) => return Err(error),
        }
    }
}

pub fn send_health_report(port: u16) -> io::Result<()> {
    let mut client = TcpStream::connect_timeout(
        &(Ipv4Addr::LOCALHOST, port).into(),
        Duration::from_secs(2),
    )?;
    client.set_write_timeout(Some(Duration::from_secs(3)))?;
    let response = query_health().map_err(|error| error.to_string());
    client.write_all(&serde_json::to_vec(&response)?)
}

fn query_health() -> io::Result<HealthReport> {
    // CIM only. Counters can be missing on USB bridges, RAID and some drivers.
    let script = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$rows = @(Get-PhysicalDisk | ForEach-Object {
    $counter = $null
    $diagnostic = $null
    try { $counter = $_ | Get-StorageReliabilityCounter -ErrorAction Stop }
    catch {
        $diagnostic = if ($_.FullyQualifiedErrorId -like 'MI RESULT 2,*') {
            'Windows denied access to detailed counters.'
        } else { 'This drive did not return detailed counters.' }
    }
    $temp = $null
    if ($counter.Temperature -gt 0) { $temp = $counter.Temperature }
    [pscustomobject]@{
        Name = [string]$_.FriendlyName;
        Media = [string]$_.MediaType;
        Status = [string]$_.HealthStatus;
        Diagnostic = $diagnostic;
        Temperature = $temp;
        Wear = $counter.Wear;
        Hours = $counter.PowerOnHours;
        ReadErrors = $counter.ReadErrorsUncorrected;
        WriteErrors = $counter.WriteErrorsUncorrected;
    }
})
function LatestEvent($filter, $emptyText) {
    try {
        $event = Get-WinEvent -FilterHashtable $filter -MaxEvents 1 -ErrorAction Stop
        '{0} · {1} (event {2})' -f $event.TimeCreated.ToString('yyyy-MM-dd HH:mm'), $event.LevelDisplayName, $event.Id
    } catch {
        if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound*') { $emptyText }
        else { 'Event log unavailable' }
    }
}
$memory = LatestEvent @{LogName='System';ProviderName='Microsoft-Windows-MemoryDiagnostics-Results'} 'No recorded test'
$display = LatestEvent @{LogName='System';ProviderName='Display';Id=4101;StartTime=(Get-Date).AddDays(-7)} 'None recorded in the last 7 days'
ConvertTo-Json -Compress -InputObject @{Disks=$rows;MemoryDiagnostic=$memory;DisplayRecovery=$display}
"#;
    let powershell = std::path::PathBuf::from(
        std::env::var_os("SystemRoot")
            .ok_or_else(|| io::Error::other("Windows directory unavailable"))?,
    )
    .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut child = Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut output = Vec::new();
        stdout.take(1024 * 1024).read_to_end(&mut output)?;
        Ok::<_, io::Error>(output)
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(result.err().unwrap_or_else(|| {
                    io::Error::new(io::ErrorKind::TimedOut, "Drive health check timed out.")
                }));
            }
        }
    }?;
    if !status.success() {
        return Err(io::Error::other(
            "Windows could not read drive health counters.",
        ));
    }
    let output = reader
        .join()
        .map_err(|_| io::Error::other("Drive health reader stopped"))??;
    Ok(serde_json::from_slice(&output)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_missing_counters_from_real_zero_values() {
        let data: Vec<DiskHealth> = serde_json::from_str(
            r#"[{"Name":"SSD","Media":"SSD","Status":"Healthy","Wear":0,"Temperature":null}]"#,
        )
        .unwrap();
        assert_eq!(data[0].wear, Some(0));
        assert_eq!(data[0].temperature, None);
        assert_eq!(data[0].hours, None);
    }
}
