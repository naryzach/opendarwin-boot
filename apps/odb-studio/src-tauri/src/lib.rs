mod session;

use odb_fetch::{DownloadSummary, MacRecoveryBoard, RECOVERY_CATALOG};
use odb_flash::{
    ApfsFilePreview, BootConfigEditResult, BootConfigPatch, DiskRestoreSummary, DiskSnapshotInfo,
    DriveBrowseResult, EspBackupInfo, EspBootConfigSummary, EspInstallSummary, FlashSummary,
    ImageBuildSummary, MacBackupSummary, MacDriveInspectSummary, TargetDriveInfo,
};
use odb_kc::{AdHocSignSummary, AmbrosiaUnpackSummary, Im4pUnpackSummary, MachOInspectResult};
use odb_probe::{FirmwareDumpSummary, HardwareProfile};
use odb_solver::BuildPlan;
use odb_synth::SynthSummary;
use odb_vm::{
    CreateVmRequest, MacOS27ExtractSummary, MacOS27FirmwareCatalogEntry, MacOS27VmStatus,
    ManagedVm, NativeVmRuntime, UpdateVmConfigRequest, VmExportRequest, VmExportSummary,
    VmLogSnapshot, VmRuntimeProbe,
};
use odb_x86port::{
    DiskArchAuditReport, KernelDeltaReport, KextPreflightReport, Xnu27KitSummary,
};
use serde::{Deserialize, Serialize};
use session::LongTask;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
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

/// The whole chain of causes, not just the outermost one.
fn err_text(e: impl std::fmt::Display) -> String {
    format!("{:#}", e)
}

/// Set while a drive is being written to.
static WRITING_TO_DRIVE: AtomicBool = AtomicBool::new(false);

/// Held for the length of a drive write. Only one can exist, and the window won't close until it's gone.
struct DriveWrite(#[allow(dead_code)] LongTask);

impl DriveWrite {
    fn begin() -> Result<Self, String> {
        if WRITING_TO_DRIVE.swap(true, Ordering::SeqCst) {
            return Err("Another drive is still being written to. Wait for that to finish.".to_string());
        }
        Ok(Self(LongTask::begin("Writing to a drive")))
    }
}

impl Drop for DriveWrite {
    fn drop(&mut self) {
        WRITING_TO_DRIVE.store(false, Ordering::SeqCst);
    }
}

/// Every write names the exact drive the user confirmed, because device paths can change hands.
fn require_fingerprint(fingerprint: &str) -> Result<(), String> {
    if fingerprint.trim().is_empty() {
        return Err("This drive couldn't be identified. Refresh the drive list and choose it again.".to_string());
    }
    Ok(())
}

fn emit_flash_progress(app: &AppHandle, phase: odb_flash::FlashPhase, done: u64, total: u64) {
    let pct = (done * 100).checked_div(total).unwrap_or(100);
    let _ = app.emit(
        "flash-progress",
        serde_json::json!({ "phase": phase, "done": done, "total": total, "pct": pct }),
    );
}

/// Download macOS Recovery, sending `download-progress` about once per percent.
fn fetch_recovery(app: &AppHandle, slug: &str, dir: &Path) -> Result<DownloadSummary, String> {
    let mut last = u64::MAX;
    odb_fetch::fetch_and_verify_recovery_with(slug, dir, &mut |done, total| {
        let step = (done * 100).checked_div(total).unwrap_or(done / 10_000_000);
        if step != last {
            last = step;
            let _ = app.emit("download-progress", serde_json::json!({ "done": done, "total": total }));
        }
    })
    .map_err(err_text)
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
    // Rewritten when it differs, so upgrading the app also upgrades the catalog
    if std::fs::read_to_string(&cached).ok().as_deref() != Some(EMBEDDED_GPU_CATALOG) {
        let _ = std::fs::write(&cached, EMBEDDED_GPU_CATALOG);
    }
    if cached.exists() {
        Some(cached)
    } else {
        None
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
        let is_elevated = odb_host::is_elevated();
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
async fn cmd_disable_windows_fast_startup(app: AppHandle) -> Result<String, String> {
    let msg = tauri::async_runtime::spawn_blocking(odb_probe::disable_windows_fast_startup)
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)?;
    let _ = app.emit("odb-status", &msg);
    Ok(msg)
}

#[tauri::command]
async fn cmd_probe_host(app: AppHandle) -> Result<HardwareProfile, String> {
    let _ = app.emit("odb-status", "Probing host CPU, motherboard, GPUs, and PCIe tree...");
    let res = tauri::async_runtime::spawn_blocking(odb_probe::probe_host)
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)?;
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
        .map_err(err_text)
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
    .map_err(err_text)?;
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
    let task = LongTask::begin("Building the EFI");
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _task = task;
        let prof = odb_probe::probe_host()?;
        let _ = odb_probe::dump_firmware_tables(&out_pb.join("firmware_tables"));
        let plan = odb_solver::solve_build_plan(&prof, cat.as_deref(), &target_macos)?;
        if cache_pb.is_some() {
            let _ = app_clone.emit("odb-status", "Ensuring OpenCore 1.0.8 binaries & running ocvalidate...");
        }
        odb_synth::synthesize_efi_bundle(&plan, &out_pb, cache_pb.as_deref(), None)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;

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
    let app_clone = app.clone();
    let task = LongTask::begin("Downloading macOS Recovery");
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _task = task;
        fetch_recovery(&app_clone, &slug_clone, &out_pb)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))??;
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
        .map_err(err_text)?;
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
        .map_err(err_text)?;
    let _ = app.emit("odb-status", format!("Inspection complete for {}", device_path));
    Ok(res)
}

#[tauri::command]
async fn cmd_install_efi_to_esp(
    app: AppHandle,
    device_path: String,
    expected_fingerprint: String,
    efi_dir: Option<String>,
) -> Result<EspInstallSummary, String> {
    require_fingerprint(&expected_fingerprint)?;
    let writing = DriveWrite::begin()?;
    let efi_pb = resolve_ws_path(&app, efi_dir, "studio_efi");
    let _ = app.emit(
        "odb-status",
        format!(
            "Installing OpenCore EFI onto ESP of {} (backing up existing EFI, preserving APFS)...",
            device_path
        ),
    );
    let dev = device_path.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _writing = writing;
        odb_flash::install_efi_to_esp(&dev, &efi_pb, Some(&expected_fingerprint))
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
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
    include_recovery: bool,
    recovery_dir: Option<String>,
    output_path: Option<String>,
    esp_mb: u64,
    recovery_mb: u64,
) -> Result<ImageBuildSummary, String> {
    let efi_pb = resolve_ws_path(&app, efi_dir, "studio_efi");
    let rec_pb = include_recovery.then(|| resolve_ws_path(&app, recovery_dir, "studio_recovery"));
    let out_pb = resolve_ws_path(&app, output_path, "studio_opendarwin.img");
    let _ = app.emit(
        "odb-status",
        format!("Building UEFI GPT/FAT32 boot disk image at {}...", out_pb.display()),
    );
    let task = LongTask::begin("Building the boot image");
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _task = task;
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
    .map_err(err_text)?;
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
    expected_fingerprint: String,
    allow_macos_drive: Option<bool>,
) -> Result<FlashSummary, String> {
    require_fingerprint(&expected_fingerprint)?;
    let writing = DriveWrite::begin()?;
    let img_pb = resolve_ws_path(&app, image_path, "studio_opendarwin.img");
    let allow_mac = allow_macos_drive.unwrap_or(false);
    let _ = app.emit(
        "odb-status",
        format!("Starting verified raw flash to {}...", device_path),
    );
    let app_clone = app.clone();
    let dev = device_path.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _writing = writing;
        odb_flash::flash_image_to_drive(
            &img_pb,
            &dev,
            allow_mac,
            Some(&expected_fingerprint),
            |phase, done, total| emit_flash_progress(&app_clone, phase, done, total),
        )
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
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
        .map_err(err_text)
}

#[tauri::command]
async fn cmd_sign_macho(
    input_path: String,
    output_path: String,
    identifier: String,
) -> Result<AdHocSignSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let raw = std::fs::read(&input_path).map_err(err_text)?;
        let (signed, summary) =
            odb_kc::sign_macho_adhoc_bytes(&raw, &identifier).map_err(err_text)?;
        std::fs::write(&output_path, &signed).map_err(err_text)?;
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
    .map_err(err_text)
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
        .map_err(err_text)?;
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
    let task = LongTask::begin("Analyzing macOS 27");
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _task = task;
        odb_vm::extract_and_analyze_macos27(&url, &out_dir)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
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

#[tauri::command]
async fn cmd_relaunch_as_admin(app: AppHandle) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let still_busy = || match session::running_tasks().first() {
            Some(task) => Err(format!("Studio is still busy: {}. Wait for that to finish.", task)),
            None => Ok(()),
        };
        still_busy()?;
        let exe = std::env::current_exe().map_err(err_text)?;
        let ps_cmd = format!(
            "Start-Process -FilePath '{}' -ArgumentList '{}' -Verb RunAs",
            exe.display().to_string().replace('\'', "''"),
            session::WAIT_FLAG
        );
        // No time limit: this waits for the user to answer Windows
        let status = std::process::Command::new(odb_host::powershell_exe())
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
            .creation_flags(0x0800_0000)
            .status()
            .map_err(|e| format!("Failed to trigger UAC elevation: {}", e))?;
        if status.success() {
            still_busy()?;
            app.exit(0);
            Ok("Relaunching OpenDarwinBoot Studio as Administrator...".to_string())
        } else {
            Err("UAC elevation was canceled or denied.".to_string())
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        Err("Use sudo or pkexec on Linux/macOS to run with elevated raw disk permissions.".to_string())
    }
}

#[tauri::command]
async fn cmd_inspect_esp(
    app: AppHandle,
    device_path: String,
) -> Result<EspBootConfigSummary, String> {
    let _ = app.emit("odb-status", format!("Reading OpenCore ESP config on {}...", device_path));
    let dev = device_path.clone();
    tauri::async_runtime::spawn_blocking(move || odb_flash::inspect_esp_filesystem(&dev))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)
}

#[tauri::command]
async fn cmd_browse_drive(
    app: AppHandle,
    device_path: String,
    partition_number: u32,
    volume_index: Option<usize>,
    path: String,
) -> Result<DriveBrowseResult, String> {
    let _ = app.emit(
        "odb-status",
        format!("Browsing {} Partition {} ({})...", device_path, partition_number, path),
    );
    tauri::async_runtime::spawn_blocking(move || {
        odb_flash::browse_drive_filesystem_opt(&device_path, partition_number, volume_index, &path)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)
}

/// What an export copied and where it went.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportOutcome {
    pub path: String,
    pub files: usize,
    pub bytes: u64,
    pub skipped: Vec<String>,
    pub skipped_count: usize,
}

/// An unused place in the exports folder, named after the last part of a macOS path.
fn export_destination(app: &AppHandle, mac_path: &str, fallback: &str) -> PathBuf {
    let name = odb_flash::sanitize_export_name(mac_path.trim_end_matches('/').rsplit('/').next().unwrap_or(""));
    let name = if name.is_empty() { fallback.to_string() } else { name };
    odb_flash::unique_path(&default_workspace_root(app).join("exports").join(name))
}

#[tauri::command]
async fn cmd_export_drive_file(
    app: AppHandle,
    device_path: String,
    partition_number: u32,
    volume_index: Option<usize>,
    file_path: String,
) -> Result<ExportOutcome, String> {
    let vol = volume_index.unwrap_or(0);
    let dest = export_destination(&app, &file_path, "exported_file.bin");
    let dest_clone = dest.clone();
    let _ = app.emit("odb-status", format!("Exporting {}...", file_path));
    let task = LongTask::begin("Exporting a file");
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        let _task = task;
        odb_flash::export_drive_file(&device_path, partition_number, vol, &file_path, &dest_clone)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit("odb-status", format!("Exported to {}", dest.display()));
    Ok(ExportOutcome {
        path: dest.display().to_string(),
        files: 1,
        bytes,
        skipped: Vec::new(),
        skipped_count: 0,
    })
}

#[tauri::command]
async fn cmd_export_drive_folder(
    app: AppHandle,
    device_path: String,
    partition_number: u32,
    volume_index: Option<usize>,
    folder_path: String,
) -> Result<ExportOutcome, String> {
    let vol = volume_index.unwrap_or(0);
    let dest = export_destination(&app, &folder_path, "whole-volume");
    let dest_clone = dest.clone();
    let _ = app.emit("odb-status", format!("Exporting folder {}...", folder_path));
    let task = LongTask::begin("Exporting a folder");
    let report = tauri::async_runtime::spawn_blocking(move || {
        let _task = task;
        odb_flash::export_drive_folder(&device_path, partition_number, vol, &folder_path, &dest_clone)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!("Exported {} files to {} ({} skipped)", report.files, dest.display(), report.skipped_count),
    );
    Ok(ExportOutcome {
        path: dest.display().to_string(),
        files: report.files,
        bytes: report.bytes,
        skipped: report.skipped,
        skipped_count: report.skipped_count,
    })
}

/// Open one of the app's own folders in the file manager.
#[tauri::command]
fn cmd_open_folder(app: AppHandle, folder: String) -> Result<(), String> {
    let root = default_workspace_root(&app);
    let dir = match folder.as_str() {
        "workspace" => root,
        "efi" => root.join("studio_efi"),
        "backups" | "exports" => root.join(&folder),
        other => return Err(format!("Unknown folder '{}'", other)),
    };
    std::fs::create_dir_all(&dir).map_err(err_text)?;
    let opener = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't open {}: {}", dir.display(), e))
}

#[tauri::command]
async fn cmd_read_drive_file(
    device_path: String,
    partition_number: u32,
    volume_index: Option<usize>,
    file_path: String,
) -> Result<ApfsFilePreview, String> {
    let vol = volume_index.unwrap_or(0);
    tauri::async_runtime::spawn_blocking(move || {
        odb_flash::read_drive_file_preview(&device_path, partition_number, vol, &file_path)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)
}

#[tauri::command]
async fn cmd_edit_boot_config(
    app: AppHandle,
    device_path: String,
    expected_fingerprint: String,
    boot_args: Option<String>,
    smbios_model: Option<String>,
    secure_boot_model: Option<String>,
    csr_active_config_b64: Option<String>,
) -> Result<BootConfigEditResult, String> {
    require_fingerprint(&expected_fingerprint)?;
    let writing = DriveWrite::begin()?;
    // Missing means "leave alone"; an empty boot_args clears it
    let patch = BootConfigPatch {
        boot_args,
        smbios_model,
        secure_boot_model,
        csr_active_config_b64,
    };
    let _ = app.emit(
        "odb-status",
        format!("Backing up & updating OpenCore config.plist on {}...", device_path),
    );
    let dev = device_path.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _writing = writing;
        odb_flash::update_esp_boot_config(&dev, &patch, Some(&expected_fingerprint))
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!(
            "Updated {} field(s) on {} (backup: {})",
            res.updated_fields.len(),
            res.device_path,
            res.backup_path
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_repair_drive_efi(
    app: AppHandle,
    device_path: String,
    expected_fingerprint: String,
    target_macos: String,
    disable_fast_startup: bool,
) -> Result<EspInstallSummary, String> {
    require_fingerprint(&expected_fingerprint)?;
    let writing = DriveWrite::begin()?;
    let ws = default_workspace_root(&app);
    let efi_out = ws.join("studio_efi");
    let cache_dir = ws.join("cache");
    let backups_dir = ws.join("backups");
    let cat = ensure_catalog_file(&app, None);
    let app_clone = app.clone();
    let dev = device_path.clone();
    let res = tauri::async_runtime::spawn_blocking(move || -> Result<EspInstallSummary, String> {
        let _writing = writing;
        let status = |msg: String| {
            let _ = app_clone.emit("odb-status", msg);
        };
        let mut notes = Vec::new();

        // Without a good backup there is no way back, so nothing is changed unless this works
        status(format!("Backing up the current bootloader on {}...", dev));
        let backup = odb_flash::backup_esp_bootloader(&dev, &backups_dir).map_err(|e| {
            format!("The current bootloader couldn't be backed up, so nothing was changed. {:#}", e)
        })?;
        if backup.drive_fingerprint.as_deref() != Some(expected_fingerprint.as_str()) {
            return Err(format!(
                "{} is now a different drive ({}). Refresh the drive list and choose again. Nothing was changed.",
                dev, backup.drive_model
            ));
        }
        notes.push(format!("The previous bootloader ({}) is saved in Backups.", backup.bootloader_kind));

        let prof = odb_probe::probe_host().map_err(err_text)?;
        let _ = odb_probe::dump_firmware_tables(&efi_out.join("firmware_tables"));
        let plan = odb_solver::solve_build_plan(&prof, cat.as_deref(), &target_macos).map_err(err_text)?;

        status(format!("Building an EFI for {} as {}...", plan.target_macos, plan.recommended_smbios));
        let installed = std::fs::read_to_string(Path::new(&backup.backup_dir).join("files/EFI/OC/config.plist")).ok();
        let built = odb_synth::synthesize_efi_bundle(&plan, &efi_out, Some(&cache_dir), installed.as_deref())
            .map_err(err_text)?;

        status(format!("Installing the new EFI on {}...", dev));
        let mut summary = odb_flash::install_efi_to_esp(&dev, &efi_out, Some(&expected_fingerprint)).map_err(err_text)?;

        if disable_fast_startup {
            notes.push(odb_probe::disable_windows_fast_startup().unwrap_or_else(err_text));
        }
        notes.extend(built.missing.iter().map(|m| format!("Left out {}: {}", m.name, m.reason)));
        notes.extend(built.warnings);
        summary.notes.splice(0..0, notes);
        Ok(summary)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))??;
    let _ = app.emit(
        "odb-status",
        format!("Installed {} EFI files on {}", res.files_copied, res.device_path),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_backup_esp(app: AppHandle, device_path: String) -> Result<EspBackupInfo, String> {
    let backups_dir = default_workspace_root(&app).join("backups");
    let _ = app.emit(
        "odb-status",
        format!("Backing up EFI bootloader partition from {}...", device_path),
    );
    let dev = device_path.clone();
    let task = LongTask::begin("Backing up the bootloader");
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _task = task;
        odb_flash::backup_esp_bootloader(&dev, &backups_dir)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!(
            "Saved {} EFI backup ({} files, {} bytes) -> {}",
            res.bootloader_kind, res.file_count, res.total_bytes, res.backup_dir
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_list_esp_backups(app: AppHandle) -> Result<Vec<EspBackupInfo>, String> {
    let backups_dir = default_workspace_root(&app).join("backups");
    tauri::async_runtime::spawn_blocking(move || odb_flash::list_esp_backups(&backups_dir))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)
}

#[tauri::command]
async fn cmd_restore_esp(
    app: AppHandle,
    device_path: String,
    expected_fingerprint: String,
    backup_dir: String,
) -> Result<EspInstallSummary, String> {
    require_fingerprint(&expected_fingerprint)?;
    let writing = DriveWrite::begin()?;
    let _ = app.emit(
        "odb-status",
        format!("Restoring EFI bootloader backup {} -> {}...", backup_dir, device_path),
    );
    let dev = device_path.clone();
    let pb = PathBuf::from(&backup_dir);
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _writing = writing;
        odb_flash::restore_esp_bootloader(&dev, &pb, Some(&expected_fingerprint))
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!(
            "Restored {} bootloader files onto {} Partition {}",
            res.files_copied, res.device_path, res.esp_partition_number
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_backup_macos(
    app: AppHandle,
    device_path: String,
    mode: String,
    dest_dir: Option<String>,
) -> Result<MacBackupSummary, String> {
    let backups_dir = dest_dir
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| default_workspace_root(&app).join("backups"));
    let _ = app.emit(
        "odb-status",
        format!("Starting macOS {} backup of {}...", mode, device_path),
    );
    let app_clone = app.clone();
    let dev = device_path.clone();
    let mode_clone = mode.clone();
    let task = LongTask::begin("Backing up macOS");
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _task = task;
        odb_flash::backup_macos_drive(&dev, &mode_clone, &backups_dir, |msg| {
            let _ = app_clone.emit("odb-status", msg);
            let _ = app_clone.emit("backup-progress", msg);
        })
    })
    .await;
    let _ = app.emit("backup-progress", "");
    let res = res.map_err(|e| format!("Task join error: {}", e))?.map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!(
            "macOS {} backup complete ({} files, {} bytes) -> {}",
            res.mode, res.files_copied, res.total_bytes, res.backup_path
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_list_disk_snapshots(app: AppHandle) -> Result<Vec<DiskSnapshotInfo>, String> {
    let backups_dir = default_workspace_root(&app).join("backups");
    tauri::async_runtime::spawn_blocking(move || odb_flash::list_disk_snapshots(&backups_dir))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)
}

#[tauri::command]
async fn cmd_restore_disk_snapshot(
    app: AppHandle,
    device_path: String,
    expected_fingerprint: String,
    snapshot_path: String,
    verify: bool,
) -> Result<DiskRestoreSummary, String> {
    require_fingerprint(&expected_fingerprint)?;
    let writing = DriveWrite::begin()?;
    let _ = app.emit(
        "odb-status",
        format!("Restoring disk snapshot {} onto {}...", snapshot_path, device_path),
    );
    let app_clone = app.clone();
    let dev = device_path.clone();
    let pb = PathBuf::from(&snapshot_path);
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _writing = writing;
        odb_flash::restore_disk_snapshot(&dev, &pb, Some(&expected_fingerprint), verify, |msg| {
            let _ = app_clone.emit("odb-status", msg);
            let _ = app_clone.emit("backup-progress", msg);
        })
    })
    .await;
    let _ = app.emit("backup-progress", "");
    let res = res.map_err(|e| format!("Task join error: {}", e))?.map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!(
            "Restored {} ({} chunks, {} bytes) onto {}",
            res.format, res.chunks_restored, res.bytes_written, res.device_path
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_delete_esp_backup(app: AppHandle, backup_id: String) -> Result<u64, String> {
    let backups_dir = default_workspace_root(&app).join("backups");
    let id = backup_id.clone();
    let freed = tauri::async_runtime::spawn_blocking(move || {
        odb_flash::delete_esp_backup(&backups_dir, &id)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!("Deleted EFI backup '{}' (freed {} bytes)", backup_id, freed),
    );
    Ok(freed)
}

#[tauri::command]
async fn cmd_delete_disk_snapshot(app: AppHandle, snapshot_path: String) -> Result<u64, String> {
    let backups_dir = default_workspace_root(&app).join("backups");
    let pb = PathBuf::from(&snapshot_path);
    let freed = tauri::async_runtime::spawn_blocking(move || {
        odb_flash::delete_disk_snapshot(&backups_dir, &pb)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!("Deleted disk snapshot {} (freed {} bytes)", snapshot_path, freed),
    );
    Ok(freed)
}

#[tauri::command]
async fn cmd_list_macos_user_backups(app: AppHandle) -> Result<Vec<MacBackupSummary>, String> {
    let backups_dir = default_workspace_root(&app).join("backups");
    tauri::async_runtime::spawn_blocking(move || odb_flash::list_macos_user_backups(&backups_dir))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)
}

#[tauri::command]
async fn cmd_delete_macos_user_backup(app: AppHandle, backup_id: String) -> Result<u64, String> {
    let backups_dir = default_workspace_root(&app).join("backups");
    let id = backup_id.clone();
    let freed = tauri::async_runtime::spawn_blocking(move || {
        odb_flash::delete_macos_user_backup(&backups_dir, &id)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!("Deleted macOS user backup '{}' (freed {} bytes)", backup_id, freed),
    );
    Ok(freed)
}

#[tauri::command]
async fn cmd_detect_native_vm_runtime(app: AppHandle) -> Result<NativeVmRuntime, String> {
    let ws = default_workspace_root(&app);
    tauri::async_runtime::spawn_blocking(move || odb_vm::detect_native_qemu_runtime(&ws))
        .await
        .map_err(|e| format!("Task join error: {}", e))
}

#[tauri::command]
async fn cmd_list_managed_vms(app: AppHandle) -> Result<Vec<ManagedVm>, String> {
    let ws = default_workspace_root(&app);
    tauri::async_runtime::spawn_blocking(move || odb_vm::auto_discover_and_import_vms(&ws))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)
}

#[tauri::command]
async fn cmd_create_managed_vm(
    app: AppHandle,
    mut req: CreateVmRequest,
) -> Result<ManagedVm, String> {
    let ws = default_workspace_root(&app);
    if req.boot_img_path.is_none() {
        let studio_img = ws.join("studio_opendarwin.img");
        if studio_img.exists() {
            req.boot_img_path = Some(studio_img.display().to_string());
        }
    }
    let _ = app.emit(
        "odb-status",
        format!("Creating managed macOS VM '{}' ({})...", req.name, req.macos_version),
    );
    let task = LongTask::begin("Creating a virtual machine");
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _task = task;
        odb_vm::create_managed_vm(&ws, &req)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!("Created VM '{}' ({} / {})", res.name, res.arch, res.gpu_mode),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_start_managed_vm(app: AppHandle, vm_id: String) -> Result<ManagedVm, String> {
    let ws = default_workspace_root(&app);
    let _ = app.emit(
        "odb-status",
        format!("Launching native desktop GUI VM '{}'...", vm_id),
    );
    let id = vm_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || odb_vm::start_managed_vm_gui(&ws, &id))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!("VM '{}' running natively ({})", res.name, res.status_note),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_stop_managed_vm(app: AppHandle, vm_id: String) -> Result<ManagedVm, String> {
    let ws = default_workspace_root(&app);
    let id = vm_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || odb_vm::stop_managed_vm(&ws, &id))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)?;
    let _ = app.emit("odb-status", format!("Stopped VM '{}'", res.name));
    Ok(res)
}

#[tauri::command]
async fn cmd_delete_managed_vm(
    app: AppHandle,
    vm_id: String,
    delete_files: bool,
) -> Result<(), String> {
    let ws = default_workspace_root(&app);
    let id = vm_id.clone();
    tauri::async_runtime::spawn_blocking(move || {
        odb_vm::delete_managed_vm(&ws, &id, delete_files)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit("odb-status", format!("Deleted VM '{}'", vm_id));
    Ok(())
}

#[tauri::command]
async fn cmd_read_vm_logs(app: AppHandle, vm_id: String) -> Result<VmLogSnapshot, String> {
    let ws = default_workspace_root(&app);
    tauri::async_runtime::spawn_blocking(move || odb_vm::read_vm_logs(&ws, &vm_id))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)
}

#[tauri::command]
async fn cmd_update_vm_config(
    app: AppHandle,
    req: UpdateVmConfigRequest,
) -> Result<ManagedVm, String> {
    let ws = default_workspace_root(&app);
    let res = tauri::async_runtime::spawn_blocking(move || odb_vm::update_managed_vm_config(&ws, &req))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)?;
    let _ = app.emit("odb-status", format!("Updated VM '{}': {}", res.name, res.status_note));
    Ok(res)
}

#[tauri::command]
async fn cmd_inject_vm_gpu_kexts(
    app: AppHandle,
    efi_dir: Option<String>,
) -> Result<String, String> {
    let ws = default_workspace_root(&app);
    let target_efi = resolve_ws_path(&app, efi_dir, "studio_efi");
    let _ = app.emit("odb-status", "Injecting x86_64 reims-vgpu Metal GPU kexts into OpenCore EFI...");
    let msg = tauri::async_runtime::spawn_blocking(move || {
        odb_vm::inject_reims_vgpu_x86_kexts_into_efi(&ws, &target_efi)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit("odb-status", &msg);
    Ok(msg)
}

#[tauri::command]
async fn cmd_inspect_ambrosia(
    app: AppHandle,
    path: Option<String>,
) -> Result<AmbrosiaUnpackSummary, String> {
    let ws = default_workspace_root(&app);
    let pb = match path.filter(|s| !s.trim().is_empty()) {
        Some(p) => PathBuf::from(p),
        None => ws.join("runtime/ambrosia-0.1.3.bin"),
    };
    let _ = app.emit("odb-status", format!("Unpacking Ambrosia firmware {}...", pb.display()));
    let res = tauri::async_runtime::spawn_blocking(move || odb_kc::inspect_ambrosia_firmware(&pb))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!(
            "Unpacked {} ({} subsystems detected)",
            res.detected_version.as_deref().unwrap_or("Ambrosia"),
            res.subsystems_detected.len()
        ),
    );
    Ok(res)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompleteInstallerSummary {
    pub target_macos: String,
    pub smbios: String,
    pub efi_dir: String,
    pub included_recovery: bool,
    pub included_vm_gpu_kexts: bool,
    pub image_path: String,
    pub image_size_bytes: u64,
    pub files_copied: usize,
    pub flashed_device: Option<String>,
    pub verified_flash: Option<bool>,
    /// Anything left out or worth knowing before booting from it.
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[tauri::command]
fn cmd_default_export_path(target_macos: String, format: String) -> String {
    let ext = if format.eq_ignore_ascii_case("iso") { "iso" } else { "img" };
    let safe_os: String = target_macos
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '-' })
        .collect();
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    let desktop = home.join("Desktop");
    let base = if desktop.exists() { desktop } else { home };
    base.join(format!("OpenDarwinBoot-{}.{}", safe_os, ext))
        .display()
        .to_string()
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn cmd_build_complete_installer(
    app: AppHandle,
    target_macos: String,
    include_recovery: bool,
    include_vm_gpu_kexts: bool,
    output_image_path: Option<String>,
    flash_device_path: Option<String>,
    expected_fingerprint: Option<String>,
    allow_macos_drive: Option<bool>,
) -> Result<CompleteInstallerSummary, String> {
    let ws = default_workspace_root(&app);
    let efi_out = ws.join("studio_efi");
    let cache_dir = ws.join("cache");
    let recovery_dir = ws.join("studio_recovery");
    let ws_img = ws.join("studio_opendarwin.img");
    let img_out = output_image_path
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| ws_img.clone());
    let cat = ensure_catalog_file(&app, None);
    let allow_mac = allow_macos_drive.unwrap_or(false);
    let flash_to = flash_device_path.filter(|s| !s.trim().is_empty());
    let fingerprint = expected_fingerprint.unwrap_or_default();
    let writing = match &flash_to {
        Some(_) => {
            require_fingerprint(&fingerprint)?;
            Some(DriveWrite::begin()?)
        }
        None => None,
    };
    let app_clone = app.clone();
    let task = LongTask::begin("Building the installer");

    let res = tauri::async_runtime::spawn_blocking(move || -> Result<CompleteInstallerSummary, String> {
        let _held = (task, writing);
        let step = |id: &str, message: String| {
            let _ = app_clone.emit("build-step", serde_json::json!({ "id": id, "message": message }));
            let _ = app_clone.emit("odb-status", message);
        };
        let mut warnings = Vec::new();

        step("plan", format!("Checking this computer against {}...", target_macos));
        if let Some(dev) = &flash_to {
            odb_flash::preflight_flash(&img_out, dev, allow_mac, Some(&fingerprint)).map_err(err_text)?;
        }
        let slug = target_macos.split('-').next().unwrap_or_default().replace("bigsur", "big-sur");
        if include_recovery && odb_fetch::lookup_recovery_board(&slug).is_none() {
            return Err(format!("Apple has no recovery download for {}. Turn off 'Include macOS Recovery' to continue.", target_macos));
        }
        let prof = odb_probe::probe_host().map_err(err_text)?;
        let _ = odb_probe::dump_firmware_tables(&efi_out.join("firmware_tables"));
        let plan = odb_solver::solve_build_plan(&prof, cat.as_deref(), &target_macos).map_err(err_text)?;
        warnings.extend(plan.readiness.blockers.iter().cloned());

        step("efi", format!("Building and checking the OpenCore EFI ({})...", plan.recommended_smbios));
        let built = odb_synth::synthesize_efi_bundle(&plan, &efi_out, Some(&cache_dir), None).map_err(err_text)?;
        warnings.extend(built.missing.iter().map(|m| format!("Left out {}: {}", m.name, m.reason)));
        warnings.extend(built.warnings);

        if include_vm_gpu_kexts {
            odb_vm::inject_reims_vgpu_x86_kexts_into_efi(&ws, &efi_out)
                .map_err(|e| format!("The virtual machine graphics drivers couldn't be added. Turn them off to build without them. {:#}", e))?;
        }

        if include_recovery {
            step("recovery", format!("Downloading and checking macOS Recovery ({})...", slug));
            fetch_recovery(&app_clone, &slug, &recovery_dir)?;
        }

        if let Some(parent) = img_out.parent() {
            std::fs::create_dir_all(parent).map_err(err_text)?;
        }
        step("image", format!("Building the boot image at {}...", img_out.display()));
        let img_summary = odb_flash::build_bootable_gpt_image(
            &img_out,
            &efi_out,
            include_recovery.then_some(recovery_dir.as_path()),
            256,
            800,
        )
        .map_err(err_text)?;
        // Virtual machines and the Drives page use the copy in the workspace
        if img_out != ws_img {
            if let Err(e) = std::fs::copy(&img_out, &ws_img) {
                let _ = std::fs::remove_file(&ws_img);
                warnings.push(format!("The image was saved, but Studio couldn't keep its own copy: {}", e));
            }
        }

        let mut flashed_device = None;
        let mut verified_flash = None;
        if let Some(dev) = &flash_to {
            step("flash", format!("Writing to {} and reading it back...", dev));
            let flash_res = odb_flash::flash_image_to_drive(
                &img_out,
                dev,
                allow_mac,
                Some(&fingerprint),
                |phase, done, total| emit_flash_progress(&app_clone, phase, done, total),
            )
            .map_err(err_text)?;
            flashed_device = Some(flash_res.device_path);
            verified_flash = Some(flash_res.verified_ok);
        }

        Ok(CompleteInstallerSummary {
            target_macos: plan.target_macos,
            smbios: plan.recommended_smbios,
            efi_dir: efi_out.display().to_string(),
            included_recovery: include_recovery,
            included_vm_gpu_kexts: include_vm_gpu_kexts,
            image_path: img_out.display().to_string(),
            image_size_bytes: img_summary.total_bytes,
            files_copied: img_summary.files_copied,
            flashed_device,
            verified_flash,
            warnings,
        })
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))??;

    let _ = app.emit(
        "odb-status",
        match &res.flashed_device {
            Some(dev) => format!("Boot drive written and checked on {}", dev),
            None => format!("Saved boot image: {}", res.image_path),
        },
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_x86_diff_kc(
    app: AppHandle,
    baseline_path: Option<String>,
    target_path: Option<String>,
) -> Result<KernelDeltaReport, String> {
    let base = baseline_path
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("build/macos26_lab/kernelcache.release.vma2.macho"));
    let targ = target_path
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("build/macos27_lab/kernelcache.release.vma2.macho"));
    let _ = app.emit(
        "odb-status",
        format!("Diffing XNU MH_FILESET KPI symbols: {} vs {}...", base.display(), targ.display()),
    );
    let res = tauri::async_runtime::spawn_blocking(move || odb_x86port::diff_kernelcaches(&base, &targ))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!(
            "XNU KPI diff complete: {}/{} common symbols (+{} added, -{} removed)",
            res.common_kernel_symbols,
            res.target.kernel_exported_symbols,
            res.added_kernel_symbol_count,
            res.removed_kernel_symbol_count
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_x86_preflight_kext(
    app: AppHandle,
    kext_path: Option<String>,
    kernelcache_path: Option<String>,
) -> Result<KextPreflightReport, String> {
    let ws = default_workspace_root(&app);
    let kext = kext_path
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| ws.join("runtime/kexts-x86_64/ReimsGraphics.kext"));
    let kc = kernelcache_path
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            let p = PathBuf::from("build/macos27_lab/kernelcache.release.vma2.macho");
            if p.exists() { Some(p) } else { None }
        });
    let _ = app.emit("odb-status", format!("Ambrosia-x86 preflighting {}...", kext.display()));
    let res = tauri::async_runtime::spawn_blocking(move || {
        odb_x86port::preflight_kext_for_x86(&kext, kc.as_deref())
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
    .map_err(err_text)?;
    let _ = app.emit(
        "odb-status",
        format!(
            "Preflight {}: {} slice, {} KPI imports ({} resolved)",
            res.bundle_name, res.selected_slice, res.imported_symbol_count, res.resolved_against_kernel
        ),
    );
    Ok(res)
}

#[tauri::command]
async fn cmd_x86_generate_kit(
    app: AppHandle,
    output_dir: Option<String>,
) -> Result<Xnu27KitSummary, String> {
    let out = resolve_ws_path(&app, output_dir, "xnu-27-x86-kit");
    let _ = app.emit("odb-status", format!("Generating xnu-27-x86 forward-port kit in {}...", out.display()));
    let res = tauri::async_runtime::spawn_blocking(move || odb_x86port::generate_x86_compat27_kit(&out))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)?;
    let _ = app.emit("odb-status", format!("Generated {} files in {}", res.generated_files.len(), res.output_dir));
    Ok(res)
}

#[tauri::command]
async fn cmd_x86_audit_disk(
    app: AppHandle,
    image_path: Option<String>,
    partition: Option<u32>,
) -> Result<DiskArchAuditReport, String> {
    let ws = default_workspace_root(&app);
    let img = image_path
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| ws.join("vms/macos27-goldengate/disk.img"));
    let part = partition.unwrap_or(2);
    tauri::async_runtime::spawn_blocking(move || odb_x86port::audit_macos_disk_architectures(&img, part))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
        .map_err(err_text)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.menu(session::menu).on_menu_event(session::on_menu_event);
    builder
        .plugin(session::one_window())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                session::on_close_requested(window, api);
            }
        })
        .invoke_handler(tauri::generate_handler![
            session::cmd_close_question_shown,
            session::cmd_close_anyway,
            cmd_get_workspace_info,
            cmd_relaunch_as_admin,
            cmd_default_export_path,
            cmd_build_complete_installer,
            cmd_x86_diff_kc,
            cmd_x86_preflight_kext,
            cmd_x86_generate_kit,
            cmd_x86_audit_disk,
            cmd_disable_windows_fast_startup,
            cmd_probe_host,
            cmd_dump_firmware,
            cmd_solve_plan,
            cmd_synthesize_efi,
            cmd_recovery_catalog,
            cmd_fetch_recovery,
            cmd_list_drives,
            cmd_inspect_macos_drive,
            cmd_inspect_esp,
            cmd_browse_drive,
            cmd_read_drive_file,
            cmd_export_drive_file,
            cmd_export_drive_folder,
            cmd_open_folder,
            cmd_edit_boot_config,
            cmd_repair_drive_efi,
            cmd_backup_esp,
            cmd_list_esp_backups,
            cmd_restore_esp,
            cmd_delete_esp_backup,
            cmd_backup_macos,
            cmd_list_disk_snapshots,
            cmd_restore_disk_snapshot,
            cmd_delete_disk_snapshot,
            cmd_list_macos_user_backups,
            cmd_delete_macos_user_backup,
            cmd_install_efi_to_esp,
            cmd_build_image,
            cmd_flash_usb,
            cmd_inspect_macho,
            cmd_sign_macho,
            cmd_unpack_im4p,
            cmd_inspect_ambrosia,
            cmd_probe_vm_runtime,
            cmd_detect_native_vm_runtime,
            cmd_list_managed_vms,
            cmd_create_managed_vm,
            cmd_update_vm_config,
            cmd_inject_vm_gpu_kexts,
            cmd_start_managed_vm,
            cmd_stop_managed_vm,
            cmd_delete_managed_vm,
            cmd_read_vm_logs,
            cmd_macos27_catalog,
            cmd_export_vm_bundle,
            cmd_analyze_macos27,
            cmd_macos27_vm_status
        ])
        .run(tauri::generate_context!())
        .expect("error while running OpenDarwinBoot Studio");
}
