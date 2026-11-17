use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "odb-cli", version, about = "OpenDarwinBoot Universal Hardware Profiler & Build Planner")]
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
    /// Solve an OpenDarwinBoot BuildPlan from a live probe or existing HardwareProfile JSON
    Plan {
        #[arg(short, long, help = "Optional path to existing HardwareProfile.json (probes live host if omitted)")]
        profile: Option<PathBuf>,
        #[arg(short, long, default_value = "drivers/gpu-catalog.json")]
        catalog: PathBuf,
        #[arg(short, long, default_value = "monterey-12.7")]
        macos: String,
        #[arg(short, long)]
        output: Option<PathBuf>,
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
        Commands::Plan {
            profile,
            catalog,
            macos,
            output,
        } => {
            let prof = if let Some(p) = profile {
                let raw = std::fs::read_to_string(p)?;
                serde_json::from_str(&raw)?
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
    }
    Ok(())
}
