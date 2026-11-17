use odb_fetch::{DownloadSummary, MacRecoveryBoard, RECOVERY_CATALOG};
use odb_flash::{ImageBuildSummary, TargetDriveInfo};
use odb_kc::MachOInspectResult;
use odb_probe::{FirmwareDumpSummary, HardwareProfile};
use odb_solver::BuildPlan;
use odb_synth::SynthSummary;
use std::path::PathBuf;

#[tauri::command]
fn cmd_probe_host() -> Result<HardwareProfile, String> {
    odb_probe::probe_host().map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_dump_firmware(output_dir: String) -> Result<FirmwareDumpSummary, String> {
    odb_probe::dump_firmware_tables(&PathBuf::from(output_dir)).map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_solve_plan(target_macos: String, catalog_path: Option<String>) -> Result<BuildPlan, String> {
    let prof = odb_probe::probe_host().map_err(|e| e.to_string())?;
    let default_cat = PathBuf::from("../../drivers/gpu-catalog.json");
    let cat = catalog_path.map(PathBuf::from).unwrap_or(default_cat);
    odb_solver::solve_build_plan(&prof, Some(&cat), &target_macos).map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_synthesize_efi(
    target_macos: String,
    output_dir: String,
    lpc_scope: Option<String>,
) -> Result<SynthSummary, String> {
    let prof = odb_probe::probe_host().map_err(|e| e.to_string())?;
    let cat = PathBuf::from("../../drivers/gpu-catalog.json");
    let plan = odb_solver::solve_build_plan(&prof, Some(&cat), &target_macos)
        .map_err(|e| e.to_string())?;
    odb_synth::synthesize_efi_bundle(&plan, lpc_scope.as_deref(), &PathBuf::from(output_dir))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_recovery_catalog() -> Vec<MacRecoveryBoard> {
    RECOVERY_CATALOG.to_vec()
}

#[tauri::command]
fn cmd_fetch_recovery(os_slug: String, output_dir: String) -> Result<DownloadSummary, String> {
    odb_fetch::fetch_and_verify_recovery(&os_slug, &PathBuf::from(output_dir))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_list_drives() -> Result<Vec<TargetDriveInfo>, String> {
    odb_flash::list_target_drives().map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_build_image(
    efi_dir: String,
    recovery_dir: Option<String>,
    output_path: String,
    esp_mb: u64,
    recovery_mb: u64,
) -> Result<ImageBuildSummary, String> {
    let rec = recovery_dir.map(PathBuf::from);
    odb_flash::build_bootable_gpt_image(
        &PathBuf::from(output_path),
        &PathBuf::from(efi_dir),
        rec.as_deref(),
        esp_mb,
        recovery_mb,
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_inspect_macho(path: String) -> Result<MachOInspectResult, String> {
    odb_kc::inspect_macho_file(&PathBuf::from(path)).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            cmd_probe_host,
            cmd_dump_firmware,
            cmd_solve_plan,
            cmd_synthesize_efi,
            cmd_recovery_catalog,
            cmd_fetch_recovery,
            cmd_list_drives,
            cmd_build_image,
            cmd_inspect_macho
        ])
        .run(tauri::generate_context!())
        .expect("error while running OpenDarwinBoot Studio");
}
