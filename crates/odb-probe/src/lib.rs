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
pub struct UsbPortInfo {
    pub port_number: u32,
    pub device_name: String,
    pub device_class: String,
    pub is_internal: bool,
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
    #[serde(default)]
    pub active_usb_ports: Vec<UsbPortInfo>,
    #[serde(default)]
    pub windows_fast_startup_enabled: Option<bool>,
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
    } else if cfg!(target_os = "macos") {
        probe_macos(hostname, has_avx2, has_avx512)
    } else {
        probe_linux(hostname, has_avx2, has_avx512)
    }
}

fn run_cmd_stdout(program: &str, args: &[&str]) -> Option<String> {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn parse_ioreg_hex_id(line: &str) -> Option<String> {
    // Matches `"vendor-id" = <86800000>` (little-endian 4-byte hex in ioreg)
    let start = line.find('<')? + 1;
    let end = line[start..].find('>')? + start;
    let hex = line[start..end].trim();
    if hex.len() >= 4 {
        let b0 = &hex[0..2];
        let b1 = &hex[2..4];
        Some(format!("0x{}{}", b1.to_lowercase(), b0.to_lowercase()))
    } else {
        None
    }
}

fn probe_macos(hostname: String, has_avx2: bool, has_avx512: bool) -> Result<HardwareProfile> {
    let cpu_brand = run_cmd_stdout("sysctl", &["-n", "machdep.cpu.brand_string"])
        .unwrap_or_else(|| {
            if cfg!(target_arch = "aarch64") {
                "Apple Silicon".to_string()
            } else {
                "Intel x86_64 CPU".to_string()
            }
        });
    let cpu_vendor = run_cmd_stdout("sysctl", &["-n", "machdep.cpu.vendor"]).unwrap_or_else(|| {
        if cpu_brand.contains("Apple") || cfg!(target_arch = "aarch64") {
            "Apple".to_string()
        } else if cpu_brand.to_lowercase().contains("amd") {
            "AuthenticAMD".to_string()
        } else {
            "GenuineIntel".to_string()
        }
    });
    let cores = run_cmd_stdout("sysctl", &["-n", "hw.physicalcpu"])
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(4);
    let logical = run_cmd_stdout("sysctl", &["-n", "hw.logicalcpu"])
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(cores);
    let hw_model = run_cmd_stdout("sysctl", &["-n", "hw.model"]).unwrap_or_else(|| "Mac".to_string());

    // Detect if booted via OpenCore or Clover on non-Apple PC hardware
    let oc_ver = run_cmd_stdout(
        "nvram",
        &["4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102:opencore-version"],
    );
    let is_opencore_booted = oc_ver.as_deref().map(|s| !s.is_empty()).unwrap_or(false);
    let manufacturer = if is_opencore_booted {
        "OpenCore PC (Non-Apple Hardware running macOS)".to_string()
    } else {
        "Apple Inc.".to_string()
    };
    let bios_version = oc_ver
        .and_then(|s| s.split_whitespace().last().map(String::from))
        .unwrap_or_else(|| {
            run_cmd_stdout("sysctl", &["-n", "kern.osversion"]).unwrap_or_else(|| "Apple EFI".to_string())
        });

    let mut gpus = Vec::new();
    if let Some(sp_json) = run_cmd_stdout("system_profiler", &["SPDisplaysDataType", "-json"]) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&sp_json) {
            if let Some(arr) = val.get("SPDisplaysDataType").and_then(|v| v.as_array()) {
                for g in arr {
                    let name = g
                        .get("sppci_model")
                        .or_else(|| g.get("_name"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("macOS GPU")
                        .to_string();
                    let vid = g
                        .get("spdisplays_vendor-id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_lowercase())
                        .unwrap_or_else(|| {
                            if name.contains("Apple") {
                                "0x106b".to_string()
                            } else {
                                "0x0000".to_string()
                            }
                        });
                    let did = g
                        .get("spdisplays_device-id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_lowercase())
                        .unwrap_or_else(|| "0x0000".to_string());
                    gpus.push(GpuDevice {
                        name,
                        vendor_id: vid,
                        device_id: did,
                        subsystem_id: None,
                        pnp_or_bdf: "IOService:/AppleACPIPlatformExpert/PCI0".to_string(),
                        vram_bytes: None,
                    });
                }
            }
        }
    }

    // Parse IOPCIDevice vendor/device IDs from ioreg so non-Apple PCs booted in macOS get full PCI matching
    let mut pci_devices = Vec::new();
    if let Some(ioreg) = run_cmd_stdout("ioreg", &["-r", "-c", "IOPCIDevice", "-l"]) {
        let mut cur_name = String::new();
        let mut cur_vid: Option<String> = None;
        let mut cur_did: Option<String> = None;
        let flush = |name: &mut String, vid: &mut Option<String>, did: &mut Option<String>, out: &mut Vec<PciDevice>| {
            if let (Some(v), Some(d)) = (vid.take(), did.take()) {
                out.push(PciDevice {
                    class_name: "PCI".to_string(),
                    name: if name.is_empty() { format!("PCI {}:{}", v, d) } else { name.clone() },
                    vendor_id: v,
                    device_id: d,
                    subsystem_id: None,
                    location_or_bdf: "IOPCIDevice".to_string(),
                });
            }
            name.clear();
        };
        for line in ioreg.lines() {
            let t = line.trim();
            if t.starts_with("+-o ") {
                flush(&mut cur_name, &mut cur_vid, &mut cur_did, &mut pci_devices);
                cur_name = t
                    .trim_start_matches("+-o ")
                    .split('<')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
            } else if t.contains("\"vendor-id\"") {
                cur_vid = parse_ioreg_hex_id(t);
            } else if t.contains("\"device-id\"") {
                cur_did = parse_ioreg_hex_id(t);
            }
        }
        flush(&mut cur_name, &mut cur_vid, &mut cur_did, &mut pci_devices);
    }

    Ok(HardwareProfile {
        schema_version: "0.2.0".to_string(),
        hostname,
        os_host: "macos".to_string(),
        arch: std::env::consts::ARCH.to_string(),
        cpu: vec![CpuInfo {
            name: cpu_brand,
            vendor: cpu_vendor,
            cores,
            logical_processors: logical,
            has_avx2,
            has_avx512,
        }],
        board: BoardInfo {
            manufacturer,
            product: hw_model,
            bios_version,
        },
        gpus,
        pci_devices,
        acpi_tables_detected: Vec::new(),
        active_usb_ports: Vec::new(),
        windows_fast_startup_enabled: None,
    })
}

fn probe_windows(hostname: String, has_avx2: bool, has_avx512: bool) -> Result<HardwareProfile> {
    let ps_script = r#"
$ProgressPreference = 'SilentlyContinue'
$cpu = @(Get-CimInstance Win32_Processor | Select-Object Name,Manufacturer,NumberOfCores,NumberOfLogicalProcessors)
$board = Get-CimInstance Win32_BaseBoard | Select-Object Manufacturer,Product
$bios = Get-CimInstance Win32_BIOS | Select-Object SMBIOSBIOSVersion
$gpus = @(Get-CimInstance Win32_VideoController | ForEach-Object {
  $pnp = $_.PNPDeviceID
  $loc = $null
  if ($pnp) {
    try {
      $lp = (Get-PnpDeviceProperty -InstanceId $pnp -KeyName DEVPKEY_Device_LocationPaths -ErrorAction SilentlyContinue).Data
      $loc = ($lp | Where-Object { $_ -like 'PCIROOT(*' } | Select-Object -First 1)
    } catch {}
  }
  [PSCustomObject]@{
    Name = $_.Name
    PNPDeviceID = $pnp
    AdapterRAM = $_.AdapterRAM
    PciLocationPath = $loc
  }
})
$pci = @(Get-PnpDevice -PresentOnly | Where-Object { $_.InstanceId -like 'PCI\*' } | Select-Object Class,FriendlyName,InstanceId)
$usb = @(Get-PnpDevice -PresentOnly | Where-Object { $_.InstanceId -like 'USB\VID_*' } | ForEach-Object {
  $parent = (Get-PnpDeviceProperty -InstanceId $_.InstanceId -KeyName DEVPKEY_Device_Parent -ErrorAction SilentlyContinue).Data
  if ($parent -like 'USB\ROOT_HUB*') {
    $addr = (Get-PnpDeviceProperty -InstanceId $_.InstanceId -KeyName DEVPKEY_Device_Address -ErrorAction SilentlyContinue).Data
    if ($addr -and $addr -ge 1 -and $addr -le 30) {
      [PSCustomObject]@{
        Port = [int]$addr
        Class = $_.Class
        Name = $_.FriendlyName
      }
    }
  }
})
@{
    cpu = $cpu
    board = $board
    bios = $bios
    gpus = $gpus
    pci = $pci
    usb = $usb
} | ConvertTo-Json -Depth 5 -Compress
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
            let loc = g.get("PciLocationPath").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
            gpus.push(GpuDevice {
                name: g.get("Name").and_then(|v| v.as_str()).unwrap_or("Unknown GPU").to_string(),
                vendor_id: parse_pci_token(pnp, "VEN_", 4).unwrap_or_else(|| "0x0000".to_string()),
                device_id: parse_pci_token(pnp, "DEV_", 4).unwrap_or_else(|| "0x0000".to_string()),
                subsystem_id: parse_pci_token(pnp, "SUBSYS_", 8),
                pnp_or_bdf: loc.map(|l| format!("{} | {}", pnp, l)).unwrap_or_else(|| pnp.to_string()),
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

    let mut active_usb_ports = Vec::new();
    let mut seen_ports = std::collections::BTreeSet::new();
    if let Some(arr) = raw.get("usb").and_then(|v| v.as_array()) {
        for u in arr {
            let port = u.get("Port").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            if port == 0 || !seen_ports.insert(port) {
                continue;
            }
            let cls = u.get("Class").and_then(|v| v.as_str()).unwrap_or("USB").to_string();
            let name = u.get("Name").and_then(|v| v.as_str()).unwrap_or("USB Device").to_string();
            let lo = name.to_lowercase();
            let is_internal = cls.eq_ignore_ascii_case("Bluetooth")
                || lo.contains("bluetooth")
                || lo.contains("rgb")
                || lo.contains("aura")
                || lo.contains("ite device");
            active_usb_ports.push(UsbPortInfo {
                port_number: port,
                device_name: name,
                device_class: cls,
                is_internal,
            });
        }
    }
    active_usb_ports.sort_by_key(|p| p.port_number);

    let acpi_tables_detected = list_windows_acpi_tables();
    let windows_fast_startup_enabled = check_windows_fast_startup();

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
        active_usb_ports,
        windows_fast_startup_enabled,
    })
}

fn run_hidden_powershell(script: &str) -> Result<std::process::Output> {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    Ok(cmd.output()?)
}

/// Checks whether Windows Fast Startup (`HiberbootEnabled = 1`) is enabled in the registry.
/// Fast Startup leaves Intel CNVi Wi-Fi cards (AC-9560 / AX201 / AX211) in a Windows-locked
/// firmware/power state so macOS AirportItlwm shows Wi-Fi stuck Off after rebooting from Windows.
pub fn check_windows_fast_startup() -> Option<bool> {
    if !cfg!(target_os = "windows") {
        return None;
    }
    let out = run_hidden_powershell(
        "(Get-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Power' -Name HiberbootEnabled -ErrorAction SilentlyContinue).HiberbootEnabled",
    )
    .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    match s.as_str() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// Disables Windows Fast Startup (`HiberbootEnabled = 0`) so Intel Wi-Fi/BT hardware resets
/// cleanly when shutting down Windows to boot macOS. Requires Administrator privileges.
pub fn disable_windows_fast_startup() -> Result<String> {
    if !cfg!(target_os = "windows") {
        return Ok("Not applicable on non-Windows host.".to_string());
    }
    let out = run_hidden_powershell(
        "Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Power' -Name HiberbootEnabled -Value 0 -Type DWord -Force",
    )?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        anyhow::bail!(
            "Failed to disable Windows Fast Startup (run Studio as Administrator): {}",
            err
        );
    }
    Ok("Disabled Windows Fast Startup (HiberbootEnabled=0). Do one full power-off (unplug/PSU off for 10s) to clear the Intel Wi-Fi CNVi radio lock before booting macOS.".to_string())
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
        active_usb_ports: Vec::new(),
        windows_fast_startup_enabled: None,
    })
}
