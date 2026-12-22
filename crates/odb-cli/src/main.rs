use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "odb-cli",
    version,
    about = "OpenDarwinBoot Universal Hardware Profiler, EFI Synthesizer, Disk Imager & Binary Lab"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Probe the current machine and emit a canonical HardwareProfile JSON
    Probe {
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Extract raw ACPI (DSDT/SSDT/FACP/APIC/MCFG) and SMBIOS firmware tables from the current host
    DumpFirmware {
        #[arg(short, long, default_value = "build/firmware_dump")]
        output_dir: PathBuf,
    },
    /// Solve an OpenDarwinBoot BuildPlan from a live probe or existing HardwareProfile JSON
    Plan {
        #[arg(short, long)]
        profile: Option<PathBuf>,
        #[arg(short, long, default_value = "drivers/gpu-catalog.json")]
        catalog: PathBuf,
        #[arg(short, long, default_value = "monterey-12.7")]
        macos: String,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Synthesize a complete OpenCore EFI folder (ACPI SSDTs, config.plist, OpenCore binaries & ocvalidate gate)
    Synth {
        #[arg(short, long)]
        profile: Option<PathBuf>,
        #[arg(short, long, default_value = "drivers/gpu-catalog.json")]
        catalog: PathBuf,
        #[arg(short, long, default_value = "monterey-12.7")]
        macos: String,
        #[arg(short, long, default_value = "build/efi_out")]
        output_dir: PathBuf,
        #[arg(long, help = "Optional OpenCore cache directory (e.g. build/cache) to download OpenCore 1.0.8 & run ocvalidate")]
        cache_dir: Option<PathBuf>,
    },
    /// List supported zero-Mac Apple Recovery Board-ID / MLB targets
    RecoveryCatalog,
    /// Download and SHA-256 verify macOS BaseSystem.dmg + chunklist directly from Apple CDN
    FetchRecovery {
        #[arg(short, long, default_value = "monterey")]
        macos: String,
        #[arg(short, long, default_value = "build/recovery")]
        output_dir: PathBuf,
    },
    /// Inspect an Apple XAR (.pkg) installer archive
    InspectPkg {
        path: PathBuf,
    },
    /// List physical disk drives, GPT partitions, and detected macOS (APFS/HFS+) targets
    ListDrives,
    /// Inspect a macOS-formatted (APFS/HFS+) or external drive read-only
    InspectDrive {
        #[arg(short, long)]
        device: String,
    },
    /// Browse directories on a macOS APFS volume or FAT32 EFI partition (physical drive or .img)
    BrowseDrive {
        #[arg(short, long)]
        device: String,
        #[arg(short, long, default_value_t = 2)]
        partition: u32,
        #[arg(short, long, default_value_t = 0)]
        volume: usize,
        #[arg(long, default_value = "/")]
        path: String,
    },
    /// Read a text/plist file preview from an APFS volume or FAT32 ESP
    ReadDriveFile {
        #[arg(short, long)]
        device: String,
        #[arg(short, long, default_value_t = 2)]
        partition: u32,
        #[arg(short, long, default_value_t = 0)]
        volume: usize,
        #[arg(long)]
        path: String,
    },
    /// Read-only diagnostic dump of all APFS volumes, /, /Users, and home directories on a drive or .img
    DiagnoseApfs {
        #[arg(short, long)]
        device: String,
        #[arg(short, long, default_value_t = 2)]
        partition: u32,
    },
    /// Inspect OpenCore config.plist, kexts, SSDTs, and drivers on a drive's EFI System Partition
    InspectEsp {
        #[arg(short, long)]
        device: String,
    },
    /// Non-destructively install or update OpenCore EFI on a non-system drive's EFI System Partition
    InstallEfi {
        #[arg(short, long)]
        device: String,
        #[arg(short, long, default_value = "build/efi_out")]
        efi_dir: PathBuf,
        /// Stop unless the drive has this fingerprint (see list-drives), in case drive numbers changed
        #[arg(long)]
        expect: Option<String>,
    },
    /// Create a full read-only backup of a drive's EFI System Partition (Clover, OpenCore, or Apple EFI)
    BackupEsp {
        #[arg(short, long)]
        device: String,
        #[arg(short, long, default_value = "build/backups")]
        backup_root: PathBuf,
    },
    /// Restore a saved EFI bootloader backup back onto a drive's EFI System Partition
    RestoreEsp {
        #[arg(short, long)]
        device: String,
        #[arg(short, long)]
        backup_dir: PathBuf,
        /// Stop unless the drive has this fingerprint (see list-drives), in case drive numbers changed
        #[arg(long)]
        expect: Option<String>,
    },
    /// List whole-disk snapshots saved by backup-macos
    ListSnapshots {
        #[arg(short, long, default_value = "build/backups")]
        backup_root: PathBuf,
    },
    /// Write a whole-disk snapshot back onto a non-system drive (ERASES ALL DATA on that drive)
    RestoreDisk {
        #[arg(short, long)]
        device: String,
        #[arg(short, long)]
        snapshot: PathBuf,
        /// Fingerprint of the drive to overwrite (see list-drives). Required, because this erases it
        #[arg(long)]
        expect: String,
        /// Don't read the drive back afterwards to check it
        #[arg(long, default_value_t = false)]
        skip_verify: bool,
    },
    /// Back up macOS user home data & configs (mode=user_data) or raw ESP/disk snapshot (mode=raw_esp|raw_disk)
    BackupMacos {
        #[arg(short, long)]
        device: String,
        #[arg(short, long, default_value = "user_data")]
        mode: String,
        #[arg(short, long, default_value = "build/backups")]
        backup_root: PathBuf,
    },
    /// Build a UEFI-bootable GPT + FAT32 raw disk image (.img) from synthesized EFI & optional recovery dir
    BuildImage {
        #[arg(short, long, default_value = "build/efi_out")]
        efi_dir: PathBuf,
        #[arg(short, long)]
        recovery_dir: Option<PathBuf>,
        #[arg(short, long, default_value = "build/opendarwin-boot.img")]
        output: PathBuf,
        #[arg(long, default_value_t = 256)]
        esp_mb: u64,
        #[arg(long, default_value_t = 800)]
        recovery_mb: u64,
    },
    /// Flash a raw boot image onto a verified removable USB (or explicitly confirmed macOS) physical drive
    FlashUsb {
        #[arg(short, long)]
        image: PathBuf,
        #[arg(short, long)]
        device: String,
        #[arg(long, default_value_t = false, help = "Explicitly allow raw flashing a non-USB non-system macOS drive (ERASES ALL DATA)")]
        allow_macos_drive: bool,
        /// Stop unless the drive has this fingerprint (see list-drives), in case drive numbers changed
        #[arg(long)]
        expect: Option<String>,
    },
    /// Inspect a Mach-O binary or Apple KernelCollection (.kc MH_FILESET)
    InspectMacho {
        path: PathBuf,
    },
    /// Ad-hoc SHA-256 sign or re-sign a thin 64-bit Mach-O binary offline
    SignMacho {
        input: PathBuf,
        output: PathBuf,
        #[arg(short, long, default_value = "org.opendarwinboot.signed")]
        identifier: String,
    },
    /// Unpack an Apple IM4P payload (e.g. macOS 27 kernelcache.release.vma2 or DeviceTree) and decompress LZFSE
    UnpackIm4p {
        input: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Probe host virtualization & KVM/WSL2/QEMU readiness for the OpenDarwinBoot VM branch
    VmProbe,
    /// Export a ready-to-boot VM launch bundle (wsl2-kvm-x86, proxmox-qemu, or qemu-arm64-macos27)
    VmExport {
        #[arg(long, default_value = "opendarwin-vm")]
        name: String,
        #[arg(long, default_value = "wsl2-kvm-x86")]
        backend: String,
        #[arg(long, default_value = "tahoe-26")]
        macos: String,
        #[arg(long, default_value_t = 6)]
        cores: u32,
        #[arg(long, default_value_t = 8192)]
        memory_mb: u32,
        #[arg(long, default_value_t = 96)]
        disk_gb: u32,
        #[arg(long)]
        efi_image: Option<String>,
        #[arg(long)]
        gpu_bdf: Option<String>,
        #[arg(short, long, default_value = "build/vm_export")]
        output_dir: PathBuf,
    },
    /// Remotely extract & analyze macOS 27 Golden Gate (VirtualMac2,1) kernelcache & DeviceTree via HTTP Range
    Macos27Analyze {
        #[arg(long, default_value = odb_vm::MACOS_27_DEFAULT_IPSW_URL)]
        ipsw_url: String,
        #[arg(short, long, default_value = "build/macos27_lab")]
        output_dir: PathBuf,
    },
    /// Inspect live status, ECID, SSH port, and serial console tail of a macOS 27 Golden Gate VM
    VmStatus {
        #[arg(long, default_value = "/opt/opendarwin-vmapple/vms/macos27-goldengate")]
        vm_dir: String,
        #[arg(long, default_value_t = 10022)]
        ssh_port: u16,
    },
    /// Diff two unpacked MH_FILESET kernelcaches (e.g. macOS 26.6.2 baseline vs macOS 27.2.1) for x86_64 porting
    X86DiffKc {
        #[arg(long)]
        baseline: PathBuf,
        #[arg(long)]
        target: PathBuf,
    },
    /// Ambrosia-x86 pre-flight: inspect kext slices, KPI imports, vtable bindings, and OpenCore Kernel.Add entry
    X86PreflightKext {
        #[arg(long)]
        kext: PathBuf,
        #[arg(long)]
        kernelcache: Option<PathBuf>,
    },
    /// Directly audit a macOS APFS disk image for x86_64 vs arm64e userspace slices & LC_BUILD_VERSION
    X86AuditDisk {
        #[arg(long)]
        image: PathBuf,
        #[arg(long, default_value_t = 2)]
        partition: u32,
    },
    /// Rewrite Mach-O LC_BUILD_VERSION (minos/sdk) and re-sign with SHA-256 ad-hoc CS_CodeDirectory
    X86RewriteBuildver {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value = "27.2.1")]
        minos: String,
        #[arg(long, default_value = "27.2.0")]
        sdk: String,
        #[arg(long, default_value = "org.opendarwinboot.compat27")]
        identifier: String,
    },
    /// Generate the xnu-27-x86 forward-port & DYLD_INTERPOSE compatibility kit
    X86GenerateKit {
        #[arg(short, long, default_value = "drivers/xnu-27-x86")]
        output_dir: PathBuf,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Commands::Probe { output } => {
            let prof = odb_probe::probe_host()?;
            let json = serde_json::to_string_pretty(&prof)?;
            if let Some(out) = output {
                std::fs::write(&out, format!("{}\n", json))?;
                println!("[✓] Wrote HardwareProfile to {}", out.display());
            } else {
                println!("{}", json);
            }
        }
        Commands::DumpFirmware { output_dir } => {
            let summary = odb_probe::dump_firmware_tables(&output_dir)?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Commands::Plan {
            profile,
            catalog,
            macos,
            output,
        } => {
            let prof = if let Some(p) = profile {
                serde_json::from_str(&std::fs::read_to_string(p)?)?
            } else {
                odb_probe::probe_host()?
            };
            let plan = odb_solver::solve_build_plan(&prof, Some(&catalog), &macos)?;
            let json = serde_json::to_string_pretty(&plan)?;
            if let Some(out) = output {
                std::fs::write(&out, format!("{}\n", json))?;
                println!("[✓] Wrote BuildPlan to {}", out.display());
            } else {
                println!("{}", json);
            }
        }
        Commands::Synth {
            profile,
            catalog,
            macos,
            output_dir,
            cache_dir,
        } => {
            let prof = if let Some(p) = profile {
                serde_json::from_str(&std::fs::read_to_string(p)?)?
            } else {
                odb_probe::probe_host()?
            };
            let fw_dir = output_dir.join("firmware_tables");
            if let Err(e) = odb_probe::dump_firmware_tables(&fw_dir) {
                eprintln!("[!] Couldn't save this computer's firmware tables: {:#}", e);
            }
            let plan = odb_solver::solve_build_plan(&prof, Some(&catalog), &macos)?;
            let summary = odb_synth::synthesize_efi_bundle(
                &plan,
                &output_dir,
                cache_dir.as_deref(),
                None,
            )?;
            for blocker in &plan.readiness.blockers {
                eprintln!("[!] macOS won't start: {}", blocker);
            }
            for part in &summary.missing {
                eprintln!("[!] Left out {}: {}", part.name, part.reason);
            }
            for note in plan.readiness.cautions.iter().chain(&plan.warnings_and_actions).chain(&summary.warnings) {
                eprintln!("[!] {}", note);
            }
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Commands::RecoveryCatalog => {
            println!("{}", serde_json::to_string_pretty(&odb_fetch::RECOVERY_CATALOG)?);
        }
        Commands::FetchRecovery { macos, output_dir } => {
            let summary = odb_fetch::fetch_and_verify_recovery(&macos, &output_dir)?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Commands::InspectPkg { path } => {
            let res = odb_fetch::inspect_xar_pkg(&path)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::ListDrives => {
            let drives = odb_flash::list_target_drives()?;
            println!("{}", serde_json::to_string_pretty(&drives)?);
        }
        Commands::InspectDrive { device } => {
            let res = odb_flash::inspect_macos_drive(&device)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::BrowseDrive {
            device,
            partition,
            volume,
            path,
        } => {
            let res = odb_flash::efi_manager::browse_drive_filesystem(&device, partition, volume, &path)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::ReadDriveFile {
            device,
            partition,
            volume,
            path,
        } => {
            let res = odb_flash::efi_manager::read_drive_file_preview(&device, partition, volume, &path)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::InspectEsp { device } => {
            let res = odb_flash::efi_manager::inspect_esp_filesystem(&device)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::DiagnoseApfs { device, partition } => {
            let res = odb_flash::diagnose_apfs_drive(&device, partition)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::InstallEfi { device, efi_dir, expect } => {
            let res = odb_flash::install_efi_to_esp(&device, &efi_dir, expect.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::BackupEsp { device, backup_root } => {
            let res = odb_flash::backup_esp_bootloader(&device, &backup_root)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::RestoreEsp { device, backup_dir, expect } => {
            let res = odb_flash::restore_esp_bootloader(&device, &backup_dir, expect.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::ListSnapshots { backup_root } => {
            let res = odb_flash::list_disk_snapshots(&backup_root)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::RestoreDisk {
            device,
            snapshot,
            expect,
            skip_verify,
        } => {
            if expect.trim().is_empty() {
                anyhow::bail!("--expect can't be empty. Copy the drive's fingerprint from list-drives.");
            }
            let res = odb_flash::restore_disk_snapshot(&device, &snapshot, Some(&expect), !skip_verify, |msg| {
                eprintln!("[restore] {}", msg);
            })?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::BackupMacos {
            device,
            mode,
            backup_root,
        } => {
            let res = odb_flash::backup_macos_drive(&device, &mode, &backup_root, |msg| {
                eprintln!("[backup] {}", msg);
            })?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::BuildImage {
            efi_dir,
            recovery_dir,
            output,
            esp_mb,
            recovery_mb,
        } => {
            let summary = odb_flash::build_bootable_gpt_image(
                &output,
                &efi_dir,
                recovery_dir.as_deref(),
                esp_mb,
                recovery_mb,
            )?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Commands::FlashUsb {
            image,
            device,
            allow_macos_drive,
            expect,
        } => {
            let summary = odb_flash::flash_image_to_drive(
                &image,
                &device,
                allow_macos_drive,
                expect.as_deref(),
                |phase, done, total| {
                    let pct = (done * 100).checked_div(total).unwrap_or(100);
                    eprintln!("[*] {:?} {}: {}% ({}/{})", phase, device, pct, done, total);
                },
            )?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Commands::InspectMacho { path } => {
            let res = odb_kc::inspect_macho_file(&path)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::SignMacho {
            input,
            output,
            identifier,
        } => {
            let raw = std::fs::read(&input)?;
            let (signed, summary) = odb_kc::sign_macho_adhoc_bytes(&raw, &identifier)?;
            std::fs::write(&output, &signed)?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Commands::UnpackIm4p { input, output } => {
            let summary = odb_kc::unpack_im4p_file(&input, output.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Commands::VmProbe => {
            let probe = odb_vm::probe_vm_runtime();
            println!("{}", serde_json::to_string_pretty(&probe)?);
        }
        Commands::VmExport {
            name,
            backend,
            macos,
            cores,
            memory_mb,
            disk_gb,
            efi_image,
            gpu_bdf,
            output_dir,
        } => {
            let req = odb_vm::VmExportRequest {
                vm_name: name,
                backend,
                target_macos: macos,
                cpu_cores: cores,
                memory_mb,
                disk_gb,
                efi_image_path: efi_image,
                gpu_bdf,
                output_dir: output_dir.display().to_string(),
            };
            let res = odb_vm::export_vm_bundle(&req, None)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::Macos27Analyze { ipsw_url, output_dir } => {
            let res = odb_vm::extract_and_analyze_macos27(&ipsw_url, &output_dir)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::VmStatus { vm_dir, ssh_port } => {
            let st = odb_vm::inspect_macos27_vm_status(&vm_dir, ssh_port);
            println!("{}", serde_json::to_string_pretty(&st)?);
        }
        Commands::X86DiffKc { baseline, target } => {
            let rep = odb_x86port::diff_kernelcaches(&baseline, &target)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        Commands::X86PreflightKext { kext, kernelcache } => {
            let rep = odb_x86port::preflight_kext_for_x86(&kext, kernelcache.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        Commands::X86AuditDisk { image, partition } => {
            let rep = odb_x86port::audit_macos_disk_architectures(&image, partition)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        Commands::X86RewriteBuildver {
            input,
            output,
            minos,
            sdk,
            identifier,
        } => {
            let rep = odb_x86port::rewrite_macho_build_version(
                &input,
                &output,
                &minos,
                &sdk,
                &identifier,
            )?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        Commands::X86GenerateKit { output_dir } => {
            let rep = odb_x86port::generate_x86_compat27_kit(&output_dir)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
    }
    Ok(())
}
