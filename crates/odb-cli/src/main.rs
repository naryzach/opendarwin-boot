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
    /// List physical disk drives and mark removable USB flash targets safely
    ListDrives,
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
    /// Flash a raw boot image onto a verified removable USB physical drive
    FlashUsb {
        #[arg(short, long)]
        image: PathBuf,
        #[arg(short, long)]
        device: String,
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
            let fw_summary = odb_probe::dump_firmware_tables(&fw_dir).ok();
            let lpc_scope = fw_summary
                .as_ref()
                .and_then(|s| s.dsdt_detected_lpc_scope.as_deref());
            let plan = odb_solver::solve_build_plan(&prof, Some(&catalog), &macos)?;
            let summary = odb_synth::synthesize_efi_bundle(
                &plan,
                lpc_scope,
                &output_dir,
                cache_dir.as_deref(),
            )?;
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
        Commands::FlashUsb { image, device } => {
            let summary = odb_flash::flash_image_to_usb(&image, &device, |done, total| {
                let pct = if total > 0 { (done * 100) / total } else { 100 };
                eprintln!("[*] Flashing {}: {}% ({}/{})", device, pct, done, total);
            })?;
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
    }
    Ok(())
}
