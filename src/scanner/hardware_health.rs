use serde::Deserialize;
use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct DiskHealth {
    pub name: String,
    pub media: String,
    pub status: String,
    pub temperature: Option<u64>,
    pub wear: Option<u64>,
    pub hours: Option<u64>,
    pub read_errors: Option<u64>,
    pub write_errors: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct HealthReport {
    pub disks: Vec<DiskHealth>,
    pub memory_diagnostic: String,
    pub display_recovery: String,
}

pub fn read_health() -> io::Result<HealthReport> {
    // CIM only. Counters can be missing on USB bridges, RAID and some drivers.
    let script = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$rows = @(Get-PhysicalDisk | ForEach-Object {
    $counter = $null
    try { $counter = $_ | Get-StorageReliabilityCounter -ErrorAction Stop } catch {}
    $temp = $null
    if ($counter.Temperature -gt 0) { $temp = $counter.Temperature }
    [pscustomobject]@{
        Name = [string]$_.FriendlyName;
        Media = [string]$_.MediaType;
        Status = [string]$_.HealthStatus;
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
