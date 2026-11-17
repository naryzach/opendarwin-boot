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
    let mut ssdts: BTreeSet<String> = ["SSDT-EC.aml", "SSDT-USBX.aml"]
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

    // CPU analysis
    let mut is_amd = false;
    for cpu in &profile.cpu {
        let v = cpu.vendor.to_lowercase();
        if v.contains("amd") || cpu.name.to_lowercase().contains("ryzen") {
            is_amd = true;
            kexts.insert("AppleMCEReporterDisabler.kext".to_string());
            quirks.insert("AMD_Vanilla_Kernel_Patches".to_string());
            quirks.insert("SetupVirtualMap".to_string());
            if !cpu.has_avx512 {
                warnings.push(
                    "AMD Zen CPU without AVX-512 detected: OpenDarwinCPU.kext #UD AVX-512 emulator recommended for macOS Ventura+ workloads."
                        .to_string(),
                );
            }
        } else {
            ssdts.insert("SSDT-PLUG.aml".to_string());
            ssdts.insert("SSDT-AWAC.aml".to_string());
            quirks.insert("AppleXcpmCfgLock".to_string());
            quirks.insert("RebuildAppleMemoryMap".to_string());
            quirks.insert("SyncRuntimePermissions".to_string());
        }
    }

    // GPU analysis against gpu-catalog.json
    for gpu in &profile.gpus {
        let vid = gpu.vendor_id.to_lowercase();
        let did = gpu.device_id.to_lowercase();
        let pci_id = format!("{}:{}", vid, did);

        let mut matched = false;
        if let Some(cat) = &catalog {
            for arch in &cat.architectures {
                if arch.vendor_id.to_lowercase() == vid
                    && arch.device_ids.iter().any(|d| d.to_lowercase() == did)
                {
                    kexts.insert(arch.driver_kext.clone());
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
                kexts.insert("OpenDarwinNV.kext".to_string());
                gpu_bindings.push(GpuBindingPlan {
                    detected_name: gpu.name.clone(),
                    pci_id,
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
                    pci_id,
                    matched_family: "AMD / Intel Graphics".to_string(),
                    assigned_kext: "WhateverGreen.kext".to_string(),
                    gsp_firmware: None,
                    nak_isa: None,
                    support_tier: "opencore_supported".to_string(),
                });
            }
        }
    }

    // Peripheral scan (NIC / Audio / NVMe)
    for dev in &profile.pci_devices {
        let vid = dev.vendor_id.to_lowercase();
        let did = dev.device_id.to_lowercase();
        if vid == "0x8086" && (did == "0x15bc" || did == "0x15f3" || did == "0x15f2") {
            kexts.insert("IntelMausi.kext".to_string());
        } else if vid == "0x8086" && (did == "0xa370" || did == "0x2725") {
            kexts.insert("AirportItlwm.kext".to_string());
            kexts.insert("IntelBluetoothFirmware.kext".to_string());
        } else if vid == "0x8086" && did == "0xa348" {
            kexts.insert("AppleALC.kext".to_string());
        } else if vid == "0x10de" && did == "0x1aeb" {
            kexts.insert("AppleALC.kext".to_string());
        }
    }

    let recommended_smbios = if is_amd {
        "MacPro7,1".to_string()
    } else {
        "iMacPro1,1".to_string()
    };

    Ok(BuildPlan {
        target_macos: target_macos.to_string(),
        recommended_smbios,
        boot_args: "-v keepsyms=1 debug=0x14e serial=3 kext-dev-mode=1 amfi_get_out_of_my_way=1"
            .to_string(),
        csr_active_config_hex: "ef0f0000".to_string(),
        required_ssdt_patches: ssdts.into_iter().collect(),
        required_kexts: kexts.into_iter().collect(),
        opencore_quirks: quirks.into_iter().collect(),
        gpu_bindings,
        warnings_and_actions: warnings,
    })
}
