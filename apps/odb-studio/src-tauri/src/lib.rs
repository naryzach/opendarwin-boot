use odb_fetch::{DownloadSummary, MacRecoveryBoard, RECOVERY_CATALOG};
use odb_flash::{
    EspInstallSummary, FlashSummary, ImageBuildSummary, MacDriveInspectSummary, TargetDriveInfo,
};
use odb_kc::{AdHocSignSummary, Im4pUnpackSummary, MachOInspectResult};
use odb_probe::{FirmwareDumpSummary, HardwareProfile};
use odb_solver::BuildPlan;
use odb_synth::SynthSummary;
use odb_vm::{
    MacOS27ExtractSummary, MacOS27FirmwareCatalogEntry, MacOS27VmStatus, VmExportRequest,
    VmExportSummary, VmRuntimeProbe,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager};

const EMBEDDED_GPU_CATALOG: &str = include_str!("../../../../drivers/gpu-catalog.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub workspace_dir: String,
    pub efi_dir: String,
    pub cache_dir: String,
    pub recovery_dir: String,
    pub image_path: String,
    pub has_efi: bool,
    pub has_recovery: bool,
    pub has_image: bool,
    pub is_elevated: bool,
}

fn default_workspace_root(app: &AppHandle) -> PathBuf {
    let base = app
        .path()
        .app_local_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("OpenDarwinBoot"));
    let ws = base.join("workspace");
    let _ = std::fs::create_dir_all(&ws);
    ws
}

fn ensure_catalog_file(app: &AppHandle, custom: Option<String>) -> Option<PathBuf> {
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
    let cached = default_workspace_root(app).join("gpu-catalog.json");
    if !cached.exists() {
        let _ = std::fs::write(&cached, EMBEDDED_GPU_CATALOG);
    }
    if cached.exists() {
        Some(cached)
    } else {
        None
    }
}

fn check_is_elevated() -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("net")
            .args(["session"])
            .stdin(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var("USER").map(|u| u == "root").unwrap_or(false)
    }
}

fn resolve_ws_path(app: &AppHandle, custom: Option<String>, sub: &str) -> PathBuf {
    match custom.filter(|s| !s.trim().is_empty()) {
        Some(p) => PathBuf::from(p),
        None => default_workspace_root(app).join(sub),
    }
}

#[tauri::command]
async fn cmd_get_workspace_info(app: AppHandle) -> Result<WorkspaceInfo, String> {
    let ws = default_workspace_root(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let efi_dir = ws.join("studio_efi");
        let cache_dir = ws.join("cache");
        let recovery_dir = ws.join("studio_recovery");
        let image_path = ws.join("studio_opendarwin.img");
        let has_efi = efi_dir.join("EFI/OC/config.plist").exists();
        let has_recovery = recovery_dir.join("BaseSystem.dmg").exists()
            || recovery_dir.join("RecoveryImage.dmg").exists();
        let has_image = image_path.exists();
        let is_elevated = check_is_elevated();
        Ok(WorkspaceInfo {
            workspace_dir: ws.display().to_string(),
            efi_dir: efi_dir.display().to_string(),
            cache_dir: cache_dir.display().to_string(),
            recovery_dir: recovery_dir.display().to_string(),
            image_path: image_path.display().to_string(),
            has_efi,
            has_recovery,
            has_image,
            is_elevated,
        })
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
}

#[tauri::command]
async fn cmd_probe_host(app: AppHandle) -> Result<HardwareProfile, String> {
    let _ = app.emit("odb-status", "Probing host CPU, motherboard, GPUs, and PCIe tree...");
    let res = tauri::async_runtime::spawn_blocking(odb_probe::probe_host)
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(|e| e.to_string())?;
    let _ = app.emit(
        "odb-status",
        format!(
            "Hardware probe complete: {} ({} GPU(s) detected)",
            res.hostname,
            res.gpus.len()
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_dump_firmware(app: AppHandle, output_dir: Option<String>) -> Result<FirmwareDumpSummary, String> {
    let out = resolve_ws_path(&app, output_dir, "firmware_dump");
    let _ = app.emit("odb-status", format!("Dumping ACPI & SMBIOS tables to {}...", out.display()));
    tauri::async_runtime::spawn_blocking(move || odb_probe::dump_firmware_tables(&out))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn cmd_solve_plan(
    app: AppHandle,
    target_macos: String,
    catalog_path: Option<String>,
) -> Result<BuildPlan, String> {
    let cat = ensure_catalog_file(&app, catalog_path);
    let _ = app.emit("odb-status", format!("Solving OpenCore & driver plan for {}...", target_macos));
    let res = tauri::async_runtime::spawn_blocking(move || {
        let prof = odb_probe::probe_host()?;
        odb_solver::solve_build_plan(&prof, cat.as_deref(), &target_macos)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(|e| e.to_string())?;
    let _ = app.emit(
        "odb-status",
        format!("BuildPlan ready: SMBIOS {} ({} kexts)", res.recommended_smbios, res.required_kexts.len()),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_synthesize_efi(
    app: AppHandle,
    target_macos: String,
    output_dir: Option<String>,
    lpc_scope: Option<String>,
    bundle_opencore: Option<bool>,
    cache_dir: Option<String>,
) -> Result<SynthSummary, String> {
    let cat = ensure_catalog_file(&app, None);
    let out_pb = resolve_ws_path(&app, output_dir, "studio_efi");
    let want_oc = bundle_opencore.unwrap_or(true);
    let cache_pb = if want_oc {
        Some(resolve_ws_path(&app, cache_dir, "cache"))
    } else {
        None
    };

    let _ = app.emit(
        "odb-status",
        format!(
            "Synthesizing OpenCore EFI for {} into {} (bundle OpenCore={})...",
            target_macos,
            out_pb.display(),
            want_oc
        ),
    );

    let app_clone = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let prof = odb_probe::probe_host()?;
        let fw_dir = out_pb.join("firmware_tables");
        let detected_lpc = odb_probe::dump_firmware_tables(&fw_dir)
            .ok()
            .and_then(|s| s.dsdt_detected_lpc_scope);
        let scope = lpc_scope.or(detected_lpc);
        let plan = odb_solver::solve_build_plan(&prof, cat.as_deref(), &target_macos)?;
        if cache_pb.is_some() {
            let _ = app_clone.emit("odb-status", "Ensuring OpenCore 1.0.8 binaries & running ocvalidate...");
        }
        odb_synth::synthesize_efi_bundle(&plan, scope.as_deref(), &out_pb, cache_pb.as_deref())
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(|e| e.to_string())?;

    let _ = app.emit(
        "odb-status",
        format!(
            "EFI synthesized at {} (ocvalidate={:?})",
            res.efi_root, res.ocvalidate_passed
        ),
    );
    Ok(res)
}

#[tauri::command]
fn cmd_recovery_catalog() -> Vec<MacRecoveryBoard> {
    RECOVERY_CATALOG.to_vec()
}

#[tauri::command]
async fn cmd_fetch_recovery(
    app: AppHandle,
    os_slug: String,
    output_dir: Option<String>,
) -> Result<DownloadSummary, String> {
    let out_pb = resolve_ws_path(&app, output_dir, "studio_recovery");
    let _ = app.emit(
        "odb-status",
        format!(
            "Downloading & SHA-256 verifying macOS {} recovery into {}...",
            os_slug,
            out_pb.display()
        ),
    );
    let slug_clone = os_slug.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        odb_fetch::fetch_and_verify_recovery(&slug_clone, &out_pb)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(|e| e.to_string())?;
    let _ = app.emit(
        "odb-status",
        format!("Verified {} SHA-256 chunks for {}", res.verified_chunks, res.os_slug),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_list_drives(app: AppHandle) -> Result<Vec<TargetDriveInfo>, String> {
    let _ = app.emit("odb-status", "Scanning physical disks, GPT partitions & macOS volumes...");
    let res = tauri::async_runtime::spawn_blocking(odb_flash::list_target_drives)
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(|e| e.to_string())?;
    let mac_count = res.iter().filter(|d| d.has_macos_partitions).count();
    let _ = app.emit(
        "odb-status",
        format!("Detected {} physical disk(s) ({} with macOS APFS/HFS+ partitions)", res.len(), mac_count),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_inspect_macos_drive(
    app: AppHandle,
    device_path: String,
) -> Result<MacDriveInspectSummary, String> {
    let _ = app.emit("odb-status", format!("Inspecting {} (read-only)...", device_path));
    let dev = device_path.clone();
    let res = tauri::async_runtime::spawn_blocking(move || odb_flash::inspect_macos_drive(&dev))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(|e| e.to_string())?;
    let _ = app.emit("odb-status", format!("Inspection complete for {}", device_path));
    Ok(res)
}

#[tauri::command]
async fn cmd_install_efi_to_esp(
    app: AppHandle,
    device_path: String,
    efi_dir: Option<String>,
) -> Result<EspInstallSummary, String> {
    let efi_pb = resolve_ws_path(&app, efi_dir, "studio_efi");
    let _ = app.emit(
        "odb-status",
        format!(
            "Installing OpenCore EFI onto ESP of {} (backing up existing EFI, preserving APFS)...",
            device_path
        ),
    );
    let dev = device_path.clone();
    let res = tauri::async_runtime::spawn_blocking(move || odb_flash::install_efi_to_esp(&dev, &efi_pb))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(|e| e.to_string())?;
    let _ = app.emit(
        "odb-status",
        format!(
            "Installed {} EFI files onto {} Partition {}",
            res.files_copied, res.device_path, res.esp_partition_number
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_build_image(
    app: AppHandle,
    efi_dir: Option<String>,
    recovery_dir: Option<String>,
    output_path: Option<String>,
    esp_mb: u64,
    recovery_mb: u64,
) -> Result<ImageBuildSummary, String> {
    let efi_pb = resolve_ws_path(&app, efi_dir, "studio_efi");
    let default_rec = default_workspace_root(&app).join("studio_recovery");
    let rec_pb = match recovery_dir.filter(|s| !s.trim().is_empty()) {
        Some(p) => Some(PathBuf::from(p)),
        None if default_rec.join("BaseSystem.dmg").exists()
            || default_rec.join("RecoveryImage.dmg").exists() =>
        {
            Some(default_rec)
        }
        None => None,
    };
    let out_pb = resolve_ws_path(&app, output_path, "studio_opendarwin.img");
    let _ = app.emit(
        "odb-status",
        format!("Building UEFI GPT/FAT32 boot disk image at {}...", out_pb.display()),
    );
    let res = tauri::async_runtime::spawn_blocking(move || {
        odb_flash::build_bootable_gpt_image(
            &out_pb,
            &efi_pb,
            rec_pb.as_deref(),
            esp_mb,
            recovery_mb,
        )
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(|e| e.to_string())?;
    let _ = app.emit(
        "odb-status",
        format!(
            "Built boot image {} ({} files copied)",
            res.image_path, res.files_copied
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_flash_usb(
    app: AppHandle,
    image_path: Option<String>,
    device_path: String,
    allow_macos_drive: Option<bool>,
) -> Result<FlashSummary, String> {
    let img_pb = resolve_ws_path(&app, image_path, "studio_opendarwin.img");
    let allow_mac = allow_macos_drive.unwrap_or(false);
    let _ = app.emit(
        "odb-status",
        format!("Starting verified raw flash to {}...", device_path),
    );
    let app_clone = app.clone();
    let dev = device_path.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        odb_flash::flash_image_to_drive(&img_pb, &dev, allow_mac, |done, total| {
            let pct = if total > 0 { (done * 100) / total } else { 100 };
            let _ = app_clone.emit(
                "flash-progress",
                serde_json::json!({ "done": done, "total": total, "pct": pct }),
            );
        })
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(|e| e.to_string())?;
    let _ = app.emit(
        "odb-status",
        format!(
            "Raw flash complete on {} ({} bytes, verified={})",
            res.device_path, res.bytes_written, res.verified_ok
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_inspect_macho(path: String) -> Result<MachOInspectResult, String> {
    tauri::async_runtime::spawn_blocking(move || odb_kc::inspect_macho_file(&PathBuf::from(path)))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn cmd_sign_macho(
    input_path: String,
    output_path: String,
    identifier: String,
) -> Result<AdHocSignSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let raw = std::fs::read(&input_path).map_err(|e| e.to_string())?;
        let (signed, summary) =
            odb_kc::sign_macho_adhoc_bytes(&raw, &identifier).map_err(|e| e.to_string())?;
        std::fs::write(&output_path, &signed).map_err(|e| e.to_string())?;
        Ok::<AdHocSignSummary, String>(summary)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
}

#[tauri::command]
async fn cmd_unpack_im4p(
    input_path: String,
    output_path: Option<String>,
) -> Result<Im4pUnpackSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let out_pb = output_path.filter(|s| !s.trim().is_empty()).map(PathBuf::from);
        odb_kc::unpack_im4p_file(&PathBuf::from(input_path), out_pb.as_deref())
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn cmd_probe_vm_runtime(app: AppHandle) -> Result<VmRuntimeProbe, String> {
    let _ = app.emit("odb-status", "Probing host KVM / WSL2 / QEMU virtualization runtime...");
    let res = tauri::async_runtime::spawn_blocking(odb_vm::probe_vm_runtime)
        .await
        .map_err(|e| format!("Task join error: {}", e))?;
    let _ = app.emit(
        "odb-status",
        format!(
            "VM runtime ready: recommended x86={}, macOS 27={}",
            res.recommended_x86_backend, res.recommended_macos27_backend
        ),
    );
    Ok(res)
}

#[tauri::command]
fn cmd_macos27_catalog() -> Vec<MacOS27FirmwareCatalogEntry> {
    odb_vm::macos27_known_releases()
}

#[tauri::command]
async fn cmd_export_vm_bundle(
    app: AppHandle,
    vm_name: String,
    backend: String,
    target_macos: String,
    cpu_cores: u32,
    memory_mb: u32,
    disk_gb: u32,
    gpu_bdf: Option<String>,
) -> Result<VmExportSummary, String> {
    let ws = default_workspace_root(&app);
    let out_dir = ws.join("vms").join(&vm_name);
    let efi_img = ws.join("studio_opendarwin.img");
    let efi_opt = if efi_img.exists() {
        Some(efi_img.display().to_string())
    } else {
        None
    };
    let _ = app.emit(
        "odb-status",
        format!("Exporting {} VM bundle '{}' into {}...", backend, vm_name, out_dir.display()),
    );
    let req = VmExportRequest {
        vm_name,
        backend,
        target_macos,
        cpu_cores,
        memory_mb,
        disk_gb,
        efi_image_path: efi_opt,
        gpu_bdf: gpu_bdf.filter(|s| !s.trim().is_empty()),
        output_dir: out_dir.display().to_string(),
    };
    let res = tauri::async_runtime::spawn_blocking(move || odb_vm::export_vm_bundle(&req, None))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(|e| e.to_string())?;
    let _ = app.emit("odb-status", format!("Exported VM launcher: {}", res.launch_script));
    Ok(res)
}

#[tauri::command]
async fn cmd_analyze_macos27(
    app: AppHandle,
    ipsw_url: Option<String>,
) -> Result<MacOS27ExtractSummary, String> {
    let url = ipsw_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| odb_vm::MACOS_27_DEFAULT_IPSW_URL.to_string());
    let out_dir = default_workspace_root(&app).join("macos27_lab");
    let _ = app.emit(
        "odb-status",
        "Fetching macOS 27 VirtualMac2,1 kernelcache & DeviceTree via HTTP Range (~24 MB) and unpacking LZFSE IM4P...",
    );
    let res = tauri::async_runtime::spawn_blocking(move || {
        odb_vm::extract_and_analyze_macos27(&url, &out_dir)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(|e| e.to_string())?;
    let _ = app.emit(
        "odb-status",
        format!(
            "macOS 27 analysis complete ({} vma2 entries extracted & unpacked).",
            res.extracted_files.len()
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_macos27_vm_status(
    vm_dir: Option<String>,
    ssh_port: Option<u16>,
) -> Result<MacOS27VmStatus, String> {
    let dir = vm_dir
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "/opt/opendarwin-vmapple/vms/macos27-goldengate".to_string());
    let port = ssh_port.unwrap_or(10022);
    tauri::async_runtime::spawn_blocking(move || odb_vm::inspect_macos27_vm_status(&dir, port))
        .await
        .map_err(|e| format!("Task join error: {}", e))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            cmd_get_workspace_info,
            cmd_probe_host,
            cmd_dump_firmware,
            cmd_solve_plan,
            cmd_synthesize_efi,
            cmd_recovery_catalog,
            cmd_fetch_recovery,
            cmd_list_drives,
            cmd_inspect_macos_drive,
            cmd_install_efi_to_esp,
            cmd_build_image,
            cmd_flash_usb,
            cmd_inspect_macho,
            cmd_sign_macho,
            cmd_unpack_im4p,
            cmd_probe_vm_runtime,
            cmd_macos27_catalog,
            cmd_export_vm_bundle,
            cmd_analyze_macos27,
            cmd_macos27_vm_status
        ])
        .run(tauri::generate_context!())
        .expect("error while running OpenDarwinBoot Studio");
}
