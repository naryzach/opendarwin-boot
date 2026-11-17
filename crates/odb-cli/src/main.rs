use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "odb-cli",
    version,
    about = "OpenDarwinBoot Universal Hardware Profiler, EFI Synthesizer & Installer Engine"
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
    /// Synthesize a complete OpenCore EFI folder (ACPI SSDTs + config.plist) for the host or profile
    Synth {
        #[arg(short, long)]
        profile: Option<PathBuf>,
        #[arg(short, long, default_value = "drivers/gpu-catalog.json")]
        catalog: PathBuf,
        #[arg(short, long, default_value = "monterey-12.7")]
        macos: String,
        #[arg(short, long, default_value = "build/efi_out")]
        output_dir: PathBuf,
    },
    /// List supported zero-Mac Apple Recovery Board-ID / MLB targets
    RecoveryCatalog,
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
            let summary = odb_synth::synthesize_efi_bundle(&plan, lpc_scope, &output_dir)?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Commands::RecoveryCatalog => {
            println!("{}", serde_json::to_string_pretty(&odb_fetch::RECOVERY_CATALOG)?);
        }
    }
    Ok(())
}
