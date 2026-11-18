use odb_fetch::{DownloadSummary, MacRecoveryBoard, RECOVERY_CATALOG};
use odb_flash::{FlashSummary, ImageBuildSummary, TargetDriveInfo};
use odb_kc::{AdHocSignSummary, MachOInspectResult};
use odb_probe::{FirmwareDumpSummary, HardwareProfile};
use odb_solver::BuildPlan;
use odb_synth::SynthSummary;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter};

fn resolve_catalog_path(custom: Option<String>) -> Option<PathBuf> {
    if let Some(p) = custom {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    for candidate in [
        "drivers/gpu-catalog.json",
        "../../drivers/gpu-catalog.json",
        "../../../drivers/gpu-catalog.json",
    ] {
        let pb = PathBuf::from(candidate);
        if pb.exists() {
            return Some(pb);
        }
    }
    None
}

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
    let cat = resolve_catalog_path(catalog_path);
    odb_solver::solve_build_plan(&prof, cat.as_deref(), &target_macos).map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_synthesize_efi(
    target_macos: String,
    output_dir: String,
    lpc_scope: Option<String>,
    cache_dir: Option<String>,
) -> Result<SynthSummary, String> {
    let prof = odb_probe::probe_host().map_err(|e| e.to_string())?;
    let cat = resolve_catalog_path(None);
    let plan = odb_solver::solve_build_plan(&prof, cat.as_deref(), &target_macos)
        .map_err(|e| e.to_string())?;
    let cache_pb = cache_dir.map(PathBuf::from);
    odb_synth::synthesize_efi_bundle(
        &plan,
        lpc_scope.as_deref(),
        &PathBuf::from(output_dir),
        cache_pb.as_deref(),
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_recovery_catalog() -> Vec<MacRecoveryBoard> {
    RECOVERY_CATALOG.to_vec()
}

#[tauri::command]
fn cmd_fetch_recovery(
    app: AppHandle,
    os_slug: String,
    output_dir: String,
) -> Result<DownloadSummary, String> {
    let _ = app.emit("odb-status", format!("Fetching macOS {} recovery from Apple CDN...", os_slug));
    let res = odb_fetch::fetch_and_verify_recovery(&os_slug, &PathBuf::from(output_dir))
        .map_err(|e| e.to_string())?;
    let _ = app.emit("odb-status", format!("Verified {} SHA-256 chunks for {}", res.verified_chunks, res.os_slug));
    Ok(res)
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
    let rec = recovery_dir.filter(|s| !s.trim().is_empty()).map(PathBuf::from);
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
fn cmd_flash_usb(
    app: AppHandle,
    image_path: String,
    device_path: String,
) -> Result<FlashSummary, String> {
    odb_flash::flash_image_to_usb(&PathBuf::from(image_path), &device_path, |done, total| {
        let pct = if total > 0 { (done * 100) / total } else { 100 };
        let _ = app.emit("flash-progress", serde_json::json!({ "done": done, "total": total, "pct": pct }));
    })
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_inspect_macho(path: String) -> Result<MachOInspectResult, String> {
    odb_kc::inspect_macho_file(&PathBuf::from(path)).map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_sign_macho(
    input_path: String,
    output_path: String,
    identifier: String,
) -> Result<AdHocSignSummary, String> {
    let raw = std::fs::read(&input_path).map_err(|e| e.to_string())?;
    let (signed, summary) =
        odb_kc::sign_macho_adhoc_bytes(&raw, &identifier).map_err(|e| e.to_string())?;
    std::fs::write(&output_path, &signed).map_err(|e| e.to_string())?;
    Ok(summary)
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
            cmd_flash_usb,
            cmd_inspect_macho,
            cmd_sign_macho
        ])
        .run(tauri::generate_context!())
        .expect("error while running OpenDarwinBoot Studio");
}
