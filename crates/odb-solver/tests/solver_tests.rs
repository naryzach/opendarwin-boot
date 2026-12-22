use odb_probe::{BoardInfo, CpuInfo, GpuDevice, HardwareProfile, PciDevice};
use odb_solver::compat::Verdict;
use odb_solver::{solve_build_plan, BuildPlan};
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
    assert!(plan.required_kexts.contains(&"AppleMCEReporterDisabler.kext".to_string()));
    assert!(plan.required_kexts.contains(&"AppleALC.kext".to_string()));
    assert_eq!(plan.gpu_bindings.len(), 1);
    assert!(plan.gpu_bindings[0].matched_family.contains("Turing"), "matched from the catalog");

    // An AMD processor can't start macOS without patches this tool doesn't add
    assert_eq!(plan.readiness.verdict, Verdict::Blocked);
    assert!(plan.readiness.blockers[0].contains("AMD Vanilla"));
}

fn gpu(name: &str, vendor: &str, device: &str, location: &str) -> GpuDevice {
    GpuDevice {
        name: name.to_string(),
        vendor_id: vendor.to_string(),
        device_id: device.to_string(),
        subsystem_id: None,
        pnp_or_bdf: location.to_string(),
        vram_bytes: None,
    }
}

fn intel_pc(cpu: &str, board: &str, gpus: Vec<GpuDevice>) -> HardwareProfile {
    HardwareProfile {
        schema_version: "0.2.0".to_string(),
        hostname: "test".to_string(),
        os_host: "windows".to_string(),
        arch: "x86_64".to_string(),
        cpu: vec![CpuInfo {
            name: cpu.to_string(),
            vendor: "GenuineIntel".to_string(),
            cores: 8,
            logical_processors: 16,
            has_avx2: true,
            has_avx512: false,
        }],
        board: BoardInfo {
            manufacturer: "Test".to_string(),
            product: board.to_string(),
            bios_version: "1.0".to_string(),
        },
        gpus,
        pci_devices: vec![
            PciDevice {
                class_name: "Net".to_string(),
                name: "Intel(R) Ethernet Connection (7) I219-V".to_string(),
                vendor_id: "0x8086".to_string(),
                device_id: "0x15bc".to_string(),
                subsystem_id: None,
                location_or_bdf: String::new(),
            },
            PciDevice {
                class_name: "MEDIA".to_string(),
                name: "High Definition Audio Controller".to_string(),
                vendor_id: "0x8086".to_string(),
                device_id: "0xa348".to_string(),
                subsystem_id: None,
                location_or_bdf: String::new(),
            },
        ],
        acpi_tables_detected: vec![],
        active_usb_ports: vec![],
        windows_fast_startup_enabled: None,
    }
}

fn solve(profile: &HardwareProfile, target: &str) -> BuildPlan {
    solve_build_plan(profile, None, target).unwrap()
}

const SLOT_1: &str = "PCIROOT(0)#PCI(0100)#PCI(0000)";

#[test]
fn twelfth_gen_with_an_rtx_card_is_not_promised_graphics() {
    // UHD 770 and RTX 3060: macOS has a driver for neither
    let pc = intel_pc(
        "12th Gen Intel(R) Core(TM) i7-12700",
        "Q670",
        vec![
            gpu("NVIDIA GeForce RTX 3060", "0x10de", "0x2504", SLOT_1),
            gpu("Intel(R) UHD Graphics 770", "0x8086", "0x4680", "PCIROOT(0)#PCI(0200)"),
        ],
    );
    let plan = solve(&pc, "sequoia-15");
    assert_eq!(plan.readiness.verdict, Verdict::NeedsAttention);
    assert!(plan.readiness.cautions.iter().any(|c| c.contains("No graphics acceleration")));
    assert!(plan.spoof_comet_lake_cpuid);
    // Nothing else can show a picture, so the card must stay on
    assert!(!plan.boot_args.contains("-wegnoegpu"), "{}", plan.boot_args);
    assert!(plan.device_properties.is_empty());
    let graphics: Vec<_> = plan.hardware_compatibility.iter().filter(|h| h.category.contains("GPU")).collect();
    assert_eq!(graphics.len(), 2);
    assert!(graphics.iter().all(|h| h.status == "unsupported"));
}

#[test]
fn ninth_gen_runs_on_built_in_graphics_with_the_rtx_card_off() {
    let pc = intel_pc(
        "Intel(R) Core(TM) i9-9900K CPU @ 3.60GHz",
        "Z390",
        vec![
            gpu("NVIDIA GeForce RTX 5070 Ti", "0x10de", "0x2c05", SLOT_1),
            gpu("Intel(R) UHD Graphics 630", "0x8086", "0x3e98", "PCIROOT(0)#PCI(0200)"),
        ],
    );
    let plan = solve(&pc, "ventura-13");
    assert_eq!(plan.readiness.verdict, Verdict::Ready, "{:?}", plan.readiness);
    assert_eq!(plan.recommended_smbios, "Macmini8,1");
    assert!(plan.boot_args.contains("-wegnoegpu"));
    assert!(plan.device_properties.iter().any(|b| b.pci_path == "PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)"));
    assert!(!plan.spoof_comet_lake_cpuid);
    assert!(plan.warnings_and_actions.iter().any(|w| w.contains("motherboard")), "{:?}", plan.warnings_and_actions);

    // The same PC on Tahoe loses onboard sound and Apple's support for that Mac model
    let tahoe = solve(&pc, "tahoe-26");
    assert_eq!(tahoe.readiness.verdict, Verdict::NeedsAttention);
    assert!(tahoe.boot_args.contains("-no_compat_check"));
    assert!(tahoe.readiness.cautions.iter().any(|c| c.contains("Macmini8,1")));
    assert!(tahoe.readiness.cautions.iter().any(|c| c.contains("sound")));
}

#[test]
fn hidden_built_in_graphics_need_a_bios_change() {
    let pc = intel_pc(
        "Intel(R) Core(TM) i9-9900K",
        "Z390",
        vec![gpu("NVIDIA GeForce RTX 5070 Ti", "0x10de", "0x2c05", SLOT_1)],
    );
    let plan = solve(&pc, "ventura-13");
    assert!(plan.readiness.cautions.iter().any(|c| c.contains("BIOS")));
}

#[test]
fn new_radeon_cards_are_not_called_supported() {
    let rx = |name, id| intel_pc("Intel(R) Core(TM) i9-9900KF", "Z390", vec![gpu(name, "0x1002", id, SLOT_1)]);

    let good = solve(&rx("Radeon RX 6800 XT", "0x73bf"), "sonoma-14");
    assert_eq!(good.readiness.verdict, Verdict::Ready, "{:?}", good.readiness);
    assert!(good.boot_args.contains("agdpmod=pikera"));

    let bad = solve(&rx("Radeon RX 7900 XTX", "0x744c"), "sonoma-14");
    assert!(bad.readiness.cautions.iter().any(|c| c.contains("RX 7900 XTX")));
    assert!(bad.hardware_compatibility.iter().any(|h| h.category == "Discrete GPU" && h.status == "unsupported"));
}

#[test]
fn system_integrity_protection_is_only_off_for_the_nvidia_driver() {
    let uhd = || gpu("Intel(R) UHD Graphics 630", "0x8086", "0x3e98", "PCIROOT(0)#PCI(0200)");
    let plain = solve(&intel_pc("Intel(R) Core(TM) i9-9900K", "Z390", vec![uhd()]), "ventura-13");
    assert_eq!(plain.csr_active_config_hex, "00000000");
    assert!(plain.warnings_and_actions.is_empty(), "{:?}", plain.warnings_and_actions);

    let rtx = gpu("NVIDIA GeForce RTX 5070 Ti", "0x10de", "0x2c05", SLOT_1);
    let nvidia = solve(&intel_pc("Intel(R) Core(TM) i9-9900K", "Z390", vec![rtx, uhd()]), "ventura-13");
    assert_eq!(nvidia.csr_active_config_hex, "ef0f0000");
    assert!(nvidia.warnings_and_actions.iter().any(|w| w.contains("System Integrity Protection")));
}

#[test]
fn macos_27_is_blocked_on_a_pc() {
    let pc = intel_pc(
        "Intel(R) Core(TM) i9-9900K",
        "Z390",
        vec![gpu("Intel(R) UHD Graphics 630", "0x8086", "0x3e98", "PCIROOT(0)#PCI(0200)")],
    );
    let plan = solve(&pc, "goldengate-27");
    assert_eq!(plan.readiness.verdict, Verdict::Blocked);
    assert!(plan.readiness.blockers[0].contains("Tahoe"));
}
