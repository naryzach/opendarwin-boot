use anyhow::Result;
use odb_probe::HardwareProfile;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuCatalog {
    pub schema_version: String,
    pub architectures: Vec<GpuArchEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuArchEntry {
    pub family: String,
    pub vendor_id: String,
    pub device_ids: Vec<String>,
    pub marketing_names: Vec<String>,
    pub gsp_firmware: Option<String>,
    pub nak_isa: Option<String>,
    pub driver_kext: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuBindingPlan {
    pub detected_name: String,
    pub pci_id: String,
    pub matched_family: String,
    pub assigned_kext: String,
    pub gsp_firmware: Option<String>,
    pub nak_isa: Option<String>,
    pub support_tier: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevicePropertyEntry {
    pub key: String,
    pub value_type: String, // "data" (base64) | "string" | "integer"
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevicePropertyBlock {
    pub pci_path: String,
    pub comment: String,
    pub properties: Vec<DevicePropertyEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BooterQuirksPlan {
    pub devirtualise_mmio: bool,
    pub enable_write_unprotector: bool,
    pub protect_uefi_services: bool,
    pub rebuild_apple_memory_map: bool,
    pub setup_virtual_map: bool,
    pub sync_runtime_permissions: bool,
}

impl Default for BooterQuirksPlan {
    fn default() -> Self {
        Self {
            devirtualise_mmio: false,
            enable_write_unprotector: true,
            protect_uefi_services: false,
            rebuild_apple_memory_map: false,
            setup_virtual_map: true,
            sync_runtime_permissions: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KernelQuirksPlan {
    pub apple_xcpm_cfg_lock: bool,
    pub disable_io_mapper: bool,
    pub panic_no_kext_dump: bool,
    pub power_timeout_kernel_panic: bool,
    pub xhci_port_limit: bool,
    pub force_aquantia_ethernet: bool,
    pub third_party_drives: bool,
}

impl Default for KernelQuirksPlan {
    fn default() -> Self {
        Self {
            apple_xcpm_cfg_lock: true,
            disable_io_mapper: true,
            panic_no_kext_dump: true,
            power_timeout_kernel_panic: true,
            xhci_port_limit: false,
            force_aquantia_ethernet: false,
            third_party_drives: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareDriverItem {
    pub category: String,
    pub device_name: String,
    pub pci_id: String,
    pub status: String, // "supported" | "quirk_needed" | "unsupported_disabled"
    pub assigned_driver: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbMappedPort {
    pub name: String,
    pub port_number: u32,
    pub usb_connector: u32, // 0 = USB2, 3 = USB3 Type-A, 9 = Type-C, 255 = Internal (Bluetooth/RGB/Hub)
    pub comment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildPlan {
    pub target_macos: String,
    pub recommended_smbios: String,
    pub boot_args: String,
    pub csr_active_config_hex: String,
    pub required_ssdt_patches: Vec<String>,
    pub required_kexts: Vec<String>,
    pub opencore_quirks: Vec<String>,
    pub gpu_bindings: Vec<GpuBindingPlan>,
    pub warnings_and_actions: Vec<String>,
    #[serde(default)]
    pub device_properties: Vec<DevicePropertyBlock>,
    #[serde(default)]
    pub booter_quirks: BooterQuirksPlan,
    #[serde(default)]
    pub kernel_quirks: KernelQuirksPlan,
    #[serde(default)]
    pub hardware_compatibility: Vec<HardwareDriverItem>,
    #[serde(default)]
    pub bios_checklist: Vec<String>,
    #[serde(default)]
    pub usb_port_map: Vec<UsbMappedPort>,
}

fn is_legacy_usb_macos(target_macos: &str) -> bool {
    let t = target_macos.to_lowercase();
    t.contains("catalina") || t.contains("10.15") || t.contains("mojave") || t.contains("10.14")
}

fn is_monterey_or_newer(target_macos: &str) -> bool {
    let t = target_macos.to_lowercase();
    !is_legacy_usb_macos(&t) && !t.contains("bigsur") && !t.contains("11.")
}

fn intel_cpu_generation(cpu_name: &str) -> Option<u32> {
    let up = cpu_name.to_uppercase();
    for marker in ["I9-", "I7-", "I5-", "I3-"] {
        if let Some(idx) = up.find(marker) {
            let digits: String = up[idx + marker.len()..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if digits.len() >= 5 {
                if let Ok(gen) = digits[..2].parse::<u32>() {
                    return Some(gen);
                }
            } else if digits.len() == 4 {
                if let Ok(gen) = digits[..1].parse::<u32>() {
                    return Some(gen);
                }
            }
        }
    }
    None
}

fn intel_cpu_has_igpu(cpu_name: &str) -> bool {
    let up = cpu_name.to_uppercase();
    // Desktop Intel CPUs ending in F or KF (e.g. i9-9900KF, i5-12400F) or Xeons lack iGPU
    if up.contains("XEON") {
        return false;
    }
    for token in up.split_whitespace() {
        if token.starts_with("I9-") || token.starts_with("I7-") || token.starts_with("I5-") || token.starts_with("I3-") {
            if token.ends_with('F') || token.ends_with("KF") || token.ends_with("KSF") {
                return false;
            }
            return true;
        }
    }
    false
}

fn windows_location_to_opencore_pci_path(pnp_or_bdf: &str) -> Option<String> {
    // Converts e.g. "PCIROOT(0)#PCI(0100)#PCI(0000)" -> "PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)"
    let loc_part = pnp_or_bdf
        .split('|')
        .map(|s| s.trim())
        .find(|s| s.to_uppercase().starts_with("PCIROOT("))?;
    let mut segs = Vec::new();
    for tok in loc_part.split('#') {
        let up = tok.trim().to_uppercase();
        if let Some(inner) = up.strip_prefix("PCIROOT(").and_then(|s| s.strip_suffix(')')) {
            let n = u32::from_str_radix(inner, 16).unwrap_or(0);
            segs.push(format!("PciRoot(0x{:x})", n));
        } else if let Some(inner) = up.strip_prefix("PCI(").and_then(|s| s.strip_suffix(')')) {
            if inner.len() == 4 {
                let dev = u32::from_str_radix(&inner[0..2], 16).unwrap_or(0);
                let func = u32::from_str_radix(&inner[2..4], 16).unwrap_or(0);
                segs.push(format!("Pci(0x{:x},0x{:x})", dev, func));
            }
        }
    }
    if segs.len() >= 2 {
        Some(segs.join("/"))
    } else {
        None
    }
}

pub fn solve_build_plan(
    profile: &HardwareProfile,
    catalog_path: Option<&Path>,
    target_macos: &str,
) -> Result<BuildPlan> {
    let catalog: Option<GpuCatalog> = catalog_path
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok());

    let mut kexts: BTreeSet<String> = ["Lilu.kext", "VirtualSMC.kext"]
        .into_iter()
        .map(String::from)
        .collect();
    let mut ssdts: BTreeSet<String> = ["SSDT-EC-USBX-DESKTOP.aml"]
        .into_iter()
        .map(String::from)
        .collect();
    let mut quirks: BTreeSet<String> = [
        "AvoidRuntimeDefrag",
        "DisableLinkeditJettison",
        "ProvideCurrentCpuInfo",
        "UEFI.APFS.GlobalConnect",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let mut warnings = Vec::new();
    let mut gpu_bindings = Vec::new();
    let mut device_properties: Vec<DevicePropertyBlock> = Vec::new();
    let mut hardware_compat = Vec::new();
    let mut bios_checklist = Vec::new();
    let mut extra_boot_args: Vec<String> = Vec::new();

    let mut booter_quirks = BooterQuirksPlan::default();
    let mut kernel_quirks = KernelQuirksPlan::default();

    let legacy_usb = is_legacy_usb_macos(target_macos);
    let monterey_plus = is_monterey_or_newer(target_macos);
    let board_upper = profile.board.product.to_uppercase();
    let board_mfg_upper = profile.board.manufacturer.to_uppercase();

    // Genuine Apple Mac fast-path (Apple Silicon or real Intel Mac — NOT an OpenCore/Clover non-Apple PC)
    let is_genuine_apple_mac = profile.os_host == "macos" && board_mfg_upper.contains("APPLE INC");
    if is_genuine_apple_mac {
        let is_apple_silicon = profile.arch == "aarch64"
            || profile.cpu.iter().any(|c| c.vendor.eq_ignore_ascii_case("Apple") || c.name.contains("Apple"));
        if is_apple_silicon {
            return Ok(BuildPlan {
                target_macos: target_macos.to_string(),
                recommended_smbios: profile.board.product.clone(),
                boot_args: String::new(),
                csr_active_config_hex: "00000000".to_string(),
                required_ssdt_patches: Vec::new(),
                required_kexts: Vec::new(),
                opencore_quirks: Vec::new(),
                gpu_bindings: Vec::new(),
                warnings_and_actions: vec![
                    format!(
                        "Genuine Apple Silicon Mac detected ({}): macOS boots natively via iBoot without OpenCore. Use Virtual Machines (HVF native speed) or Boot & EFI Builder / Mac Drives to build installers or repair external Intel/AMD PC macOS drives.",
                        profile.board.product
                    ),
                ],
                device_properties: Vec::new(),
                booter_quirks: BooterQuirksPlan::default(),
                kernel_quirks: KernelQuirksPlan::default(),
                hardware_compatibility: vec![HardwareDriverItem {
                    category: "Apple Mac Host".to_string(),
                    device_name: format!("{} ({})", profile.board.product, profile.cpu.first().map(|c| c.name.as_str()).unwrap_or("Apple Silicon")),
                    pci_id: "Apple Silicon".to_string(),
                    status: "supported".to_string(),
                    assigned_driver: "Native macOS + Hypervisor.framework (HVF)".to_string(),
                    notes: "Native Apple hardware — all drivers built in; supports creating bootable USBs, VMs, and repairing non-Apple OpenCore drives.".to_string(),
                }],
                bios_checklist: vec!["Apple Silicon Mac: No BIOS/UEFI changes needed.".to_string()],
                usb_port_map: Vec::new(),
            });
        } else {
            // Genuine Intel Mac: minimal OpenCore (Lilu + RestrictEvents) for extending macOS support on older Intel Macs
            return Ok(BuildPlan {
                target_macos: target_macos.to_string(),
                recommended_smbios: profile.board.product.clone(),
                boot_args: "-v keepsyms=1 -no_compat_check".to_string(),
                csr_active_config_hex: "03080000".to_string(),
                required_ssdt_patches: Vec::new(),
                required_kexts: vec!["Lilu.kext".to_string(), "RestrictEvents.kext".to_string()],
                opencore_quirks: vec!["AvoidRuntimeDefrag".to_string(), "UEFI.APFS.GlobalConnect".to_string()],
                gpu_bindings: Vec::new(),
                warnings_and_actions: vec![
                    format!(
                        "Genuine Intel Mac detected ({}): Apple hardware drivers & SMC are built-in. OpenDarwinBoot generates a minimal OpenCore overlay (Lilu + RestrictEvents, no Hackintosh SSDTs/VirtualSMC) to extend newer macOS versions or create bootable drives.",
                        profile.board.product
                    ),
                ],
                device_properties: Vec::new(),
                booter_quirks: BooterQuirksPlan::default(),
                kernel_quirks: KernelQuirksPlan {
                    apple_xcpm_cfg_lock: false,
                    disable_io_mapper: false,
                    panic_no_kext_dump: true,
                    power_timeout_kernel_panic: true,
                    xhci_port_limit: false,
                    force_aquantia_ethernet: false,
                    third_party_drives: false,
                },
                hardware_compatibility: vec![HardwareDriverItem {
                    category: "Genuine Intel Mac".to_string(),
                    device_name: format!("{} ({})", profile.board.product, profile.cpu.first().map(|c| c.name.as_str()).unwrap_or("Intel")),
                    pci_id: "Apple Intel Mac".to_string(),
                    status: "supported".to_string(),
                    assigned_driver: "Native Apple Drivers + Minimal OpenCore (Lilu + RestrictEvents)".to_string(),
                    notes: "No Hackintosh VirtualSMC or ACPI SSDTs needed on genuine Apple hardware.".to_string(),
                }],
                bios_checklist: vec!["Genuine Intel Mac: Hold Option (Alt) at startup to pick EFI Boot or macOS Installer.".to_string()],
                usb_port_map: Vec::new(),
            });
        }
    }

    // Detect Intel 300-series (Z390/H370/B360/H310) via PCI LPC/PMC controller or board name
    let is_intel_300_series = board_upper.contains("Z390")
        || board_upper.contains("Z370")
        || board_upper.contains("H370")
        || board_upper.contains("B360")
        || board_upper.contains("H310")
        || profile.pci_devices.iter().any(|d| {
            let v = d.vendor_id.to_lowercase();
            let id = d.device_id.to_lowercase();
            v == "0x8086" && (id.starts_with("0xa30") || id == "0xa324")
        });

    let is_intel_400_plus = board_upper.contains("Z490")
        || board_upper.contains("Z590")
        || board_upper.contains("Z690")
        || board_upper.contains("Z790")
        || board_upper.contains("B460")
        || board_upper.contains("B560")
        || board_upper.contains("B660")
        || board_upper.contains("B760");

    // CPU analysis
    let mut is_amd = false;
    let mut intel_gen: Option<u32> = None;
    let mut cpu_has_igpu = false;

    for cpu in &profile.cpu {
        let v = cpu.vendor.to_lowercase();
        if v.contains("amd") || cpu.name.to_lowercase().contains("ryzen") {
            is_amd = true;
            kexts.insert("AppleMCEReporterDisabler.kext".to_string());
            quirks.insert("AMD_Vanilla_Kernel_Patches".to_string());
            quirks.insert("SetupVirtualMap".to_string());
            booter_quirks.rebuild_apple_memory_map = true;
            booter_quirks.sync_runtime_permissions = true;
            booter_quirks.enable_write_unprotector = false;
            booter_quirks.setup_virtual_map = true;
            kernel_quirks.apple_xcpm_cfg_lock = false;
            hardware_compat.push(HardwareDriverItem {
                category: "CPU".to_string(),
                device_name: cpu.name.clone(),
                pci_id: "AMD x86_64".to_string(),
                status: "quirk_needed".to_string(),
                assigned_driver: "VirtualSMC.kext + AMD Vanilla Kernel Patches".to_string(),
                notes: "Requires AMD Vanilla OpenCore kernel patches and supported AMD GPU.".to_string(),
            });
            if !cpu.has_avx512 {
                warnings.push(
                    "AMD Zen CPU without AVX-512 detected: OpenDarwinCPU.kext #UD AVX-512 emulator recommended for macOS Ventura+ workloads."
                        .to_string(),
                );
            }
        } else {
            intel_gen = intel_cpu_generation(&cpu.name);
            cpu_has_igpu = intel_cpu_has_igpu(&cpu.name);
            kexts.insert("SMCProcessor.kext".to_string());
            kexts.insert("SMCSuperIO.kext".to_string());
            ssdts.insert("SSDT-PLUG-DRTNIA.aml".to_string());
            ssdts.insert("SSDT-AWAC.aml".to_string());
            quirks.insert("AppleXcpmCfgLock".to_string());
            kernel_quirks.apple_xcpm_cfg_lock = true;
            kernel_quirks.disable_io_mapper = true;

            if is_intel_300_series {
                // Z390 / 300-series: needs SSDT-PMC for native NVRAM + DevirtualiseMmio + ProtectUefiServices
                ssdts.insert("SSDT-PMC.aml".to_string());
                booter_quirks.devirtualise_mmio = true;
                booter_quirks.protect_uefi_services = true;
                booter_quirks.enable_write_unprotector = true;
                booter_quirks.rebuild_apple_memory_map = false;
                booter_quirks.sync_runtime_permissions = false;
                booter_quirks.setup_virtual_map = true;
                quirks.insert("DevirtualiseMmio".to_string());
                quirks.insert("ProtectUefiServices".to_string());
                quirks.insert("DisableIoMapper".to_string());
                hardware_compat.push(HardwareDriverItem {
                    category: "Chipset / NVRAM".to_string(),
                    device_name: format!("{} {}", profile.board.manufacturer, profile.board.product),
                    pci_id: "0x8086:0xa305 / 0xa324".to_string(),
                    status: "supported".to_string(),
                    assigned_driver: "SSDT-PMC.aml + SSDT-AWAC.aml + SSDT-EC-USBX-DESKTOP.aml".to_string(),
                    notes: "Intel 300-series (Z390) native NVRAM enabled via SSDT-PMC; DevirtualiseMmio & DisableIoMapper enabled.".to_string(),
                });
            } else if is_intel_400_plus || intel_gen.unwrap_or(0) >= 10 {
                booter_quirks.devirtualise_mmio = true;
                booter_quirks.protect_uefi_services = true;
                booter_quirks.enable_write_unprotector = false;
                booter_quirks.rebuild_apple_memory_map = true;
                booter_quirks.sync_runtime_permissions = true;
                quirks.insert("DevirtualiseMmio".to_string());
                quirks.insert("RebuildAppleMemoryMap".to_string());
                quirks.insert("SyncRuntimePermissions".to_string());
            }

            hardware_compat.push(HardwareDriverItem {
                category: "CPU".to_string(),
                device_name: cpu.name.clone(),
                pci_id: format!("Intel Gen {}", intel_gen.map(|g| g.to_string()).unwrap_or_else(|| "x86_64".to_string())),
                status: "supported".to_string(),
                assigned_driver: "VirtualSMC.kext + SMCProcessor.kext + SSDT-PLUG-DRTNIA.aml".to_string(),
                notes: "Native Intel XCPM power management supported across Catalina through Tahoe (x86_64).".to_string(),
            });
        }
    }

    // GPU analysis against gpu-catalog.json + iGPU fallback for unsupported NVIDIA GPUs
    let mut has_supported_amd_dgpu = false;
    let mut has_unsupported_nvidia = false;
    let mut has_visible_intel_igpu = false;

    for gpu in &profile.gpus {
        let vid = gpu.vendor_id.to_lowercase();
        let did = gpu.device_id.to_lowercase();
        let pci_id = format!("{}:{}", vid, did);

        if vid == "0x1002" {
            has_supported_amd_dgpu = true;
        } else if vid == "0x8086" {
            has_visible_intel_igpu = true;
        } else if vid == "0x10de" {
            has_unsupported_nvidia = true;
        }

        let mut matched = false;
        if let Some(cat) = &catalog {
            for arch in &cat.architectures {
                if arch.vendor_id.to_lowercase() == vid
                    && arch.device_ids.iter().any(|d| d.to_lowercase() == did)
                {
                    if arch.status == "active_primary_target" {
                        kexts.insert(arch.driver_kext.clone());
                    }
                    gpu_bindings.push(GpuBindingPlan {
                        detected_name: gpu.name.clone(),
                        pci_id: pci_id.clone(),
                        matched_family: arch.family.clone(),
                        assigned_kext: arch.driver_kext.clone(),
                        gsp_firmware: arch.gsp_firmware.clone(),
                        nak_isa: arch.nak_isa.clone(),
                        support_tier: arch.status.clone(),
                    });
                    matched = true;
                    break;
                }
            }
        }

        if !matched {
            if vid == "0x10de" {
                gpu_bindings.push(GpuBindingPlan {
                    detected_name: gpu.name.clone(),
                    pci_id: pci_id.clone(),
                    matched_family: "NVIDIA GSP / Generic".to_string(),
                    assigned_kext: "OpenDarwinNV.kext".to_string(),
                    gsp_firmware: Some("auto-detect".to_string()),
                    nak_isa: Some("SM_75+".to_string()),
                    support_tier: "experimental_open_gpu".to_string(),
                });
            } else if vid == "0x1002" || vid == "0x8086" {
                kexts.insert("WhateverGreen.kext".to_string());
                gpu_bindings.push(GpuBindingPlan {
                    detected_name: gpu.name.clone(),
                    pci_id: pci_id.clone(),
                    matched_family: "AMD / Intel Graphics".to_string(),
                    assigned_kext: "WhateverGreen.kext".to_string(),
                    gsp_firmware: None,
                    nak_isa: None,
                    support_tier: "opencore_supported".to_string(),
                });
            }
        }

        if vid == "0x10de" {
            hardware_compat.push(HardwareDriverItem {
                category: "Discrete GPU".to_string(),
                device_name: gpu.name.clone(),
                pci_id,
                status: "unsupported_disabled".to_string(),
                assigned_driver: "Disabled in macOS via -wegnoegpu (WhateverGreen.kext)".to_string(),
                notes: "No bare-metal macOS Metal driver for RTX Turing/Ampere/Ada/Blackwell yet; disabled cleanly on macOS boot so Intel UHD iGPU can drive macOS with full Metal acceleration.".to_string(),
            });
        } else if vid == "0x1002" {
            extra_boot_args.push("agdpmod=pikera".to_string());
            hardware_compat.push(HardwareDriverItem {
                category: "Discrete GPU".to_string(),
                device_name: gpu.name.clone(),
                pci_id,
                status: "supported".to_string(),
                assigned_driver: "WhateverGreen.kext + agdpmod=pikera".to_string(),
                notes: "Native macOS Metal acceleration via AMD Radeon driver.".to_string(),
            });
        } else if vid == "0x8086" {
            hardware_compat.push(HardwareDriverItem {
                category: "Integrated GPU".to_string(),
                device_name: gpu.name.clone(),
                pci_id,
                status: "supported".to_string(),
                assigned_driver: "WhateverGreen.kext".to_string(),
                notes: "Native Intel QuickSync & Metal acceleration.".to_string(),
            });
        }
    }

    // Configure Intel Coffee Lake / Comet Lake UHD 630 iGPU when present or available on CPU
    let use_intel_igpu_display = !is_amd && !has_supported_amd_dgpu && (has_visible_intel_igpu || cpu_has_igpu);
    if use_intel_igpu_display {
        kexts.insert("WhateverGreen.kext".to_string());
        if has_unsupported_nvidia {
            extra_boot_args.push("-wegnoegpu".to_string());
            // Unconditionally hide unsupported NVIDIA PCIe dGPUs (e.g. RTX 5070 Ti Blackwell whose PCI ID
            // post-dates WhateverGreen 1.6.9) at the IOKit PCI matching layer via DeviceProperties spoof!
            for gpu in &profile.gpus {
                if gpu.vendor_id.eq_ignore_ascii_case("0x10de") {
                    let pci_path = windows_location_to_opencore_pci_path(&gpu.pnp_or_bdf)
                        .unwrap_or_else(|| "PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)".to_string());
                    if !device_properties.iter().any(|b| b.pci_path == pci_path) {
                        device_properties.push(DevicePropertyBlock {
                            pci_path,
                            comment: format!("Disable unsupported {} in macOS (IOKit PCI spoof)", gpu.name),
                            properties: vec![
                                DevicePropertyEntry {
                                    key: "IOName".to_string(),
                                    value_type: "string".to_string(),
                                    value: "#display".to_string(),
                                },
                                DevicePropertyEntry {
                                    key: "class-code".to_string(),
                                    value_type: "data".to_string(),
                                    value: "/////w==".to_string(), // FFFFFFFF
                                },
                                DevicePropertyEntry {
                                    key: "disable-gpu".to_string(),
                                    value_type: "data".to_string(),
                                    value: "AQAAAA==".to_string(), // 01000000
                                },
                                DevicePropertyEntry {
                                    key: "name".to_string(),
                                    value_type: "string".to_string(),
                                    value: "#display".to_string(),
                                },
                            ],
                        });
                    }
                }
            }
            warnings.push(
                "Unsupported NVIDIA RTX GPU detected alongside an Intel CPU with UHD iGPU: disabled dGPU via both IOKit DeviceProperties spoof (class-code=FFFFFFFF, disable-gpu) and '-wegnoegpu' so macOS boots cleanly on Intel UHD Graphics."
                    .to_string(),
            );
        }
        if intel_gen == Some(8) || intel_gen == Some(9) || intel_gen == Some(10) {
            // Prevent black screen at gIOScreenLockState 3 on Coffee Lake / Comet Lake desktop HDMI:
            //   igfxonln=1         -> force online display status on HDMI/DP
            //   igfxagdc=0         -> disable AGDC black-screen probe on Z390/desktop HDMI
            //   agdpmod=vit9696    -> prevent iMac19,1/20,1 AGDP from black-screening motherboard outputs
            extra_boot_args.push("igfxonln=1".to_string());
            extra_boot_args.push("igfxagdc=0".to_string());
            extra_boot_args.push("agdpmod=vit9696".to_string());

            // 07009B3E (base64: BwCbPg==) = Coffee Lake / Comet Lake desktop display-out framebuffer
            // Stock 07009B3E uses BusIDs 05/04/06 with DisplayPort (00040000). On Gigabyte Z390 and
            // many desktop boards, rear HDMI is wired to DDI-B/C/D (BusID 01/02/04) and needs HDMI (00080000).
            let is_hdmi_only_board = board_mfg_upper.contains("GIGABYTE") && board_upper.contains("Z390");
            let mut igpu_props = vec![
                DevicePropertyEntry {
                    key: "AAPL,ig-platform-id".to_string(),
                    value_type: "data".to_string(),
                    value: "BwCbPg==".to_string(), // 07009B3E
                },
                DevicePropertyEntry {
                    key: "device-id".to_string(),
                    value_type: "data".to_string(),
                    value: "mz4AAA==".to_string(), // 9B3E0000 (UHD 630 Coffee Lake native match)
                },
                DevicePropertyEntry {
                    key: "framebuffer-patch-enable".to_string(),
                    value_type: "data".to_string(),
                    value: "AQAAAA==".to_string(),
                },
                DevicePropertyEntry {
                    key: "framebuffer-stolenmem".to_string(),
                    value_type: "data".to_string(),
                    value: "AAAwAQ==".to_string(), // 19 MB (00003001)
                },
                DevicePropertyEntry {
                    key: "framebuffer-fbmem".to_string(),
                    value_type: "data".to_string(),
                    value: "AACQAA==".to_string(), // 9 MB (00009000)
                },
                DevicePropertyEntry {
                    key: "framebuffer-unifiedmem".to_string(),
                    value_type: "data".to_string(),
                    value: "AAAAgA==".to_string(), // 2048 MB VRAM (00000080)
                },
                DevicePropertyEntry {
                    key: "enable-hdmi20".to_string(),
                    value_type: "data".to_string(),
                    value: "AQAAAA==".to_string(),
                },
            ];
            if is_hdmi_only_board {
                // Gigabyte Z390 AORUS PRO / ELITE / MASTER: cover DDI-B (01), DDI-C (02), and DDI-D (04)
                // all with pipe 0x12 (EgAAAA==) and HDMI connector type (00080000 = AAgAAA==).
                for (con, busid_b64) in [("con0", "AQAAAA=="), ("con1", "AgAAAA=="), ("con2", "BAAAAA==")] {
                    igpu_props.push(DevicePropertyEntry {
                        key: format!("framebuffer-{}-enable", con),
                        value_type: "data".to_string(),
                        value: "AQAAAA==".to_string(),
                    });
                    igpu_props.push(DevicePropertyEntry {
                        key: format!("framebuffer-{}-busid", con),
                        value_type: "data".to_string(),
                        value: busid_b64.to_string(),
                    });
                    igpu_props.push(DevicePropertyEntry {
                        key: format!("framebuffer-{}-pipe", con),
                        value_type: "data".to_string(),
                        value: "EgAAAA==".to_string(),
                    });
                    igpu_props.push(DevicePropertyEntry {
                        key: format!("framebuffer-{}-type", con),
                        value_type: "data".to_string(),
                        value: "AAgAAA==".to_string(),
                    });
                }
            } else {
                // Generic desktop Coffee Lake / Comet Lake: keep con0 as DP, patch con1 & con2 to HDMI
                for con in ["con1", "con2"] {
                    igpu_props.push(DevicePropertyEntry {
                        key: format!("framebuffer-{}-enable", con),
                        value_type: "data".to_string(),
                        value: "AQAAAA==".to_string(),
                    });
                    igpu_props.push(DevicePropertyEntry {
                        key: format!("framebuffer-{}-type", con),
                        value_type: "data".to_string(),
                        value: "AAgAAA==".to_string(),
                    });
                }
            }

            device_properties.push(DevicePropertyBlock {
                pci_path: "PciRoot(0x0)/Pci(0x2,0x0)".to_string(),
                comment: "Intel UHD 630 Desktop HDMI/DP Framebuffer (Coffee Lake / Comet Lake)".to_string(),
                properties: igpu_props,
            });
            if !has_visible_intel_igpu {
                hardware_compat.push(HardwareDriverItem {
                    category: "Integrated GPU".to_string(),
                    device_name: "Intel UHD Graphics 630 (built into CPU — enable in BIOS)".to_string(),
                    pci_id: "0x8086:0x3e98".to_string(),
                    status: "quirk_needed".to_string(),
                    assigned_driver: "WhateverGreen.kext + AAPL,ig-platform-id=07009B3E".to_string(),
                    notes: "Currently hidden in Windows because BIOS disables iGPU when dGPU is active. Set BIOS 'Internal Graphics = Enabled' + 'DVMT Pre-Allocated = 64M' for full macOS Metal acceleration.".to_string(),
                });
            }
        }
    }

    // Peripheral scan (Ethernet / Wi-Fi / BT / Audio / NVMe / SATA / USB)
    let mut has_nvme = false;
    let mut has_intel_wifi = false;
    let mut alcid: Option<u32> = None;

    for dev in &profile.pci_devices {
        let vid = dev.vendor_id.to_lowercase();
        let did = dev.device_id.to_lowercase();
        let name_lo = dev.name.to_lowercase();
        let pci_id = format!("{}:{}", vid, did);

        // Intel 1GbE (I217 / I218 / I219)
        if vid == "0x8086"
            && matches!(
                did.as_str(),
                "0x153a" | "0x153b" | "0x1559" | "0x155a" | "0x156f" | "0x1570"
                    | "0x15a0" | "0x15a1" | "0x15a2" | "0x15a3" | "0x15b7" | "0x15b8"
                    | "0x15b9" | "0x15bb" | "0x15bc" | "0x15bd" | "0x15be" | "0x15d6"
                    | "0x15d7" | "0x15d8" | "0x15df" | "0x15e3" | "0x0d4c" | "0x0d4d"
                    | "0x0d4e" | "0x0d4f" | "0x0d53" | "0x0d55" | "0x15fb" | "0x15fc"
                    | "0x1a1c" | "0x1a1d" | "0x1a1e" | "0x1a1f"
            )
        {
            kexts.insert("IntelMausi.kext".to_string());
            hardware_compat.push(HardwareDriverItem {
                category: "Ethernet".to_string(),
                device_name: dev.name.clone(),
                pci_id,
                status: "supported".to_string(),
                assigned_driver: "IntelMausi.kext".to_string(),
                notes: "Full 1 Gbps Intel Ethernet support across Catalina through Tahoe.".to_string(),
            });
        }
        // Intel 2.5GbE (I225-V / I226-V)
        else if vid == "0x8086"
            && matches!(
                did.as_str(),
                "0x15f2" | "0x15f3" | "0x125b" | "0x125c" | "0x125d" | "0x3100" | "0x5502"
            )
        {
            kexts.insert("AppleIGC.kext".to_string());
            hardware_compat.push(HardwareDriverItem {
                category: "Ethernet".to_string(),
                device_name: dev.name.clone(),
                pci_id,
                status: "supported".to_string(),
                assigned_driver: "AppleIGC.kext".to_string(),
                notes: "Intel 2.5GbE I225/I226 Ethernet driver.".to_string(),
            });
        }
        // Realtek 1GbE (RTL8111/8168)
        else if vid == "0x10ec" && (did == "0x8168" || did == "0x8161") {
            kexts.insert("RealtekRTL8111.kext".to_string());
            hardware_compat.push(HardwareDriverItem {
                category: "Ethernet".to_string(),
                device_name: dev.name.clone(),
                pci_id,
                status: "supported".to_string(),
                assigned_driver: "RealtekRTL8111.kext".to_string(),
                notes: "Realtek 1 Gbps Ethernet driver.".to_string(),
            });
        }
        // Realtek 2.5GbE / 5GbE (RTL8125/8126)
        else if vid == "0x10ec" && (did == "0x8125" || did == "0x8126" || did == "0x3000") {
            kexts.insert("LucyRTL8125Ethernet.kext".to_string());
            hardware_compat.push(HardwareDriverItem {
                category: "Ethernet".to_string(),
                device_name: dev.name.clone(),
                pci_id,
                status: "supported".to_string(),
                assigned_driver: "LucyRTL8125Ethernet.kext".to_string(),
                notes: "Realtek 2.5GbE Ethernet driver.".to_string(),
            });
        }
        // Aquantia 10GbE
        else if vid == "0x1d6a" {
            kernel_quirks.force_aquantia_ethernet = true;
            hardware_compat.push(HardwareDriverItem {
                category: "Ethernet".to_string(),
                device_name: dev.name.clone(),
                pci_id,
                status: "supported".to_string(),
                assigned_driver: "Native macOS + ForceAquantiaEthernet quirk".to_string(),
                notes: "Aquantia 10GbE enabled via OpenCore ForceAquantiaEthernet quirk.".to_string(),
            });
        }
        // Intel Wi-Fi & CNVi Bluetooth (AC-7260/8265/9260/9560, AX200/201/210/211, BE200)
        else if vid == "0x8086"
            && (matches!(
                did.as_str(),
                "0xa370" | "0x2526" | "0x2723" | "0x2725" | "0x272b" | "0x06f0"
                    | "0x43f0" | "0x51f0" | "0x51f1" | "0x54f0" | "0x7a70" | "0x7af0"
                    | "0x095a" | "0x24fb" | "0x24fd"
            ) || (dev.class_name == "Net" && (name_lo.contains("wi-fi") || name_lo.contains("wireless"))))
        {
            has_intel_wifi = true;
            // Bundle kernel-version-gated AirportItlwm + Bluetooth kexts so in-place macOS upgrades
            // (e.g. Catalina 10.15 -> Ventura 13) keep native Wi-Fi & Bluetooth working BOTH before
            // the upgrade (Catalina 19.x) AND after rebooting into the new OS (Ventura 22.x+)!
            let t_lo = target_macos.to_lowercase();
            let mut wifi_kexts: Vec<&str> = Vec::new();
            if t_lo.contains("catalina") || t_lo.contains("10.15") {
                // Always pre-bundle Ventura AirportItlwm alongside Catalina so an in-place
                // Catalina -> Ventura upgrade keeps Wi-Fi working even if the user didn't
                // manually switch the target OS dropdown before upgrading.
                wifi_kexts.push("AirportItlwm_Catalina.kext");
                wifi_kexts.push("AirportItlwm_Ventura.kext");
            } else if t_lo.contains("bigsur") || t_lo.contains("11") {
                wifi_kexts.push("AirportItlwm_Catalina.kext");
                wifi_kexts.push("AirportItlwm_BigSur.kext");
            } else if t_lo.contains("monterey") || t_lo.contains("12") {
                wifi_kexts.push("AirportItlwm_Catalina.kext");
                wifi_kexts.push("AirportItlwm_Monterey.kext");
            } else if t_lo.contains("ventura") || t_lo.contains("13") {
                wifi_kexts.push("AirportItlwm_Catalina.kext");
                wifi_kexts.push("AirportItlwm_Ventura.kext");
            } else if t_lo.contains("sonoma") || t_lo.contains("14") {
                wifi_kexts.push("AirportItlwm_Catalina.kext");
                wifi_kexts.push("AirportItlwm_Sonoma.kext");
            } else {
                wifi_kexts.push("itlwm.kext");
            }
            for wk in &wifi_kexts {
                kexts.insert((*wk).to_string());
            }
            // Kernel-gated Intel Bluetooth stack:
            //   IntelBluetoothFirmware.kext (all macOS)
            //   IntelBluetoothInjector.kext (MinKernel=19.0.0, MaxKernel=20.99.99 -> Catalina/Big Sur only)
            //   BlueToolFixup.kext + IntelBTPatcher.kext (MinKernel=21.0.0 -> Monterey/Ventura/Sonoma/Sequoia+)
            kexts.insert("IntelBluetoothFirmware.kext".to_string());
            kexts.insert("IntelBluetoothInjector.kext".to_string());
            kexts.insert("IntelBTPatcher.kext".to_string());
            kexts.insert("BlueToolFixup.kext".to_string());

            let supports_native_airport_itlwm = !wifi_kexts.contains(&"itlwm.kext");
            if profile.windows_fast_startup_enabled == Some(true) {
                warnings.push(
                    "Windows Fast Startup (HiberbootEnabled=1) is ENABLED — this locks Intel CNVi Wi-Fi radios (AC-9560/AX201/AX211) across reboots so macOS Wi-Fi stays stuck Off. Disable Fast Startup in Studio and perform one full PSU power-off (10s) before booting macOS."
                        .to_string(),
                );
                bios_checklist.push(
                    "Windows Power Options: Disable Fast Startup (HiberbootEnabled=0) + full cold shutdown (10s power drain) to prevent Intel CNVi Wi-Fi lock".to_string(),
                );
            }
            hardware_compat.push(HardwareDriverItem {
                category: "Wi-Fi & Bluetooth".to_string(),
                device_name: dev.name.clone(),
                pci_id,
                status: "supported".to_string(),
                assigned_driver: format!(
                    "{} + IntelBluetoothFirmware + Kernel-Gated BT (10.15–26)",
                    wifi_kexts.join(" + ")
                ),
                notes: if supports_native_airport_itlwm {
                    "Upgrade-safe dual-kernel native macOS Wi-Fi (AirportItlwm gated by Darwin MinKernel/MaxKernel) + Bluetooth — stays online before & after in-place macOS upgrades.".to_string()
                } else {
                    "Intel Wi-Fi via itlwm.kext (pair with HeliPort.app on Sequoia/Tahoe) + Intel Bluetooth.".to_string()
                },
            });
        }
        // Onboard Intel / AMD / NVIDIA HD Audio
        else if (vid == "0x8086"
            && (matches!(did.as_str(), "0xa348" | "0x06c8" | "0x43c8" | "0x7ad0" | "0xf0c8" | "0xa170" | "0xa2f0")
                || name_lo.contains("high definition audio")))
            || (vid == "0x1022" && matches!(did.as_str(), "0x1457" | "0x1487" | "0x15e3"))
            || (vid == "0x10de" && did == "0x1aeb")
        {
            kexts.insert("AppleALC.kext".to_string());
            let chosen_alcid = if board_mfg_upper.contains("GIGABYTE") && board_upper.contains("Z390") {
                11 // Realtek ALC1220-VB on Gigabyte Z390 AORUS PRO / MASTER / ULTRA
            } else {
                1
            };
            alcid = Some(chosen_alcid);
            hardware_compat.push(HardwareDriverItem {
                category: "Audio (Onboard)".to_string(),
                device_name: format!("{} ({})", dev.name, if chosen_alcid == 11 { "Realtek ALC1220-VB" } else { "HD Audio" }),
                pci_id,
                status: "supported".to_string(),
                assigned_driver: format!("AppleALC.kext (alcid={})", chosen_alcid),
                notes: format!("Native onboard audio with layout-id {} (if no sound, try alcid=1 or alcid=7).", chosen_alcid),
            });
        }
        // Discrete C-Media / ASUS Essence STX II PCIe sound card
        else if vid == "0x13f6" && did == "0x8788" {
            hardware_compat.push(HardwareDriverItem {
                category: "Audio (PCIe Card)".to_string(),
                device_name: dev.name.clone(),
                pci_id,
                status: "unsupported_disabled".to_string(),
                assigned_driver: "No macOS kext available (C-Media CMI8788)".to_string(),
                notes: "ASUS Essence STX II has no macOS driver; use onboard Realtek ALC1220-VB (AppleALC) or a USB DAC under macOS.".to_string(),
            });
        }
        // NVMe Controller
        else if dev.class_name == "SCSIAdapter" && name_lo.contains("nvm express") {
            has_nvme = true;
            kexts.insert("NVMeFix.kext".to_string());
            hardware_compat.push(HardwareDriverItem {
                category: "Storage (NVMe)".to_string(),
                device_name: dev.name.clone(),
                pci_id,
                status: "supported".to_string(),
                assigned_driver: "NVMeFix.kext".to_string(),
                notes: "Improves macOS NVMe power management & prevents sleep panics on non-Apple NVMe SSDs.".to_string(),
            });
        }
        // SATA AHCI
        else if dev.class_name == "HDC" && name_lo.contains("ahci") {
            hardware_compat.push(HardwareDriverItem {
                category: "Storage (SATA)".to_string(),
                device_name: dev.name.clone(),
                pci_id,
                status: "supported".to_string(),
                assigned_driver: "Native macOS AppleAHCIPort".to_string(),
                notes: "SATA macOS boot drives work natively without extra kexts.".to_string(),
            });
        }
    }

    // Universal USB port mapping (USBToolBox.kext + auto-generated UTBMap.kext strictly <= 15 ports):
    // Works across ALL macOS versions (Catalina 10.15 through Tahoe 26) and ALL SMBIOSes (including Macmini8,1)
    // without relying on broken XhciPortLimit patches or USBInjectAll SMBIOS tables!
    let mut usb_port_map: Vec<UsbMappedPort> = Vec::new();
    let mut used_port_nums: BTreeSet<u32> = BTreeSet::new();

    // Priority 1: Every actively connected root-hub USB port detected on this PC (keyboard/mouse hubs, dongles, Bluetooth!)
    for up in &profile.active_usb_ports {
        if usb_port_map.len() >= 15 || !used_port_nums.insert(up.port_number) {
            continue;
        }
        let pname = if up.port_number <= 14 {
            format!("HS{:02}", up.port_number)
        } else {
            format!("SS{:02}", up.port_number - 14)
        };
        usb_port_map.push(UsbMappedPort {
            name: pname,
            port_number: up.port_number,
            usb_connector: if up.is_internal { 255 } else { 3 },
            comment: format!("Active: {}", up.device_name),
        });
    }
    // Priority 2: Fill remaining slots up to macOS's 15-port hard limit with all HS01..HS14 ports
    // (guarantees every rear I/O, front panel, and internal hub USB port works on any desktop/laptop!)
    for p in 1..=14u32 {
        if usb_port_map.len() >= 15 {
            break;
        }
        if used_port_nums.insert(p) {
            usb_port_map.push(UsbMappedPort {
                name: format!("HS{:02}", p),
                port_number: p,
                usb_connector: 3,
                comment: format!("Standard USB 2.0/3.0 companion port {}", p),
            });
        }
    }
    // Priority 3: Fill 15th slot with primary SuperSpeed USB 3.0 port (port 17 on Intel 300-series, 15 otherwise)
    if usb_port_map.len() < 15 {
        let ss_port = if is_intel_300_series { 17 } else { 15 };
        if used_port_nums.insert(ss_port) {
            usb_port_map.push(UsbMappedPort {
                name: "SS01".to_string(),
                port_number: ss_port,
                usb_connector: 3,
                comment: "Primary USB 3.0 SuperSpeed port".to_string(),
            });
        }
    }
    usb_port_map.sort_by_key(|p| p.port_number);

    kexts.insert("USBToolBox.kext".to_string());
    kexts.insert("UTBMap.kext".to_string());
    // Always bundle RestrictEvents.kext so native macOS Software Update / OTA upgrades work seamlessly
    kexts.insert("RestrictEvents.kext".to_string());
    let _ = (legacy_usb, monterey_plus);
    kernel_quirks.xhci_port_limit = false;
    quirks.insert("ReleaseUsbOwnership".to_string());
    let active_usb_summary = if profile.active_usb_ports.is_empty() {
        "HS01–HS14 + SS01 (15 ports)".to_string()
    } else {
        let nums: Vec<String> = profile
            .active_usb_ports
            .iter()
            .map(|p| format!("P{} ({})", p.port_number, p.device_name))
            .collect();
        format!("Mapped {} ports including active: {}", usb_port_map.len(), nums.join(", "))
    };
    hardware_compat.push(HardwareDriverItem {
        category: "USB Controller & Peripherals".to_string(),
        device_name: "USB 3.x xHCI Host Controller (Keyboards, Mice, Dongles & BT)".to_string(),
        pci_id: "xHCI (15-port UTBMap)".to_string(),
        status: "supported".to_string(),
        assigned_driver: "USBToolBox.kext + Auto-Generated UTBMap.kext + ReleaseUsbOwnership=true".to_string(),
        notes: format!(
            "{} — SMBIOS-independent 15-port map works across Catalina 10.15 through Tahoe 26.",
            active_usb_summary
        ),
    });

    if let Some(id) = alcid {
        extra_boot_args.push(format!("alcid={}", id));
    }

    let recommended_smbios = if is_amd {
        "MacPro7,1".to_string()
    } else if use_intel_igpu_display {
        match intel_gen {
            Some(10) => "iMac20,1".to_string(),
            // Macmini8,1 is Apple's native Coffee Lake UHD-630-primary HDMI desktop (zero iMac eDP/AGDP black screen,
            // AND supported from macOS 10.14.1 Mojave all the way through macOS 15 Sequoia!)
            Some(8) | Some(9) => "Macmini8,1".to_string(),
            Some(7) => "iMac18,1".to_string(),
            _ => "Macmini8,1".to_string(),
        }
    } else {
        "iMacPro1,1".to_string()
    };

    // Motherboard BIOS checklist
    bios_checklist.push("Fast Boot: Disabled".to_string());
    bios_checklist.push("Secure Boot: Disabled (Other OS / Disabled)".to_string());
    bios_checklist.push("CSM Support (Legacy Boot): Disabled (pure UEFI)".to_string());
    bios_checklist.push("Above 4G Decoding: Enabled".to_string());
    bios_checklist.push("XHCI Hand-off: Enabled".to_string());
    bios_checklist.push("SATA Mode: AHCI".to_string());
    if !is_amd {
        bios_checklist.push("VT-d: Disabled (or kept Enabled safely via OpenCore DisableIoMapper=true)".to_string());
        bios_checklist.push("CFG Lock: Disabled if present (safe fallback via AppleXcpmCfgLock=true)".to_string());
    }
    if use_intel_igpu_display {
        bios_checklist.push("Internal Graphics (iGPU): Enabled; DVMT Pre-Allocated: 64M; Initial Display Output: IGFX (or connect monitor to motherboard HDMI/DP for macOS)".to_string());
    }
    if board_mfg_upper.contains("GIGABYTE") && is_intel_300_series {
        bios_checklist.push("Gigabyte Z390: Super IO / Serial Port: Disabled; Windows 8/10 Features: Other OS".to_string());
    }

    let _ = (has_nvme, has_intel_wifi);

    let mut boot_args_parts = vec![
        "-v".to_string(),
        "keepsyms=1".to_string(),
        "debug=0x100".to_string(),
    ];
    for arg in extra_boot_args {
        if !boot_args_parts.contains(&arg) {
            boot_args_parts.push(arg);
        }
    }
    if !legacy_usb && target_macos.to_lowercase().contains("tahoe") {
        boot_args_parts.push("-no_compat_check".to_string());
    }

    Ok(BuildPlan {
        target_macos: target_macos.to_string(),
        recommended_smbios,
        boot_args: boot_args_parts.join(" "),
        csr_active_config_hex: "ef0f0000".to_string(),
        required_ssdt_patches: ssdts.into_iter().collect(),
        required_kexts: kexts.into_iter().collect(),
        opencore_quirks: quirks.into_iter().collect(),
        gpu_bindings,
        warnings_and_actions: warnings,
        device_properties,
        booter_quirks,
        kernel_quirks,
        hardware_compatibility: hardware_compat,
        bios_checklist,
        usb_port_map,
    })
}
