use odb_probe::{BoardInfo, CpuInfo, GpuDevice, HardwareProfile, PciDevice};
use odb_solver::solve_build_plan;
use std::path::Path;

#[test]
fn test_pve_ryzen_1660ti_plan() {
    let profile = HardwareProfile {
        schema_version: "0.2.0".to_string(),
        hostname: "pve".to_string(),
        os_host: "linux".to_string(),
        arch: "x86_64".to_string(),
        cpu: vec![CpuInfo {
            name: "AMD Ryzen 5 5500".to_string(),
            vendor: "AuthenticAMD".to_string(),
            cores: 6,
            logical_processors: 12,
            has_avx2: true,
            has_avx512: false,
        }],
        board: BoardInfo {
            manufacturer: "MSI".to_string(),
            product: "B550".to_string(),
            bios_version: "1.0".to_string(),
        },
        gpus: vec![GpuDevice {
            name: "NVIDIA GeForce GTX 1660 Ti".to_string(),
            vendor_id: "0x10de".to_string(),
            device_id: "0x2182".to_string(),
            subsystem_id: Some("0x1462:0x3750".to_string()),
            pnp_or_bdf: "0000:01:00.0".to_string(),
            vram_bytes: Some(6 * 1024 * 1024 * 1024),
        }],
        pci_devices: vec![PciDevice {
            class_name: "0x040300".to_string(),
            name: "TU116 High Definition Audio Controller".to_string(),
            vendor_id: "0x10de".to_string(),
            device_id: "0x1aeb".to_string(),
            subsystem_id: Some("0x1462:0x3750".to_string()),
            location_or_bdf: "0000:01:00.1".to_string(),
        }],
        acpi_tables_detected: vec!["DSDT".to_string(), "SSDT".to_string()],
        active_usb_ports: vec![],
        windows_fast_startup_enabled: None,
    };

    let catalog = Path::new("../../drivers/gpu-catalog.json");
    let plan = solve_build_plan(&profile, Some(catalog), "monterey-12.7").unwrap();

    assert_eq!(plan.recommended_smbios, "MacPro7,1");
    assert!(plan.required_kexts.contains(&"NVDATuring.kext".to_string()));
    assert!(plan.required_kexts.contains(&"AppleMCEReporterDisabler.kext".to_string()));
    assert!(plan.required_kexts.contains(&"AppleALC.kext".to_string()));
    assert_eq!(plan.gpu_bindings.len(), 1);
    assert_eq!(plan.gpu_bindings[0].assigned_kext, "NVDATuring.kext");
    assert_eq!(plan.gpu_bindings[0].gsp_firmware.as_deref(), Some("gsp_tu116.bin"));
}
