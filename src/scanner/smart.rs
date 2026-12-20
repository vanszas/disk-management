use serde::{Deserialize, Serialize};
use std::{
    fs::OpenOptions,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
};
use windows_sys::Win32::System::IO::DeviceIoControl;

#[derive(Default, Serialize, Deserialize, Debug)]
pub struct Smart {
    pub warning: u32,
    pub temperature: Option<u64>,
    #[serde(default)]
    pub temperatures: Vec<(usize, u64)>,
    pub used: Option<u8>,
    pub spare: Option<u8>,
    pub threshold: Option<u8>,
    pub hours: Option<u64>,
    pub cycles: Option<u64>,
    pub unsafe_shutdowns: Option<u64>,
    pub media_errors: Option<u64>,
    pub read_tb: Option<f64>,
    pub written_tb: Option<f64>,
    pub attributes: Vec<(u8, u8, u64)>,
}

// STORAGE_PROPERTY_QUERY + STORAGE_PROTOCOL_SPECIFIC_DATA, SMART / health log 02h.
pub fn read(number: u32, bus: &str) -> Option<Smart> {
    let nvme = bus == "NVMe";
    if !nvme && !matches!(bus, "ATA" | "SATA" | "USB") {
        return None;
    }
    let disk = OpenOptions::new()
        .read(true)
        .access_mode(0)
        .share_mode(3)
        .open(format!(r"\\.\PhysicalDrive{number}"))
        .ok()?;
    let mut output = [0u8; 560];
    let mut count = 0;
    // IOCTL_STORAGE_QUERY_PROPERTY or IOCTL_STORAGE_PREDICT_FAILURE. No write access.
    for property in [49, 50] {
        let request = [property, 0, 3, 2, 2, 0, 40, 512, 0, 0, 0, 0u32];
        let ok = unsafe {
            DeviceIoControl(
                disk.as_raw_handle(),
                if nvme { 0x2d1400 } else { 0x2d1100 },
                if nvme {
                    request.as_ptr().cast()
                } else {
                    std::ptr::null()
                },
                if nvme { 48 } else { 0 },
                output.as_mut_ptr().cast(),
                output.len() as u32,
                &mut count,
                std::ptr::null_mut(),
            )
        };
        if !nvme {
            return (ok != 0 && count >= 516)
                .then(|| ata(&output[..516]))
                .flatten();
        }
        if ok != 0
            && count == 560
            && let Some(data) = parse_nvme(&output)
        {
            return Some(data);
        }
    }
    None
}

// Buffered SCSI_PASS_THROUGH. Windows requires a read/write handle even
// for SMART READ DATA. Never elevate here or issue a data-out command.
pub fn usb_health(number: u32, smart: &mut Option<Smart>) -> Result<(), String> {
    let file = std::fs::OpenOptions::new().read(true).write(true)
        .open(format!(r"\\.\PhysicalDrive{number}")).map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                "USB access denied. Use Check drives as administrator.".to_owned()
            } else { e.to_string() }
        })?;
    // SBC Solid State Media log: current cumulative values, parameter 0001h.
    let mut data = [0; 512];
    let log = scsi_in(&file, &[0x4d, 0, 0x51, 0, 0, 0, 0, 2, 0, 0], &mut data);
    if let Ok(n) = log.as_ref() && let Some(used) = scsi_wear(&data[..*n]) {
        smart.get_or_insert_with(Smart::default).used = Some(used);
        return Ok(());
    }
    let mut reason = log.err().unwrap_or_else(|| "no endurance parameter".into());
    if smart.is_none() {
        for cmd in [
            &[0x85,8,0x0e,0,0xd0,0,1,0,0,0,0x4f,0,0xc2,0,0xb0,0][..],
            &[0xa1,8,0x0e,0xd0,1,0,0x4f,0xc2,0,0xb0,0,0],
        ] {
            match scsi_in(&file, cmd, &mut data) {
                Ok(512) => {
                    let mut buf = [0;516];
                    buf[4..].copy_from_slice(&data);
                    *smart = ata(&buf);
                    if smart.is_some() { break; }
                    reason.push_str("; invalid SMART data");
                }
                Ok(_) => reason.push_str("; short SMART data"),
                Err(e) => reason.push_str(&format!("; {e}")),
            }
        }
    }
    Err(format!("USB: no verified wear reading ({reason})."))
}

fn scsi_wear(page: &[u8]) -> Option<u8> {
    if page.len() < 4 || page[0] & 0x7f != 0x11 || page[1] != 0 { return None; }
    let mut params = page.get(4..4 + usize::from(u16::from_be_bytes([page[2],page[3]])))?;
    while params.len() >= 4 {
        let end = 4 + params[3] as usize;
        let param = params.get(..end)?;
        if param[..2] == [0,1] && end == 8 { return Some(param[7]); }
        params = &params[end..];
    }
    None
}

fn scsi_in(file: &std::fs::File, cmd: &[u8], data: &mut [u8;512]) -> Result<usize, String> {
    #[repr(C)]
    struct Pass {
        length: u16, status: u8, path: u8, target: u8, lun: u8,
        cdb_len: u8, sense_len: u8, data_in: u8, size: u32, timeout: u32,
        offset: usize, sense_offset: u32, cdb: [u8;16],
    }
    #[repr(C)]
    struct Packet { pass: Pass, sense: [u8;32], data: [u8;512] }
    // All fields are integers and byte arrays.
    let mut packet: Packet = unsafe { std::mem::zeroed() };
    packet.pass.length = std::mem::size_of::<Pass>() as u16;
    packet.pass.cdb_len = cmd.len() as u8;
    packet.pass.sense_len = 32;
    packet.pass.data_in = 1;
    packet.pass.size = 512;
    packet.pass.timeout = 3;
    packet.pass.offset = std::mem::offset_of!(Packet, data);
    packet.pass.sense_offset = std::mem::offset_of!(Packet, sense) as u32;
    packet.pass.cdb[..cmd.len()].copy_from_slice(cmd);
    let ptr = std::ptr::addr_of_mut!(packet).cast();
    let size = std::mem::size_of::<Packet>() as u32;
    let mut count = 0;
    let ok = unsafe { DeviceIoControl(file.as_raw_handle(),0x4d004,ptr,size,ptr,size,&mut count,std::ptr::null_mut()) };
    if ok == 0 { return Err(format!("{:02X}: {}", cmd[0], std::io::Error::last_os_error())); }
    if packet.pass.status != 0 {
        return Err(format!("{:02X}: SCSI status {:02X}", cmd[0], packet.pass.status));
    }
    let n = packet.pass.size as usize;
    if n > data.len() || (count as usize) < std::mem::offset_of!(Packet, data) + n {
        return Err("invalid transfer length".into());
    }
    data[..n].copy_from_slice(&packet.data[..n]);
    Ok(n)
}

fn parse_nvme(buf: &[u8]) -> Option<Smart> {
    let d = buf.get(48..560)?;
    let word = |i| u32::from_le_bytes(buf[i..i + 4].try_into().unwrap());
    if word(0) != 48
        || word(4) != 48
        || word(8) != 3
        || word(12) != 2
        || word(24) != 40
        || word(28) != 512
        || d.iter().all(|&b| b == 0)
        || d[3] > 100
        || d[4] > 100
    {
        return None;
    }
    let counter = |i| u64::try_from(u128::from_le_bytes(d[i..i + 16].try_into().unwrap())).ok();
    let kelvin = u16::from_le_bytes([d[1], d[2]]);
    Some(Smart {
        warning: d[0].into(),
        temperatures: d[200..216].chunks_exact(2).enumerate().filter_map(|(index, bytes)| {
            let k = u16::from_le_bytes([bytes[0], bytes[1]]);
            (273..=473).contains(&k).then(|| (index + 1, u64::from(k - 273)))
        }).collect(),
        temperature: (273..=473)
            .contains(&kelvin)
            .then(|| u64::from(kelvin - 273)),
        used: Some(d[5]),
        spare: Some(d[3]),
        threshold: Some(d[4]),
        hours: counter(128),
        cycles: counter(112),
        unsafe_shutdowns: counter(144),
        media_errors: counter(160),
        read_tb: counter(32).map(|v| v as f64 * 512000.0 / 1e12),
        written_tb: counter(48).map(|v| v as f64 * 512000.0 / 1e12),
        attributes: vec![],
    })
}
fn ata(buf: &[u8]) -> Option<Smart> {
    let page = buf.get(4..516)?;
    let mut info = Smart {
        warning: u32::from_le_bytes(buf[..4].try_into().ok()?),
        ..Default::default()
    };
    if page.iter().copied().fold(0u8, u8::wrapping_add) == 0 && page[..2] != [0, 0] {
        for a in page[2..362]
            .chunks_exact(12)
            .filter(|a| a[0] != 0 && a[0] != 255)
        {
            let mut bytes = [0; 8];
            bytes[..6].copy_from_slice(&a[5..11]);
            let raw = u64::from_le_bytes(bytes);
            match a[0] {
                194 if (1..=125).contains(&bytes[0]) => info.temperature = Some(bytes[0].into()),
                9 if raw <= 1_000_000 => info.hours = Some(raw),
                12 if raw <= u32::MAX.into() => info.cycles = Some(raw),
                _ => {}
            }
            info.attributes
                .push((a[0], a[3], u64::from_le_bytes(bytes)));
        }
    }
    (info.warning != 0 || !info.attributes.is_empty()).then_some(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn usb_endurance_requires_a_valid_parameter() {
        let mut page = [0x11, 0, 0, 8, 0, 1, 0, 4, 0, 0, 0, 17];
        assert_eq!(scsi_wear(&page), Some(17));
        assert_eq!(scsi_wear(&page[..11]), None);
        page[11] = 0;
        assert_eq!(scsi_wear(&page), Some(0));
        page[5] = 2;
        assert_eq!(scsi_wear(&page), None);
        page[0] = 0;
        assert_eq!(scsi_wear(&page), None);
    }
    #[test]
    fn smart_pages() {
        let mut b = [0u8; 560];
        assert!(parse_nvme(&b).is_none());
        b[0] = 48;
        b[4] = 48;
        b[8] = 3;
        b[12] = 2;
        b[24] = 40;
        b[29] = 2;
        b[48..54].copy_from_slice(&[1, 44, 1, 99, 10, 110]);
        b[96..104].copy_from_slice(&1_953_125u64.to_le_bytes());
        b[250..252].copy_from_slice(&333u16.to_le_bytes());
        let x = parse_nvme(&b).unwrap();
        assert_eq!(x.temperatures, vec![(2,60)]);
        assert_eq!(x.temperature, Some(27));
        assert_eq!(x.written_tb, Some(1.0));
        assert_eq!(x.used, Some(110));
        assert_eq!(x.warning, 1);
        b[24] = 0;
        assert!(parse_nvme(&b).is_none());
        let mut a = [0; 516];
        a[4] = 1;
        a[6] = 197;
        a[9] = 50;
        a[11] = 2;
        a[515] = 6;
        assert_eq!(ata(&a).unwrap().attributes, vec![(197, 50, 2)]);
        a[11] = 3;
        assert!(ata(&a).is_none());
    }
    #[test]
    fn ata_readings() {
        let mut page = [0u8;516];
        page[4] = 1;
        for (i, (id, value)) in [(9,7467u16),(12,1490),(194,39)].into_iter().enumerate() {
            let start = 6 + 12*i;
            page[start] = id;
            page[start+5..start+7].copy_from_slice(&value.to_le_bytes());
        }
        page[515] = page.iter().copied().fold(0u8,u8::wrapping_sub);
        let data = ata(&page).unwrap();
        assert_eq!((data.hours,data.cycles,data.temperature,data.used),(Some(7467),Some(1490),Some(39),None));
    }
    #[test]
    #[ignore]
    fn local_nvme() {
        println!("{:?}", read(0, "NVMe").expect("no SMART on disk 0"));
    }
}
