use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuInfo {
    pub name: String,
    pub vendor: String,
    pub cores: u32,
    pub logical_processors: u32,
    pub has_avx2: bool,
    pub has_avx512: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuDevice {
    pub name: String,
    pub vendor_id: String,
    pub device_id: String,
    pub subsystem_id: Option<String>,
    pub pnp_or_bdf: String,
    pub vram_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PciDevice {
    pub class_name: String,
    pub name: String,
    pub vendor_id: String,
    pub device_id: String,
    pub subsystem_id: Option<String>,
    pub location_or_bdf: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardInfo {
    pub manufacturer: String,
    pub product: String,
    pub bios_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub schema_version: String,
    pub hostname: String,
    pub os_host: String,
    pub arch: String,
    pub cpu: Vec<CpuInfo>,
    pub board: BoardInfo,
    pub gpus: Vec<GpuDevice>,
    pub pci_devices: Vec<PciDevice>,
    pub acpi_tables_detected: Vec<String>,
}

fn parse_pci_token(id_str: &str, prefix: &str, len: usize) -> Option<String> {
    let upper = id_str.to_uppercase();
    let idx = upper.find(prefix)?;
    let start = idx + prefix.len();
    if start + len <= upper.len() {
        Some(format!("0x{}", &upper[start..start + len].to_lowercase()))
    } else {
        None
    }
}

#[cfg(target_arch = "x86_64")]
fn detect_simd_flags() -> (bool, bool) {
    let avx2 = std::is_x86_feature_detected!("avx2");
    let avx512 = std::is_x86_feature_detected!("avx512f");
    (avx2, avx512)
}

#[cfg(not(target_arch = "x86_64"))]
fn detect_simd_flags() -> (bool, bool) {
    (false, false)
}

pub fn probe_host() -> Result<HardwareProfile> {
    let (has_avx2, has_avx512) = detect_simd_flags();
    let hostname = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "unknown-host".to_string());

    if cfg!(target_os = "windows") {
        probe_windows(hostname, has_avx2, has_avx512)
    } else {
        probe_linux(hostname, has_avx2, has_avx512)
    }
}

fn probe_windows(hostname: String, has_avx2: bool, has_avx512: bool) -> Result<HardwareProfile> {
    let ps_script = r#"
$ProgressPreference = 'SilentlyContinue'
$cpu = @(Get-CimInstance Win32_Processor | Select-Object Name,Manufacturer,NumberOfCores,NumberOfLogicalProcessors)
$board = Get-CimInstance Win32_BaseBoard | Select-Object Manufacturer,Product
$bios = Get-CimInstance Win32_BIOS | Select-Object SMBIOSBIOSVersion
$gpus = @(Get-CimInstance Win32_VideoController | Select-Object Name,PNPDeviceID,AdapterRAM)
$pci = @(Get-PnpDevice -PresentOnly | Where-Object { $_.InstanceId -like 'PCI\*' } | Select-Object Class,FriendlyName,InstanceId)
@{
    cpu = $cpu
    board = $board
    bios = $bios
    gpus = $gpus
    pci = $pci
} | ConvertTo-Json -Depth 4 -Compress
"#;

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", ps_script])
        .stdin(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output()?;

    let raw: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();

    let mut cpus = Vec::new();
    if let Some(arr) = raw.get("cpu").and_then(|v| v.as_array()) {
        for c in arr {
            cpus.push(CpuInfo {
                name: c.get("Name").and_then(|v| v.as_str()).unwrap_or("Unknown CPU").trim().to_string(),
                vendor: c.get("Manufacturer").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string(),
                cores: c.get("NumberOfCores").and_then(|v| v.as_u64()).unwrap_or(1) as u32,
                logical_processors: c.get("NumberOfLogicalProcessors").and_then(|v| v.as_u64()).unwrap_or(1) as u32,
                has_avx2,
                has_avx512,
            });
        }
    }

    let board = BoardInfo {
        manufacturer: raw.pointer("/board/Manufacturer").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string(),
        product: raw.pointer("/board/Product").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string(),
        bios_version: raw.pointer("/bios/SMBIOSBIOSVersion").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string(),
    };

    let mut gpus = Vec::new();
    if let Some(arr) = raw.get("gpus").and_then(|v| v.as_array()) {
        for g in arr {
            let pnp = g.get("PNPDeviceID").and_then(|v| v.as_str()).unwrap_or("");
            gpus.push(GpuDevice {
                name: g.get("Name").and_then(|v| v.as_str()).unwrap_or("Unknown GPU").to_string(),
                vendor_id: parse_pci_token(pnp, "VEN_", 4).unwrap_or_else(|| "0x0000".to_string()),
                device_id: parse_pci_token(pnp, "DEV_", 4).unwrap_or_else(|| "0x0000".to_string()),
                subsystem_id: parse_pci_token(pnp, "SUBSYS_", 8),
                pnp_or_bdf: pnp.to_string(),
                vram_bytes: g.get("AdapterRAM").and_then(|v| v.as_u64()),
            });
        }
    }

    let mut pci_devices = Vec::new();
    if let Some(arr) = raw.get("pci").and_then(|v| v.as_array()) {
        for d in arr {
            let inst = d.get("InstanceId").and_then(|v| v.as_str()).unwrap_or("");
            pci_devices.push(PciDevice {
                class_name: d.get("Class").and_then(|v| v.as_str()).unwrap_or("PCI").to_string(),
                name: d.get("FriendlyName").and_then(|v| v.as_str()).unwrap_or("PCI Device").to_string(),
                vendor_id: parse_pci_token(inst, "VEN_", 4).unwrap_or_else(|| "0x0000".to_string()),
                device_id: parse_pci_token(inst, "DEV_", 4).unwrap_or_else(|| "0x0000".to_string()),
                subsystem_id: parse_pci_token(inst, "SUBSYS_", 8),
                location_or_bdf: inst.to_string(),
            });
        }
    }

    let acpi_tables_detected = list_windows_acpi_tables();

    Ok(HardwareProfile {
        schema_version: "0.2.0".to_string(),
        hostname,
        os_host: "windows".to_string(),
        arch: std::env::consts::ARCH.to_string(),
        cpu: cpus,
        board,
        gpus,
        pci_devices,
        acpi_tables_detected,
    })
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn EnumSystemFirmwareTables(
        provider: u32,
        buffer: *mut u8,
        buffer_size: u32,
    ) -> u32;
    fn GetSystemFirmwareTable(
        provider: u32,
        table_id: u32,
        buffer: *mut u8,
        buffer_size: u32,
    ) -> u32;
}

const PROVIDER_ACPI: u32 = u32::from_be_bytes(*b"ACPI");
const PROVIDER_RSMB: u32 = u32::from_be_bytes(*b"RSMB");

#[cfg(target_os = "windows")]
fn list_windows_acpi_tables() -> Vec<String> {
    unsafe {
        let needed = EnumSystemFirmwareTables(PROVIDER_ACPI, std::ptr::null_mut(), 0);
        if needed == 0 || needed % 4 != 0 {
            return Vec::new();
        }
        let mut buf = vec![0u8; needed as usize];
        let written = EnumSystemFirmwareTables(PROVIDER_ACPI, buf.as_mut_ptr(), needed);
        if written != needed {
            return Vec::new();
        }
        let mut names: Vec<String> = buf
            .chunks_exact(4)
            .map(|c| String::from_utf8_lossy(c).trim().to_string())
            .collect();
        names.sort();
        names.dedup();
        names
    }
}

#[cfg(not(target_os = "windows"))]
fn list_windows_acpi_tables() -> Vec<String> {
    Vec::new()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirmwareDumpSummary {
    pub output_dir: String,
    pub files_written: Vec<String>,
    pub dsdt_detected_lpc_scope: Option<String>,
    pub dsdt_detected_ec_name: Option<String>,
}

/// Inspect raw DSDT AML bytes to heuristically identify the LPC bridge scope (e.g. "PCI0.LPCB")
/// and Embedded Controller device name (e.g. "H_EC" or "EC0").
pub fn analyze_dsdt_bytes(dsdt: &[u8]) -> (Option<String>, Option<String>) {
    let text_view = String::from_utf8_lossy(dsdt);
    let lpc = if text_view.contains("LPCB") {
        Some("PCI0.LPCB".to_string())
    } else if text_view.contains("SBRG") {
        Some("PCI0.SBRG".to_string())
    } else if text_view.contains("LPC0") {
        Some("PCI0.LPC0".to_string())
    } else {
        None
    };

    let ec = if text_view.contains("H_EC") {
        Some("H_EC".to_string())
    } else if text_view.contains("EC0_") {
        Some("EC0".to_string())
    } else if text_view.contains("ECDV") {
        Some("ECDV".to_string())
    } else {
        None
    };

    (lpc, ec)
}

pub fn dump_firmware_tables(out_dir: &Path) -> Result<FirmwareDumpSummary> {
    std::fs::create_dir_all(out_dir)?;
    let mut files_written = Vec::new();
    let mut dsdt_lpc = None;
    let mut dsdt_ec = None;

    #[cfg(target_os = "windows")]
    unsafe {
        let needed = EnumSystemFirmwareTables(PROVIDER_ACPI, std::ptr::null_mut(), 0);
        if needed > 0 && needed % 4 == 0 {
            let mut ids = vec![0u8; needed as usize];
            if EnumSystemFirmwareTables(PROVIDER_ACPI, ids.as_mut_ptr(), needed) == needed {
                let mut seen = std::collections::BTreeSet::new();
                let mut all_chunks: Vec<[u8; 4]> = ids
                    .chunks_exact(4)
                    .map(|c| [c[0], c[1], c[2], c[3]])
                    .collect();
                // Windows EnumSystemFirmwareTables lists XSDT entries; explicitly include DSDT as well
                all_chunks.push(*b"DSDT");
                for chunk in all_chunks {
                    let tid = u32::from_le_bytes(chunk);
                    if !seen.insert(tid) {
                        continue;
                    }
                    let sz = GetSystemFirmwareTable(PROVIDER_ACPI, tid, std::ptr::null_mut(), 0);
                    if sz > 0 {
                        let mut tbuf = vec![0u8; sz as usize];
                        if GetSystemFirmwareTable(PROVIDER_ACPI, tid, tbuf.as_mut_ptr(), sz) == sz {
                            let sig: String = chunk
                                .iter()
                                .map(|&b| if b.is_ascii_alphanumeric() { b as char } else { '_' })
                                .collect();
                            if sig == "DSDT" {
                                let (lpc, ec) = analyze_dsdt_bytes(&tbuf);
                                dsdt_lpc = lpc;
                                dsdt_ec = ec;
                            }
                            let fname = format!("{}.aml", sig);
                            std::fs::write(out_dir.join(&fname), &tbuf)?;
                            files_written.push(fname);
                        }
                    }
                }
            }
        }

        // Also dump raw SMBIOS (RSMB)
        let rsmb_sz = GetSystemFirmwareTable(PROVIDER_RSMB, 0, std::ptr::null_mut(), 0);
        if rsmb_sz > 0 {
            let mut sbuf = vec![0u8; rsmb_sz as usize];
            if GetSystemFirmwareTable(PROVIDER_RSMB, 0, sbuf.as_mut_ptr(), rsmb_sz) == rsmb_sz {
                std::fs::write(out_dir.join("SMBIOS.bin"), &sbuf)?;
                files_written.push("SMBIOS.bin".to_string());
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let acpi_dir = Path::new("/sys/firmware/acpi/tables");
        if let Ok(entries) = std::fs::read_dir(acpi_dir) {
            for e in entries.flatten() {
                if let Ok(bytes) = std::fs::read(e.path()) {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name == "DSDT" {
                        let (lpc, ec) = analyze_dsdt_bytes(&bytes);
                        dsdt_lpc = lpc;
                        dsdt_ec = ec;
                    }
                    let fname = format!("{}.aml", name);
                    std::fs::write(out_dir.join(&fname), &bytes)?;
                    files_written.push(fname);
                }
            }
        }
    }

    files_written.sort();
    Ok(FirmwareDumpSummary {
        output_dir: out_dir.display().to_string(),
        files_written,
        dsdt_detected_lpc_scope: dsdt_lpc,
        dsdt_detected_ec_name: dsdt_ec,
    })
}

fn read_trimmed(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn probe_linux(hostname: String, has_avx2: bool, has_avx512: bool) -> Result<HardwareProfile> {
    let mut model_name = "Unknown CPU".to_string();
    let mut vendor = "Unknown".to_string();
    let mut logical = 0u32;
    if let Ok(cpuinfo) = std::fs::read_to_string("/proc/cpuinfo") {
        for line in cpuinfo.lines() {
            if line.starts_with("processor") {
                logical += 1;
            } else if line.starts_with("model name") && model_name == "Unknown CPU" {
                if let Some((_, v)) = line.split_once(':') {
                    model_name = v.trim().to_string();
                }
            } else if line.starts_with("vendor_id") && vendor == "Unknown" {
                if let Some((_, v)) = line.split_once(':') {
                    vendor = v.trim().to_string();
                }
            }
        }
    }

    let mut pci_devices = Vec::new();
    let mut gpus = Vec::new();
    let pci_root = Path::new("/sys/bus/pci/devices");
    if pci_root.exists() {
        if let Ok(entries) = std::fs::read_dir(pci_root) {
            for entry in entries.flatten() {
                let p = entry.path();
                let bdf = entry.file_name().to_string_lossy().to_string();
                let ven = read_trimmed(&p.join("vendor")).unwrap_or_default();
                let dev = read_trimmed(&p.join("device")).unwrap_or_default();
                let cls = read_trimmed(&p.join("class")).unwrap_or_default();
                let sub_v = read_trimmed(&p.join("subsystem_vendor"));
                let sub_d = read_trimmed(&p.join("subsystem_device"));
                let subsys = match (sub_v, sub_d) {
                    (Some(sv), Some(sd)) => Some(format!("{}:{}", sv, sd)),
                    _ => None,
                };
                if cls.starts_with("0x03") {
                    gpus.push(GpuDevice {
                        name: format!("PCI Display Controller {}", bdf),
                        vendor_id: ven.clone(),
                        device_id: dev.clone(),
                        subsystem_id: subsys.clone(),
                        pnp_or_bdf: bdf.clone(),
                        vram_bytes: None,
                    });
                }
                pci_devices.push(PciDevice {
                    class_name: cls,
                    name: format!("PCI {}", bdf),
                    vendor_id: ven,
                    device_id: dev,
                    subsystem_id: subsys,
                    location_or_bdf: bdf,
                });
            }
        }
    }

    let dmi = Path::new("/sys/class/dmi/id");
    let board = BoardInfo {
        manufacturer: read_trimmed(&dmi.join("board_vendor")).unwrap_or_else(|| "Unknown".to_string()),
        product: read_trimmed(&dmi.join("board_name")).unwrap_or_else(|| "Unknown".to_string()),
        bios_version: read_trimmed(&dmi.join("bios_version")).unwrap_or_else(|| "Unknown".to_string()),
    };

    let mut acpi_tables = Vec::new();
    let acpi_dir = Path::new("/sys/firmware/acpi/tables");
    if let Ok(entries) = std::fs::read_dir(acpi_dir) {
        for e in entries.flatten() {
            acpi_tables.push(e.file_name().to_string_lossy().to_string());
        }
    }
    acpi_tables.sort();

    Ok(HardwareProfile {
        schema_version: "0.2.0".to_string(),
        hostname,
        os_host: "linux".to_string(),
        arch: std::env::consts::ARCH.to_string(),
        cpu: vec![CpuInfo {
            name: model_name,
            vendor,
            cores: logical / 2,
            logical_processors: logical.max(1),
            has_avx2,
            has_avx512,
        }],
        board,
        gpus,
        pci_devices,
        acpi_tables_detected: acpi_tables,
    })
}
