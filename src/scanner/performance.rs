use serde::Serialize;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows_sys::Win32::System::{Performance::*, SystemInformation::*};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Sample {
    pub cpu_name: String,
    pub physical_cores: Option<u32>,
    pub logical_cores: u32,
    pub cpu: Option<f64>,
    pub cores: Vec<(String, f64)>,
    pub ram_used: Option<u64>,
    pub ram_total: Option<u64>,
    pub disk_read_bps: Option<u64>,
    pub disk_write_bps: Option<u64>,
    pub net_rx_bps: Option<u64>,
    pub net_tx_bps: Option<u64>,
    pub adapters: Vec<Adapter>,
    pub processes: Vec<Process>,
    pub sampled_at: Option<chrono::DateTime<chrono::Local>>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Adapter {
    pub id: u64,
    pub name: String,
    pub dedicated_capacity: Option<u64>,
    pub shared_capacity: Option<u64>,
    pub dedicated: Option<u64>,
    pub shared: Option<u64>,
    pub load: Option<f64>,
    pub temperature_c: Option<u32>,
    pub sensors: NvidiaSensors,
    pub processes: Vec<GpuProcess>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    pub cpu: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct GpuProcess {
    pub pid: u32,
    pub dedicated: Option<u64>,
    pub shared: Option<u64>,
    pub load: Option<f64>,
}

const COUNTERS: [&str; 9] = [
    r"\GPU Adapter Memory(*)\Dedicated Usage",
    r"\GPU Adapter Memory(*)\Shared Usage",
    r"\GPU Process Memory(*)\Dedicated Usage",
    r"\GPU Process Memory(*)\Shared Usage",
    r"\GPU Engine(*)\Utilization Percentage",
    r"\PhysicalDisk(_Total)\Disk Read Bytes/sec",
    r"\PhysicalDisk(_Total)\Disk Write Bytes/sec",
    r"\Network Interface(*)\Bytes Received/sec",
    r"\Network Interface(*)\Bytes Sent/sec",
];

pub struct Sampler {
    query: PDH_HQUERY,
    counters: [PDH_HCOUNTER; COUNTERS.len()],
    name: String,
    physical: Option<u32>,
    logical: u32,
    adapters: Vec<Adapter>,
    cpu: NativeCpu,
    vendor: VendorFallback,
}

impl Drop for Sampler {
    fn drop(&mut self) {
        if !self.query.is_null() {
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}

impl Sampler {
    // The sampler lives on one worker. Raw PDH handles never cross threads.
    pub fn new() -> Self {
        let mut query = null_mut();
        let mut counters = [null_mut(); COUNTERS.len()];
        if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } == 0 {
            for (path, counter) in COUNTERS.iter().zip(&mut counters) {
                let path: Vec<_> = path.encode_utf16().chain(Some(0)).collect();
                unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, counter) };
            }
            unsafe { PdhCollectQueryData(query) };
        }
        let name = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
            .and_then(|key| key.get_value::<String, _>("ProcessorNameString"))
            .map(|value| value.trim().to_owned())
            .unwrap_or_else(|_| "CPU".into());
        Self {
            query,
            counters,
            name,
            physical: physical_cores(),
            logical: unsafe {
                windows_sys::Win32::System::Threading::GetActiveProcessorCount(0xffff)
            }
            .max(1),
            adapters: adapters(),
            cpu: NativeCpu::new(),
            vendor: VendorFallback::new(),
        }
    }

    pub fn collect(&mut self) -> Sample {
        if !self.query.is_null() {
            unsafe { PdhCollectQueryData(self.query) };
        }
        let [
            dedicated,
            shared,
            proc_dedicated,
            proc_shared,
            engines,
            disk_read,
            disk_write,
            net_rx,
            net_tx,
        ] = self.counters.map(counter_values);
        let (system, cores, processes) = self.cpu.collect(self.logical);
        let mut adapters = self.adapters.clone();
        for (values, is_shared) in [(&dedicated, false), (&shared, true)] {
            for (instance, value) in values {
                let Some(id) = adapter_id(instance) else {
                    continue;
                };
                let gpu = adapter_for(&mut adapters, id);
                let field = if is_shared {
                    &mut gpu.shared
                } else {
                    &mut gpu.dedicated
                };
                *field = Some(field.unwrap_or(0).saturating_add(*value as u64));
            }
        }
        let mut gpu_processes = HashMap::<(u64, u32), GpuProcess>::new();
        for (values, is_shared) in [(&proc_dedicated, false), (&proc_shared, true)] {
            for (instance, value) in values {
                let (Some(id), Some(pid)) = (adapter_id(instance), gpu_pid(instance)) else {
                    continue;
                };
                let row = gpu_processes
                    .entry((id, pid))
                    .or_insert_with(|| GpuProcess {
                        pid,
                        ..Default::default()
                    });
                let field = if is_shared {
                    &mut row.shared
                } else {
                    &mut row.dedicated
                };
                *field = Some(field.unwrap_or(0).saturating_add(*value as u64));
            }
        }
        // Sum PID contributions for the same physical engine, then show the busiest engine.
        let mut per_engine = HashMap::<(u64, &str), f64>::new();
        for (instance, value) in &engines {
            let (Some(id), Some(pid), Some((_, engine))) = (
                adapter_id(instance),
                gpu_pid(instance),
                instance.split_once("_phys_"),
            ) else {
                continue;
            };
            *per_engine.entry((id, engine)).or_default() += value;
            let row = gpu_processes
                .entry((id, pid))
                .or_insert_with(|| GpuProcess {
                    pid,
                    ..Default::default()
                });
            row.load = Some(row.load.unwrap_or(0.).max(value.clamp(0., 100.)));
        }
        for ((id, _), load) in per_engine {
            let gpu = adapter_for(&mut adapters, id);
            gpu.load = Some(gpu.load.unwrap_or(0.).max(load.clamp(0., 100.)));
        }
        for ((id, _), row) in gpu_processes {
            if row.dedicated.unwrap_or(0) > 0
                || row.shared.unwrap_or(0) > 0
                || row.load.unwrap_or(0.) > 0.
            {
                adapter_for(&mut adapters, id).processes.push(row);
            }
        }
        for gpu in &mut adapters {
            gpu.processes.sort_unstable_by_key(|row| {
                (
                    std::cmp::Reverse(row.dedicated.unwrap_or_default()),
                    row.pid,
                )
            });
        }

        self.vendor.update(&mut adapters);
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        let has_memory = unsafe { GlobalMemoryStatusEx(&mut memory) } != 0;
        Sample {
            cpu_name: self.name.clone(),
            physical_cores: self.physical,
            logical_cores: self.logical,
            cpu: system,
            cores,
            adapters,
            processes,
            ram_used: has_memory.then(|| memory.ullTotalPhys.saturating_sub(memory.ullAvailPhys)),
            ram_total: has_memory.then_some(memory.ullTotalPhys),
            disk_read_bps: sum_counter_bps(&disk_read, false),
            disk_write_bps: sum_counter_bps(&disk_write, false),
            net_rx_bps: sum_counter_bps(&net_rx, true),
            net_tx_bps: sum_counter_bps(&net_tx, true),
            sampled_at: Some(chrono::Local::now()),
        }
    }
}

fn adapter_for(adapters: &mut Vec<Adapter>, id: u64) -> &mut Adapter {
    if let Some(index) = adapters.iter().position(|gpu| gpu.id == id) {
        return &mut adapters[index];
    }
    adapters.push(Adapter {
        id,
        name: format!("Adapter {:08x}:{:08x}", id >> 32, id as u32),
        ..Default::default()
    });
    adapters.last_mut().unwrap()
}

fn adapter_id(instance: &str) -> Option<u64> {
    let (_, luid) = instance.split_once("luid_")?;
    let mut parts = luid.split('_');
    let high = u32::from_str_radix(parts.next()?.strip_prefix("0x")?, 16).ok()?;
    let low = u32::from_str_radix(parts.next()?.strip_prefix("0x")?, 16).ok()?;
    Some((u64::from(high) << 32) | u64::from(low))
}

fn gpu_pid(instance: &str) -> Option<u32> {
    instance
        .strip_prefix("pid_")?
        .split('_')
        .next()?
        .parse()
        .ok()
}

fn adapters() -> Vec<Adapter> {
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    for index in 0..64 {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            continue;
        }
        let end = desc
            .Description
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(desc.Description.len());
        result.push(Adapter {
            id: (u64::from(desc.AdapterLuid.HighPart as u32) << 32)
                | u64::from(desc.AdapterLuid.LowPart),
            name: String::from_utf16_lossy(&desc.Description[..end]),
            dedicated_capacity: Some(desc.DedicatedVideoMemory as u64),
            shared_capacity: Some(desc.SharedSystemMemory as u64),
            ..Default::default()
        });
    }
    result
}

fn physical_cores() -> Option<u32> {
    let mut length = 0;
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, null_mut(), &mut length) };
    if length < 8 {
        return None;
    }
    let mut data = vec![0u64; (length as usize).div_ceil(8)];
    if unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            data.as_mut_ptr().cast(),
            &mut length,
        )
    } == 0
    {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), length as usize) };
    let mut offset = 0;
    let mut count = 0;
    while let Some(header) = bytes.get(offset..offset + 8) {
        let size = u32::from_ne_bytes(header[4..8].try_into().ok()?) as usize;
        if size < 8 || offset + size > bytes.len() {
            return None;
        }
        count += 1;
        offset += size;
    }
    (offset == bytes.len() && count > 0).then_some(count)
}

fn counter_values(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    if counter.is_null() {
        return Vec::new();
    }
    let mut bytes = 0;
    let mut count = 0;
    const NO_CAP_100: u32 = 0x8000;
    let format = PDH_FMT_DOUBLE | NO_CAP_100;
    if unsafe { PdhGetFormattedCounterArrayW(counter, format, &mut bytes, &mut count, null_mut()) }
        != PDH_MORE_DATA
    {
        return Vec::new();
    }
    let mut buffer = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
    if unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            format,
            &mut bytes,
            &mut count,
            buffer.as_mut_ptr().cast(),
        )
    } != 0
    {
        return Vec::new();
    }
    if (count as usize).saturating_mul(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())
        > std::mem::size_of_val(buffer.as_slice())
    {
        return Vec::new();
    }
    let values = unsafe {
        std::slice::from_raw_parts(
            buffer.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
            count as usize,
        )
    };
    values
        .iter()
        .filter_map(|item| {
            if item.szName.is_null() || item.FmtValue.CStatus > 1 {
                return None;
            }
            let value = unsafe { item.FmtValue.Anonymous.doubleValue };
            if !value.is_finite() || value < 0. {
                return None;
            }
            let name = utf16_in_buffer(item.szName.cast(), &buffer)?;
            Some((name, value))
        })
        .collect()
}

fn utf16_in_buffer(ptr: *const c_void, buffer: &[usize]) -> Option<String> {
    let start = buffer.as_ptr() as usize;
    let end = start + std::mem::size_of_val(buffer);
    let address = ptr as usize;
    if address < start || address >= end || !address.is_multiple_of(2) {
        return None;
    }
    let region = unsafe { std::slice::from_raw_parts(ptr.cast::<u16>(), (end - address) / 2) };
    let len = region.iter().position(|&ch| ch == 0)?;
    Some(String::from_utf16_lossy(&region[..len]))
}

fn is_virtual_net_interface(name: &str) -> bool {
    let lc = name.to_ascii_lowercase();
    lc.contains("loopback") || lc.contains("isatap") || lc.contains("teredo")
}

fn sum_counter_bps(values: &[(String, f64)], filter_virtual_net: bool) -> Option<u64> {
    let mut found = false;
    let mut total = 0.0f64;
    for (instance, value) in values {
        if !value.is_finite() || *value < 0.0 {
            continue;
        }
        if filter_virtual_net && is_virtual_net_interface(instance) {
            continue;
        }
        found = true;
        total += *value;
    }
    found.then(|| total.round().clamp(0.0, u64::MAX as f64) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_counter_instances_identify_adapter_and_process() {
        let engine = "pid_832_luid_0x00000001_0x0000a10f_phys_0_eng_2_engtype_Compute";
        assert_eq!(adapter_id(engine), Some(0x000000010000a10f));
        assert_eq!(gpu_pid(engine), Some(832));
        assert_eq!(
            adapter_id("luid_0x00000001_0x0000a10f_phys_0"),
            adapter_id(engine)
        );
        assert_eq!(gpu_pid("luid_0x00000001_0x0000a10f_phys_0"), None);
    }

    #[test]
    fn io_counter_aggregation_filters_virtual_nics_and_non_finite_values() {
        assert!(is_virtual_net_interface("Software Loopback Interface 1"));
        assert!(is_virtual_net_interface("Microsoft ISATAP Adapter"));
        assert!(is_virtual_net_interface(
            "Teredo Tunneling Pseudo-Interface"
        ));
        assert!(!is_virtual_net_interface(
            "Realtek PCIe GbE Family Controller"
        ));

        let net = vec![
            ("Software Loopback Interface 1".to_string(), 999_999.0),
            ("Microsoft ISATAP Adapter".to_string(), 500.0),
            ("Teredo Tunneling Pseudo-Interface".to_string(), 250.0),
            ("Realtek PCIe GbE".to_string(), 1_200.4),
            ("Intel Wi-Fi 6".to_string(), 800.4),
            ("Broken".to_string(), -5.0),
            ("NaN NIC".to_string(), f64::NAN),
        ];
        assert_eq!(sum_counter_bps(&net, true), Some(2_001));

        let only_virtual = vec![("Loopback Pseudo-Interface 1".to_string(), 1234.0)];
        assert_eq!(sum_counter_bps(&only_virtual, true), None);

        let disk = vec![("_Total".to_string(), 42_123_456.6)];
        assert_eq!(sum_counter_bps(&disk, false), Some(42_123_457));
        assert_eq!(sum_counter_bps(&[], false), None);
    }

    #[test]
    fn windows_performance_sample_contains_cpu_memory_and_processes() {
        let mut sampler = Sampler::new();
        sampler.collect();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let sample = sampler.collect();
        eprintln!(
            "CPU {:?}, {} logical samples, {} processes, GPU {:?}",
            sample.cpu,
            sample.cores.len(),
            sample.processes.len(),
            sample
                .adapters
                .iter()
                .map(|gpu| (&gpu.name, gpu.load, gpu.dedicated, gpu.shared))
                .collect::<Vec<_>>()
        );
        assert!(
            sample
                .cpu
                .is_some_and(|usage| (0. ..=100.).contains(&usage))
        );
        assert!(
            sample
                .ram_used
                .zip(sample.ram_total)
                .is_some_and(|(used, total)| used <= total)
        );
        assert!(!sample.cores.is_empty());
        assert!(
            sample
                .processes
                .iter()
                .any(|row| row.pid == std::process::id() && row.cpu.is_some())
        );
    }
}

use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct ProcessorTimes {
    idle: i64,
    kernel: i64,
    user: i64,
    dpc: i64,
    interrupt: i64,
    interrupt_count: u32,
}

impl ProcessorTimes {
    fn delta(self, before: Self) -> Option<(u64, u64)> {
        let total = self
            .kernel
            .checked_sub(before.kernel)?
            .checked_add(self.user.checked_sub(before.user)?)?;
        let idle = self.idle.checked_sub(before.idle)?;
        if total <= 0 || idle < 0 || idle > total {
            return None;
        }
        Some(((total - idle) as u64, total as u64))
    }
}

struct NativeCpu {
    at: Instant,
    cores: Vec<ProcessorTimes>,
    system: Option<ProcessorTimes>,
    processes: HashMap<u32, (u64, u64)>,
}

impl NativeCpu {
    fn new() -> Self {
        Self {
            at: Instant::now(),
            cores: read_core_times(),
            system: system_times(),
            processes: HashMap::new(),
        }
    }

    fn collect(&mut self, logical: u32) -> (Option<f64>, Vec<(String, f64)>, Vec<Process>) {
        let elapsed = self.at.elapsed().as_secs_f64();
        self.at = Instant::now();
        let cores = read_core_times();
        let mut total_active = 0u64;
        let mut total_time = 0u64;
        let usage = if cores.len() == self.cores.len() {
            cores
                .iter()
                .zip(&self.cores)
                .enumerate()
                .filter_map(|(index, (next, before))| {
                    let (active, elapsed) = next.delta(*before)?;
                    total_active = total_active.saturating_add(active);
                    total_time = total_time.saturating_add(elapsed);
                    Some((
                        format!("CPU {index}"),
                        active as f64 * 100. / elapsed as f64,
                    ))
                })
                .collect()
        } else {
            Vec::new()
        };
        self.cores = cores;
        let system = system_times();
        let fallback = system
            .zip(self.system)
            .and_then(|(next, before)| next.delta(before))
            .map(|(active, total)| active as f64 * 100. / total as f64);
        self.system = system;
        let total = if total_time > 0 {
            Some(total_active as f64 * 100. / total_time as f64)
        } else {
            fallback
        };

        let mut next = HashMap::new();
        let mut processes = Vec::new();
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot != INVALID_HANDLE_VALUE {
            let mut row = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut valid = unsafe { Process32FirstW(snapshot, &mut row) } != 0;
            while valid {
                let pid = row.th32ProcessID;
                if pid > 0 {
                    let end = row
                        .szExeFile
                        .iter()
                        .position(|&ch| ch == 0)
                        .unwrap_or(row.szExeFile.len());
                    let name = String::from_utf16_lossy(&row.szExeFile[..end]);
                    let cpu = process_times(pid).and_then(|(created, ticks)| {
                        next.insert(pid, (created, ticks));
                        self.processes
                            .get(&pid)
                            .filter(|&&(before, _)| before == created)
                            .and_then(|&(_, before)| ticks.checked_sub(before))
                            .filter(|_| elapsed >= 0.15)
                            .map(|used| {
                                (used as f64 / (elapsed * f64::from(logical) * 100_000.))
                                    .clamp(0., 100.)
                            })
                    });
                    processes.push(Process { pid, name, cpu });
                }
                valid = unsafe { Process32NextW(snapshot, &mut row) } != 0;
            }
            unsafe { CloseHandle(snapshot) };
        }
        self.processes = next;
        processes.sort_unstable_by(|a, b| {
            b.cpu
                .unwrap_or(-1.)
                .total_cmp(&a.cpu.unwrap_or(-1.))
                .then_with(|| a.pid.cmp(&b.pid))
        });
        (total, usage, processes)
    }
}

fn read_core_times() -> Vec<ProcessorTimes> {
    use windows_sys::Wdk::System::SystemInformation::{
        NtQuerySystemInformation, SystemProcessorPerformanceInformation,
    };
    let logical = unsafe { windows_sys::Win32::System::Threading::GetActiveProcessorCount(0xffff) };
    let mut result = vec![ProcessorTimes::default(); logical as usize];
    let mut bytes = 0;
    let status = unsafe {
        NtQuerySystemInformation(
            SystemProcessorPerformanceInformation,
            result.as_mut_ptr().cast(),
            (result.len() * size_of::<ProcessorTimes>()) as u32,
            &mut bytes,
        )
    };
    if status < 0 || !(bytes as usize).is_multiple_of(size_of::<ProcessorTimes>()) {
        return Vec::new();
    }
    result.truncate(bytes as usize / size_of::<ProcessorTimes>());
    result
}

fn ticks(value: FILETIME) -> u64 {
    (u64::from(value.dwHighDateTime) << 32) | u64::from(value.dwLowDateTime)
}

fn system_times() -> Option<ProcessorTimes> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    (unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0).then(|| ProcessorTimes {
        idle: ticks(idle) as i64,
        kernel: ticks(kernel) as i64,
        user: ticks(user) as i64,
        ..Default::default()
    })
}

fn process_times(pid: u32) -> Option<(u64, u64)> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let (mut created, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let valid =
        unsafe { GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user) } != 0;
    unsafe { CloseHandle(handle) };
    valid.then(|| (ticks(created), ticks(kernel).saturating_add(ticks(user))))
}

struct VendorFallback {
    request: std::sync::mpsc::SyncSender<()>,
    result: std::sync::mpsc::Receiver<Vec<VendorGpu>>,
    last: Option<Instant>,
    pending: bool,
    data: Vec<VendorGpu>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct NvidiaSensors {
    pub watts: Option<f64>,
    pub fan: Option<f64>,
    pub graphics_mhz: Option<f64>,
    pub memory_mhz: Option<f64>,
    pub thermal_slowdown: Option<bool>,
}

struct VendorGpu {
    sensors: NvidiaSensors,
    name: String,
    load: Option<f64>,
    used: Option<u64>,
    total: Option<u64>,
    temperature: Option<u32>,
}

impl VendorFallback {
    fn new() -> Self {
        let (request, rx) = std::sync::mpsc::sync_channel(1);
        let (tx, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                if tx.send(vendor_gpus()).is_err() {
                    break;
                }
            }
        });
        Self {
            request,
            result,
            last: None,
            pending: false,
            data: Vec::new(),
        }
    }

    fn update(&mut self, adapters: &mut [Adapter]) {
        if let Ok(data) = self.result.try_recv() {
            self.data = data;
            self.pending = false;
        }
        if adapters
            .iter()
            .any(|gpu| gpu.name.to_ascii_lowercase().contains("nvidia"))
            && !self.pending
            && self.last.is_none_or(|last| last.elapsed().as_secs() >= 3)
        {
            self.last = Some(Instant::now());
            self.pending = self.request.try_send(()).is_ok();
        }
        if self
            .last
            .is_none_or(|last| last.elapsed() > Duration::from_secs(10))
        {
            return;
        }
        for gpu in &self.data {
            let mut matches = adapters
                .iter_mut()
                .filter(|adapter| adapter.name.eq_ignore_ascii_case(&gpu.name));
            if let (Some(adapter), None) = (matches.next(), matches.next()) {
                adapter.load = adapter.load.or(gpu.load);
                if adapter.dedicated.is_none() {
                    adapter.dedicated = gpu.used;
                    adapter.dedicated_capacity = gpu.total.or(adapter.dedicated_capacity);
                }
                adapter.temperature_c = gpu.temperature;
                adapter.sensors = gpu.sensors.clone();
            }
        }
    }
}

fn vendor_gpus() -> Vec<VendorGpu> {
    use std::os::windows::process::CommandExt;
    let Some(root) = std::env::var_os("SystemRoot") else {
        return vec![];
    };
    let exe = std::path::PathBuf::from(root).join(r"System32\nvidia-smi.exe");
    let query = |fields: &str| {
        std::process::Command::new(&exe)
            .creation_flags(0x08000000)
            .args([fields, "--format=csv,noheader,nounits"])
            .output()
            .ok()
            .filter(|o| o.status.success())
    };
    let Some(output) = query("--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw,fan.speed,clocks.gr,clocks.mem,clocks_event_reasons.hw_thermal_slowdown")
        .or_else(|| query("--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu")) else { return vec![]; };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let fields = line.split(',').map(str::trim).collect::<Vec<_>>();
            let [name, load, used, total, temperature, extra @ ..] = fields.as_slice() else {
                return None;
            };
            let mib = |value: &str| value.parse::<u64>().ok().map(|n| n.saturating_mul(1 << 20));
            Some(VendorGpu {
                sensors: NvidiaSensors {
                    watts: extra.first().and_then(|v| v.parse().ok()),
                    fan: extra.get(1).and_then(|v| v.parse().ok()),
                    graphics_mhz: extra.get(2).and_then(|v| v.parse().ok()),
                    memory_mhz: extra.get(3).and_then(|v| v.parse().ok()),
                    thermal_slowdown: match extra.get(4).copied() {
                        Some("Active") => Some(true),
                        Some("Not Active") => Some(false),
                        _ => None,
                    },
                },
                name: name.to_string(),
                load: load.parse().ok(),
                used: mib(used),
                total: mib(total),
                temperature: temperature.parse().ok(),
            })
        })
        .collect()
}
