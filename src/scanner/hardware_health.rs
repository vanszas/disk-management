use serde::Deserialize;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct DiskHealth {
    pub number: Option<u32>,
    pub bus: Option<String>,
    pub identity: Option<String>,
    pub smart: Option<super::smart::Smart>,
    pub name: String,
    pub media: String,
    pub status: String,
    pub diagnostic: Option<String>,
    pub temperature: Option<u64>,
    pub wear: Option<u64>,
    #[serde(default)]
    pub volumes: Vec<String>,
    pub hours: Option<u64>,
    pub read_errors: Option<u64>,
    pub write_errors: Option<u64>,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct HealthReport {
    #[serde(default)]
    pub sensors: std::collections::BTreeMap<String, f64>,
    pub disks: Vec<DiskHealth>,
    pub memory_diagnostic: String,
    pub display_recovery: String,
}

pub fn demo_health() -> HealthReport {
    serde_json::from_str(r#"{
        "Disks":[
            {"Name":"Sample NVMe SSD","Media":"SSD","Bus":"NVMe","Status":"Healthy","Temperature":38,"Wear":17,"Volumes":["C: Used space 86.5% · 126.0 GiB free"]},
            {"Name":"Portable sample drive","Media":"SSD","Bus":"USB","Status":"Healthy","Diagnostic":"USB adapter did not expose SMART.","Volumes":["D: Used space 78.0% · 102.3 GiB free"]}
        ],"MemoryDiagnostic":"Demo","DisplayRecovery":"Demo"
    }"#).expect("valid screenshot fixture")
}

impl DiskHealth {
    pub fn wear_source(&self) -> &'static str {
        match self.smart.as_ref().and_then(|s| s.used) {
            Some(_) if self.bus.as_deref() == Some("USB") => "SCSI endurance log",
            Some(_) if self.bus.as_deref() == Some("NVMe") => "NVMe SMART",
            Some(_) => "ATA SMART",
            None if self.wear.is_some() => "Windows wear counter",
            None => "No verified endurance reading",
        }
    }

    fn merge_wear(&mut self) {
        let counter = self
            .wear
            .filter(|&v| v <= 100 && self.bus.as_deref() != Some("USB"));
        self.wear = self
            .smart
            .as_ref()
            .and_then(|s| s.used)
            .map(u64::from)
            .or(counter);
        let has_ata = self
            .smart
            .as_ref()
            .is_some_and(|s| !s.attributes.is_empty());
        if self.wear.is_some() {
            self.diagnostic = None;
        } else if has_ata {
            self.diagnostic = Some("ATA SMART available. No verified endurance mapping for this model. See raw SMART attributes in Hardware Monitor.".into());
        }
    }

    pub fn summary(&self) -> String {
        let temp = self
            .temperature
            .map_or_else(|| "N/A".into(), |v| format!("{v}°C"));
        let left = self.wear.map_or_else(
            || "N/A".into(),
            |v| format!("{}%", 100u64.saturating_sub(v)),
        );
        format!("Health: {left} · {temp}")
    }
}
impl HealthReport {
    pub fn tooltip(&self) -> String {
        if self.disks.is_empty() {
            return "Drive sensors: N/A".into();
        }
        let mut lines = self
            .disks
            .iter()
            .take(2)
            .map(|d| {
                let name =
                    String::from_utf16_lossy(&d.name.encode_utf16().take(16).collect::<Vec<_>>());
                format!("{name}: {}", d.summary())
            })
            .collect::<Vec<_>>();
        if self.disks.len() > 2 {
            lines.push("More in popup".into());
        }
        lines.join("\n")
    }
    pub fn warning(&self) -> Option<String> {
        let mut warnings = Vec::new();
        for disk in &self.disks {
            let name = &disk.name;
            if matches!(disk.status.as_str(), "Warning" | "Unhealthy")
                || disk.smart.as_ref().is_some_and(|s| {
                    s.warning != 0
                        || s.media_errors.unwrap_or(0) > 0
                        || s.spare.zip(s.threshold).is_some_and(|(a, b)| a < b)
                })
            {
                warnings.push(format!("{name}: check drive health"));
            }
            if disk.wear.is_some_and(|v| v >= 90) {
                warnings.push(format!("{name}: endurance used >= 90%"));
            }
            if disk
                .temperature
                .is_some_and(|v| v >= if disk.media == "HDD" { 55 } else { 70 })
            {
                warnings.push(format!("{name}: high temperature"));
            }
        }
        for (label, value) in &self.sensors {
            if label.ends_with("(°C)") && *value >= 90.0 {
                warnings.push(format!("{label}: high temperature"));
            }
        }
        (!warnings.is_empty()).then(|| warnings.join("; "))
    }
}

pub fn read_health() -> io::Result<HealthReport> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let exe: Vec<u16> = std::env::current_exe()?
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let verb: Vec<u16> = "runas".encode_utf16().chain(Some(0)).collect();
    let args: Vec<u16> = format!("--check-drive-health {}", listener.local_addr()?.port())
        .encode_utf16()
        .chain(Some(0))
        .collect();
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
            io::Error::other(
                "Administrator approval was cancelled. Click Check drives to try again.",
            )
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
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Administrator drive check did not respond.",
                ));
            }
            Err(error) => return Err(error),
        }
    }
}

pub fn send_health_report(port: u16) -> io::Result<()> {
    let mut client =
        TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(2))?;
    client.set_write_timeout(Some(Duration::from_secs(3)))?;
    let response = query_health().map_err(|error| error.to_string());
    client.write_all(&serde_json::to_vec(&response)?)
}

pub fn query_health() -> io::Result<HealthReport> {
    let script = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$rows = @(Get-PhysicalDisk | ForEach-Object {
    $drive = @($_ | Get-Disk -ErrorAction SilentlyContinue)
    $number = $null
    if ($drive.Count -eq 1) { $number = $drive[0].Number }
    $identity = $null
    if ($_.UniqueId) { $identity = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([Text.Encoding]::UTF8.GetBytes([string]$_.UniqueId))) }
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
        Bus = [string]$_.BusType;
        Number = $number;
        Volumes = @(if ($null -ne $number) {
            Get-Partition -DiskNumber $number -ErrorAction SilentlyContinue | Where-Object DriveLetter -Match '^[A-Za-z]$' | ForEach-Object {
                try {
                    $v = [IO.DriveInfo]::new([string]$_.DriveLetter)
                    if ($v.IsReady -and $v.TotalSize -gt 0) {
                        '{0}: Used space {1:F1}% · {2:F1} GiB free' -f $_.DriveLetter, (100 * (1 - $v.TotalFreeSpace / $v.TotalSize)), ($v.TotalFreeSpace / 1GB)
                    }
                } catch {}
            }
        });
        Identity = $identity;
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
$s = @{}
$ErrorActionPreference = 'SilentlyContinue'
Get-CimInstance Win32_PhysicalMemory | ForEach-Object { if ($_.ConfiguredClockSpeed -gt 0) { $s["RAM $($_.DeviceLocator) (MT/s)"] = $_.ConfiguredClockSpeed } }
Get-CimInstance Win32_Processor | ForEach-Object { if ($_.CurrentClockSpeed -gt 0) { $s["$($_.DeviceID) WMI clock (MHz)"] = $_.CurrentClockSpeed } }
Get-CimInstance Win32_Battery | ForEach-Object { if ($null -ne $_.EstimatedChargeRemaining -and $_.EstimatedChargeRemaining -le 100) { $s["Battery $($_.Name) charge (%)"] = $_.EstimatedChargeRemaining } }
Get-CimInstance -Namespace root/wmi -Class BatteryStaticData | ForEach-Object {
    $id = $_.InstanceName; $design = $_.DesignedCapacity
    $full = (Get-CimInstance -Namespace root/wmi -Class BatteryFullChargedCapacity | Where-Object InstanceName -eq $id).FullChargedCapacity
    $cycles = (Get-CimInstance -Namespace root/wmi -Class BatteryCycleCount | Where-Object InstanceName -eq $id).CycleCount
    $label = "Battery $($_.DeviceName)"
    if ($design -gt 0 -and $full -gt 0 -and $design -lt 4294967295 -and $full -lt 4294967295) {
        $s["$label design (mWh)"]=$design; $s["$label full (mWh)"]=$full; $s["$label health (%)"]=100.0*$full/$design
    }
    if ($null -ne $cycles) { $s["$label cycles"]=$cycles }
}
Get-CimInstance -Namespace root/LibreHardwareMonitor -Class Sensor | ForEach-Object {
    $unit = @{Temperature='°C';Voltage='V';Clock='MHz';Fan='RPM';Power='W';Load='%'}[$_.SensorType]
    if ($unit -and $null -ne $_.Value) { $s["$($_.Identifier) $($_.Name) ($unit)"]=$_.Value }
}
ConvertTo-Json -Depth 5 -Compress -InputObject @{Disks=$rows;MemoryDiagnostic=$memory;DisplayRecovery=$display;Sensors=$s}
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
    let mut report: HealthReport = serde_json::from_slice(&output)?;
    for disk in &mut report.disks {
        if let (Some(number), Some(bus)) = (disk.number, &disk.bus) {
            disk.smart = super::smart::read(number, bus);
            if bus == "USB" {
                if let Err(reason) = super::smart::usb_health(number, &mut disk.smart) {
                    disk.diagnostic = Some(reason);
                }
            }
            if let Some(smart) = &disk.smart {
                disk.temperature = smart.temperature.or(disk.temperature);
                disk.hours = smart.hours.or(disk.hours);
            }
        }
        disk.merge_wear();
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads local Windows hardware"]
    fn live_drive_report() {
        let report = query_health().unwrap();
        assert!(!report.disks.is_empty());
        println!("{}", report.tooltip());
        for disk in report.disks {
            println!("{} {:?} {:?}", disk.status, disk.volumes, disk.smart);
        }
    }
    #[test]
    fn usb_zero_requires_confirmation() {
        let mut d: DiskHealth = serde_json::from_str(
            r#"{"Name":"USB","Media":"SSD","Bus":"USB","Status":"Healthy","Wear":0}"#,
        )
        .unwrap();
        d.merge_wear();
        assert_eq!(d.wear, None);
        d.wear = Some(1);
        d.smart = Some(crate::scanner::smart::Smart {
            attributes: vec![(231, 100, 99)],
            ..Default::default()
        });
        d.merge_wear();
        assert_eq!(d.wear, None);
        assert!(
            d.diagnostic
                .as_deref()
                .unwrap()
                .contains("ATA SMART available")
        );
        assert!(d.summary().starts_with("Health: N/A"));
        d.smart.as_mut().unwrap().used = Some(0);
        d.merge_wear();
        assert_eq!(d.wear, Some(0));
        assert!(d.diagnostic.is_none());
        assert_eq!(d.wear_source(), "SCSI endurance log");
    }
    #[test]
    fn tray_summary_without_alerts() {
        let report: HealthReport=serde_json::from_str(r#"{"Disks":[{"Name":"An unusually long drive name","Media":"SSD","Status":"Healthy","Temperature":48,"Wear":17},{"Name":"Another long external drive","Media":"SSD","Status":"Healthy"},{"Name":"Other","Media":"SSD","Status":"Healthy"}],"MemoryDiagnostic":"","DisplayRecovery":""}"#).unwrap();
        let tip = format!("DiskManagement\n{}", report.tooltip());
        assert!(
            tip.encode_utf16().count() < 128
                && tip.contains("48°C")
                && tip.contains("83%")
                && tip.contains("N/A")
                && tip.contains("More in popup")
        );
        assert!(report.disks[0].summary().contains("Health: 83%"));
        assert!(report.disks[1].summary().contains("Health: N/A"));
        assert!(report.warning().is_none());
    }
    #[test]
    fn separates_missing_counters_from_real_zero_values() {
        let data: Vec<DiskHealth> = serde_json::from_str(
            r#"[{"Name":"SSD","Media":"SSD","Status":"Healthy","Wear":0,"Temperature":null}]"#,
        )
        .unwrap();
        assert_eq!(data[0].wear, Some(0));
        assert_eq!(data[0].temperature, None);
        assert_eq!(data[0].hours, None);
        let mut report = HealthReport {
            disks: data,
            sensors: Default::default(),
            memory_diagnostic: String::new(),
            display_recovery: String::new(),
        };
        assert!(report.warning().is_none());
        report.disks[0].temperature = Some(70);
        assert!(report.warning().unwrap().contains("high temperature"));
        report.disks[0].temperature = None;
        report.disks[0].smart = Some(super::super::smart::Smart {
            warning: 1,
            ..Default::default()
        });
        assert!(report.warning().unwrap().contains("check drive"));
    }
}
