import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import pkg from "../package.json";

const APP_VERSION = pkg.version;

type NavPage = "overview" | "builder" | "drives" | "vms" | "lab";
type BuilderDest = "usb" | "file" | "efi";
type SortField = "name" | "kind" | "size";

interface WorkspaceInfo {
  workspace_dir: string;
  efi_dir: string;
  cache_dir: string;
  recovery_dir: string;
  image_path: string;
  has_efi: boolean;
  has_recovery: boolean;
  has_image: boolean;
  is_elevated: boolean;
}

interface CpuInfo {
  name: string;
  vendor: string;
  cores: number;
  logical_processors: number;
  has_avx2: boolean;
  has_avx512: boolean;
}

interface GpuDevice {
  name: string;
  vendor_id: string;
  device_id: string;
}

interface HardwareProfile {
  hostname: string;
  os_host: string;
  arch: string;
  cpu: CpuInfo[];
  board: { manufacturer: string; product: string; bios_version: string };
  gpus: GpuDevice[];
  windows_fast_startup_enabled?: boolean | null;
}

interface HardwareDriverItem {
  category: string;
  device_name: string;
  pci_id: string;
  status: string;
  assigned_driver: string;
  notes: string;
}

interface BuildPlan {
  target_macos: string;
  recommended_smbios: string;
  boot_args: string;
  required_ssdt_patches: string[];
  required_kexts: string[];
  warnings_and_actions?: string[];
  hardware_compatibility?: HardwareDriverItem[];
  bios_checklist?: string[];
}

interface EspBackupInfo {
  id: string;
  created_at_epoch: number;
  device_path: string;
  drive_model: string;
  esp_partition_number: number;
  bootloader_kind: string;
  file_count: number;
  total_bytes: number;
  backup_dir: string;
  top_level_efi_dirs: string[];
  smbios_model?: string | null;
  kext_count?: number | null;
}

interface MacBackupSummary {
  id: string;
  created_at_epoch: number;
  device_path: string;
  drive_model: string;
  mode: string;
  backup_path: string;
  files_copied: number;
  total_bytes: number;
  skipped_items: string[];
  notes: string[];
}

interface PartitionInfo {
  partition_number: number;
  offset_bytes: number;
  size_bytes: number;
  gpt_type_guid: string;
  filesystem_kind: string;
  drive_letter?: string | null;
  is_macos: boolean;
  is_efi: boolean;
}

interface TargetDriveInfo {
  device_path: string;
  model: string;
  bus_type: string;
  partition_style: string;
  size_bytes: number;
  is_removable_usb: boolean;
  is_system_disk: boolean;
  safe_to_flash: boolean;
  has_macos_partitions: boolean;
  has_efi_partition: boolean;
  macos_summary?: string | null;
  partitions: PartitionInfo[];
}

interface ApfsVolumeSummary {
  index: number;
  fs_oid: number;
  name: string;
  role: string;
  uuid: string;
  alloc_bytes: number;
  root_tree_oid: number;
  omap_oid: number;
  fext_tree_oid: number;
  fs_flags: number;
  encrypted: boolean;
  detected_macos_version?: string | null;
  detected_macos_build?: string | null;
}

interface ApfsContainerListing {
  block_size: number;
  block_count: number;
  total_bytes: number;
  container_uuid: string;
  latest_xid: number;
  volumes: ApfsVolumeSummary[];
}

interface ApfsDirEntry {
  name: string;
  inode: number;
  kind: string;
  size_bytes?: number | null;
}

interface DriveBrowseResult {
  device_path: string;
  partition_number: number;
  filesystem_kind: string;
  path: string;
  entries: ApfsDirEntry[];
  apfs_container?: ApfsContainerListing | null;
  selected_volume_index?: number | null;
  note: string;
}

interface ApfsFilePreview {
  path: string;
  inode: number;
  size_bytes: number;
  text_preview: string;
  hex_preview: string;
  is_binary: boolean;
  truncated: boolean;
}

interface EspBootConfigSummary {
  has_opencore: boolean;
  has_apple_efi: boolean;
  smbios_model?: string | null;
  boot_args?: string | null;
  csr_active_config_b64?: string | null;
  secure_boot_model?: string | null;
  kexts: string[];
  ssdts: string[];
  drivers: string[];
  top_level_efi_dirs: string[];
  access_note: string;
}

interface CompleteInstallerSummary {
  target_macos: string;
  smbios: string;
  efi_dir: string;
  included_recovery: boolean;
  included_vm_gpu_kexts: boolean;
  image_path: string;
  image_size_bytes: number;
  files_copied: number;
  flashed_device?: string | null;
  verified_flash?: boolean | null;
}

interface NativeVmRuntime {
  qemu_x86_exe?: string | null;
  qemu_arm64_exe?: string | null;
  qemu_img_exe?: string | null;
  has_reims_vgpu: boolean;
  ambrosia_bin_path?: string | null;
  ovmf_code_path?: string | null;
  default_accel_x86: string;
  default_accel_arm64: string;
}

interface ManagedVm {
  id: string;
  name: string;
  macos_version: string;
  arch: string;
  gpu_mode: string;
  cpu_cores: number;
  memory_mb: number;
  disk_gb: number;
  resolution: string;
  vm_dir: string;
  disk_path: string;
  aux_path?: string | null;
  boot_img_path?: string | null;
  config_cpio_path?: string | null;
  ecid?: string | null;
  ssh_port: number;
  extra_qemu_args?: string[];
  pid?: number | null;
  running: boolean;
  status_note: string;
}

interface VmLogSnapshot {
  vm_id: string;
  running: boolean;
  serial_tail: string[];
  stderr_tail: string[];
}

interface AmbrosiaUnpackSummary {
  file_path: string;
  size_bytes: number;
  detected_version?: string | null;
  entry_instructions: string[];
  subsystems_detected: string[];
  vtable_and_auxkc_hooks: string[];
  x86_migration_notes: string[];
}

interface MacOS27ExtractSummary {
  ipsw_url: string;
  ipsw_total_bytes: number;
  total_zip_entries: number;
  extracted_files: string[];
  x86_porting_summary: string[];
}

interface SymbolCategoryCount {
  category: string;
  count: number;
  sample_symbols: string[];
}

interface KernelDeltaReport {
  common_kext_count: number;
  added_kexts: string[];
  removed_kexts: string[];
  common_kernel_symbols: number;
  added_kernel_symbol_count: number;
  removed_kernel_symbol_count: number;
  added_by_category: SymbolCategoryCount[];
  ambrosia_vtable_targets: string[];
  porting_readiness_notes: string[];
}

interface KextPreflightReport {
  bundle_name: string;
  selected_slice: string;
  imported_symbol_count: number;
  exported_symbol_count: number;
  resolved_against_kernel: number;
  exported_vtables: string[];
  imported_vtables: string[];
  opencore_kernel_add_plist: string;
  ambrosia_x86_notes: string[];
}

interface Xnu27KitSummary {
  output_dir: string;
  generated_files: string[];
  next_steps: string[];
}

interface PendingConfirm {
  severity: "danger" | "warn";
  title: string;
  description: string;
  details: string[];
  requireTypedPhrase?: string;
  confirmLabel: string;
  onConfirm: () => Promise<void>;
}

interface DiskSnapshotInfo {
  id: string;
  created_at_epoch: number;
  device_path: string;
  drive_model: string;
  format: string;
  disk_size_bytes: number;
  snapshot_size_bytes: number;
  allocated_bytes_read: number;
  skipped_free_bytes: number;
  skipped_zero_bytes: number;
  saved_chunks: number;
  apfs_aware: boolean;
  macos_summary?: string | null;
  macos_version?: string | null;
  macos_build?: string | null;
  volume_names?: string[];
  bootloader_kind?: string | null;
  smbios_model?: string | null;
  snapshot_path: string;
  notes: string[];
}

interface DiskRestoreSummary {
  device_path: string;
  snapshot_path: string;
  format: string;
  chunks_restored: number;
  bytes_written: number;
  elapsed_secs: number;
}

const MACOS_RELEASES = [
  { value: "catalina-10.15", label: "macOS Catalina 10.15 (x86_64 · Legacy/Upgrade)" },
  { value: "bigsur-11", label: "macOS Big Sur 11 (x86_64)" },
  { value: "monterey-12.7", label: "macOS Monterey 12.7 (x86_64)" },
  { value: "ventura-13.6", label: "macOS Ventura 13.6 (x86_64)" },
  { value: "sonoma-14", label: "macOS Sonoma 14 (x86_64 / arm64)" },
  { value: "sequoia-15", label: "macOS Sequoia 15 (x86_64 / arm64)" },
  { value: "tahoe-26", label: "macOS Tahoe 26 (Final Intel x86_64 + Metal)" },
  { value: "goldengate-27", label: "macOS 27 Golden Gate (arm64 vmapple VM)" },
];

const QUICK_JUMPS_APFS = [
  { label: "Root /", path: "/" },
  { label: "Applications", path: "/Applications" },
  { label: "Users", path: "/Users" },
  { label: "Library", path: "/Library" },
  { label: "CoreServices", path: "/System/Library/CoreServices" },
  { label: "Extensions", path: "/System/Library/Extensions" },
];

const QUICK_JUMPS_EFI = [
  { label: "Root /", path: "/" },
  { label: "EFI", path: "/EFI" },
  { label: "EFI/OC", path: "/EFI/OC" },
  { label: "Kexts", path: "/EFI/OC/Kexts" },
  { label: "ACPI", path: "/EFI/OC/ACPI" },
  { label: "Drivers", path: "/EFI/OC/Drivers" },
];

function fmtBytes(n: number | null | undefined): string {
  if (n == null) return "—";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 ** 3) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  return `${(n / 1024 ** 3).toFixed(2)} GB`;
}

function fmtEpoch(epochSecs: number | null | undefined): string {
  if (!epochSecs || epochSecs <= 0) return "Unknown date";
  try {
    return new Date(epochSecs * 1000).toLocaleString();
  } catch {
    return String(epochSecs);
  }
}

function formatMacosBadge(ver?: string | null, build?: string | null): string | null {
  if (!ver) return null;
  let name = "";
  if (ver.startsWith("10.15")) name = "Catalina ";
  else if (ver.startsWith("11.")) name = "Big Sur ";
  else if (ver.startsWith("12.")) name = "Monterey ";
  else if (ver.startsWith("13.")) name = "Ventura ";
  else if (ver.startsWith("14.")) name = "Sonoma ";
  else if (ver.startsWith("15.")) name = "Sequoia ";
  else if (ver.startsWith("26.")) name = "Tahoe ";
  else if (ver.startsWith("27.")) name = "Golden Gate ";
  return `macOS ${name}${ver}${build ? ` (${build})` : ""}`;
}

export default function App() {
  const [page, setPage] = useState<NavPage>("overview");
  const [busy, setBusy] = useState(false);
  const [statusLine, setStatusLine] = useState("Ready");
  const [cliExpanded, setCliExpanded] = useState(false);
  const [logs, setLogs] = useState<string[]>([`[init] OpenDarwinBoot Studio v${APP_VERSION} ready.`]);
  const [flashPct, setFlashPct] = useState<number | null>(null);

  const [workspace, setWorkspace] = useState<WorkspaceInfo | null>(null);
  const [profile, setProfile] = useState<HardwareProfile | null>(null);
  const [plan, setPlan] = useState<BuildPlan | null>(null);
  const [espBackups, setEspBackups] = useState<EspBackupInfo[]>([]);
  const [diskSnapshots, setDiskSnapshots] = useState<DiskSnapshotInfo[]>([]);
  const [userBackups, setUserBackups] = useState<MacBackupSummary[]>([]);
  const [backupProgress, setBackupProgress] = useState<string>("");
  const [lastMacBackup, setLastMacBackup] = useState<MacBackupSummary | null>(null);

  // Boot & EFI Builder state
  const [targetMacOS, setTargetMacOS] = useState("tahoe-26");
  const [builderDest, setBuilderDest] = useState<BuilderDest>("usb");
  const [includeRecovery, setIncludeRecovery] = useState(true);
  const [includeVmGpu, setIncludeVmGpu] = useState(true);
  const [bundleOpenCore, setBundleOpenCore] = useState(true);
  const [exportFormat, setExportFormat] = useState<"img" | "iso">("img");
  const [exportFilePath, setExportFilePath] = useState("");
  const [selectedUsbPath, setSelectedUsbPath] = useState("");
  const [lastBuildSummary, setLastBuildSummary] = useState<CompleteInstallerSummary | null>(null);

  // Mac Drives & Popup File Explorer state
  const [drives, setDrives] = useState<TargetDriveInfo[]>([]);
  const [customImagePath, setCustomImagePath] = useState("");
  const [explorerOpen, setExplorerOpen] = useState(false);
  const [explorerTarget, setExplorerTarget] = useState("");
  const [explorerDrive, setExplorerDrive] = useState<TargetDriveInfo | null>(null);
  const [browsePartNum, setBrowsePartNum] = useState(2);
  const [browseVolIdx, setBrowseVolIdx] = useState(0);
  const [browsePath, setBrowsePath] = useState("/");
  const [browseResult, setBrowseResult] = useState<DriveBrowseResult | null>(null);
  const [browseError, setBrowseError] = useState<string | null>(null);
  const [fsFilter, setFsFilter] = useState("");
  const [fsSort, setFsSort] = useState<SortField>("name");
  const [filePreview, setFilePreview] = useState<ApfsFilePreview | null>(null);
  const [previewMode, setPreviewMode] = useState<"text" | "hex">("text");

  // Boot Config & Update Modal state
  const [bootModalDrive, setBootModalDrive] = useState<TargetDriveInfo | null>(null);
  const [espSummary, setEspSummary] = useState<EspBootConfigSummary | null>(null);
  const [editBootArgs, setEditBootArgs] = useState("");
  const [editSmbios, setEditSmbios] = useState("");
  const [editSecureBoot, setEditSecureBoot] = useState("");
  const [editCsr, setEditCsr] = useState("");
  const [repairTargetMacos, setRepairTargetMacos] = useState("sequoia-15");

  // Virtual Machines state
  const [nativeRuntime, setNativeRuntime] = useState<NativeVmRuntime | null>(null);
  const [managedVms, setManagedVms] = useState<ManagedVm[]>([]);
  const [createVmOpen, setCreateVmOpen] = useState(false);
  const [newVmName, setNewVmName] = useState("macOS Tahoe x86_64");
  const [newVmOs, setNewVmOs] = useState("tahoe-26");
  const [newVmArch, setNewVmArch] = useState("auto");
  const [newVmGpu, setNewVmGpu] = useState("reims-vgpu");
  const [newVmCores, setNewVmCores] = useState(8);
  const [newVmRamMb, setNewVmRamMb] = useState(12288);
  const [newVmDiskGb, setNewVmDiskGb] = useState(64);
  const [newVmRes, setNewVmRes] = useState("1920x1080");
  const [newVmBootImg, setNewVmBootImg] = useState("");

  // Advanced Existing VM Editor Modal
  const [advVm, setAdvVm] = useState<ManagedVm | null>(null);
  const [advName, setAdvName] = useState("");
  const [advOs, setAdvOs] = useState("");
  const [advArch, setAdvArch] = useState("x86_64");
  const [advCores, setAdvCores] = useState(8);
  const [advRamMb, setAdvRamMb] = useState(12288);
  const [advRes, setAdvRes] = useState("1920x1080");
  const [advGpu, setAdvGpu] = useState("reims-vgpu");
  const [advSshPort, setAdvSshPort] = useState(10022);
  const [advBootImg, setAdvBootImg] = useState("");
  const [advDiskPath, setAdvDiskPath] = useState("");
  const [advAuxPath, setAdvAuxPath] = useState("");
  const [advCpioPath, setAdvCpioPath] = useState("");
  const [advEcid, setAdvEcid] = useState("");
  const [advExtraArgs, setAdvExtraArgs] = useState("");
  const [vmLogs, setVmLogs] = useState<VmLogSnapshot | null>(null);

  // Developer Lab state
  const [machoPath, setMachoPath] = useState("");
  const [signIdent, setSignIdent] = useState("org.opendarwinboot.signed");
  const [ambrosiaSummary, setAmbrosiaSummary] = useState<AmbrosiaUnpackSummary | null>(null);
  const [mac27Summary, setMac27Summary] = useState<MacOS27ExtractSummary | null>(null);
  const [kcDelta, setKcDelta] = useState<KernelDeltaReport | null>(null);
  const [kextPreflight, setKextPreflight] = useState<KextPreflightReport | null>(null);
  const [xnuKit, setXnuKit] = useState<Xnu27KitSummary | null>(null);
  const [preflightKextPath, setPreflightKextPath] = useState("");
  const [exportBackend, setExportBackend] = useState("proxmox-qemu");

  // Confirmation modal
  const [confirmModal, setConfirmModal] = useState<PendingConfirm | null>(null);
  const [typedConfirm, setTypedConfirm] = useState("");

  function appendLog(msg: string) {
    const ts = new Date().toLocaleTimeString();
    setLogs((prev) => [`[${ts}] ${msg}`, ...prev].slice(0, 150));
  }

  async function refreshWorkspace() {
    try {
      setWorkspace(await invoke<WorkspaceInfo>("cmd_get_workspace_info"));
    } catch (e) {
      appendLog(`Workspace warning: ${String(e)}`);
    }
  }

  async function refreshDrives() {
    setBusy(true);
    try {
      const d = await invoke<TargetDriveInfo[]>("cmd_list_drives");
      setDrives(d);
      const usb = d.find((x) => !x.is_system_disk && x.safe_to_flash);
      if (usb && !selectedUsbPath) setSelectedUsbPath(usb.device_path);
    } catch (e) {
      setStatusLine(`Drive scan error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function refreshVms() {
    try {
      const [rt, vms] = await Promise.all([
        invoke<NativeVmRuntime>("cmd_detect_native_vm_runtime"),
        invoke<ManagedVm[]>("cmd_list_managed_vms"),
      ]);
      setNativeRuntime(rt);
      setManagedVms(vms);
    } catch (e) {
      appendLog(`VM refresh error: ${String(e)}`);
    }
  }

  async function updateDefaultExportPath(os: string, fmt: "img" | "iso") {
    try {
      const p = await invoke<string>("cmd_default_export_path", { targetMacos: os, format: fmt });
      setExportFilePath(p);
    } catch {
      // ignore
    }
  }

  useEffect(() => {
    refreshWorkspace();
    updateDefaultExportPath(targetMacOS, exportFormat);
    const u1 = listen<{ pct: number }>("flash-progress", (e) => {
      setFlashPct(e.payload.pct);
      setStatusLine(`Flashing USB: ${e.payload.pct}%`);
    });
    const u2 = listen<string>("odb-status", (e) => {
      setStatusLine(e.payload);
      appendLog(e.payload);
    });
    const u3 = listen<string>("backup-progress", (e) => {
      setBackupProgress(e.payload || "");
    });
    return () => {
      u1.then((f) => f());
      u2.then((f) => f());
      u3.then((f) => f());
    };
  }, []);

  async function refreshEspBackups() {
    try {
      const list = await invoke<EspBackupInfo[]>("cmd_list_esp_backups");
      setEspBackups(list);
    } catch {
      // ignore
    }
  }

  async function refreshDiskSnapshots() {
    try {
      const list = await invoke<DiskSnapshotInfo[]>("cmd_list_disk_snapshots");
      setDiskSnapshots(list);
    } catch {
      // ignore
    }
  }

  async function refreshUserBackups() {
    try {
      const list = await invoke<MacBackupSummary[]>("cmd_list_macos_user_backups");
      setUserBackups(list);
    } catch {
      // ignore
    }
  }

  async function runDisableFastStartup() {
    setBusy(true);
    try {
      const msg = await invoke<string>("cmd_disable_windows_fast_startup");
      setStatusLine(msg);
      appendLog(msg);
      if (profile) {
        setProfile({ ...profile, windows_fast_startup_enabled: false });
      }
    } catch (e) {
      setStatusLine(`Fast Startup error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runBackupEsp(drive: TargetDriveInfo) {
    setBusy(true);
    try {
      const bkp = await invoke<EspBackupInfo>("cmd_backup_esp", { devicePath: drive.device_path });
      await refreshEspBackups();
      setStatusLine(`Backed up ${bkp.bootloader_kind} (${bkp.file_count} files) from ${drive.model}`);
    } catch (e) {
      setStatusLine(`EFI backup error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  function promptRestoreEsp(backup: EspBackupInfo, targetDev: string) {
    requestConfirm({
      severity: "warn",
      title: `Restore ${backup.bootloader_kind} Backup onto ${targetDev}?`,
      description:
        "Restores the saved EFI bootloader backup onto the drive's EFI System Partition. Existing EFI is renamed to EFI.odb-backup-* first; APFS macOS data is untouched.",
      details: [
        `Backup: ${backup.id} (${backup.bootloader_kind}, ${backup.file_count} files)`,
        `Target Drive: ${targetDev}`,
      ],
      confirmLabel: "Restore Bootloader Backup",
      onConfirm: async () => {
        setBusy(true);
        try {
          await invoke("cmd_restore_esp", {
            devicePath: targetDev,
            backupDir: backup.backup_dir,
          });
          setStatusLine(`Restored ${backup.bootloader_kind} onto ${targetDev}`);
        } catch (e) {
          setStatusLine(`Restore error: ${String(e)}`);
          appendLog(String(e));
        } finally {
          setBusy(false);
        }
      },
    });
  }

  function promptBackupMacos(drive: TargetDriveInfo, mode: "user_data" | "raw_esp" | "raw_disk" | "smart_disk") {
    requestConfirm({
      severity: "warn",
      title:
        mode === "user_data"
          ? `Back Up macOS User Data from ${drive.model}?`
          : mode === "smart_disk"
            ? `Create Smart Disk Snapshot (.odbimg) of ${drive.model}?`
            : mode === "raw_disk"
              ? `Create Full Raw Disk Snapshot (.img) of ${drive.model} (${fmtBytes(drive.size_bytes)})?`
              : `Create Raw EFI Partition Snapshot (.img) of ${drive.model}?`,
      description:
        mode === "user_data"
          ? "Read-only APFS backup of /Users home directories (Desktop, Documents, Downloads, dotfiles, Clover/EFI backups) + SystemVersion.plist into your Studio backups folder."
          : mode === "smart_disk"
            ? "APFS-aware sparse + multi-core compressed rollback snapshot (.odbimg). Reads the APFS Space Manager bitmap to skip unallocated free space completely and CRC32-verifies every chunk — typically 5x–15x smaller and faster than a full raw copy."
            : mode === "raw_disk"
              ? "Streams a complete uncompressed sector-by-sector snapshot (.img) of the entire physical drive."
              : "Creates an exact sector-by-sector .img snapshot of the drive's FAT32 EFI System Partition in your Studio backups folder.",
      details: [
        `Source Drive: ${drive.device_path} (${drive.model}, ${fmtBytes(drive.size_bytes)})`,
        `Mode: ${
          mode === "user_data"
            ? "APFS User Data & Configs (read-only)"
            : mode === "smart_disk"
              ? "Smart APFS Sparse + Compressed .odbimg Snapshot (1-click restorable)"
              : mode === "raw_disk"
                ? "Full Disk Uncompressed Raw .img Snapshot"
                : "Raw ESP .img snapshot (read-only)"
        }`,
      ],
      confirmLabel:
        mode === "smart_disk"
          ? "Start Smart Snapshot"
          : mode === "raw_disk"
            ? "Start Full Raw Snapshot"
            : "Start Backup",
      onConfirm: async () => {
        setBusy(true);
        try {
          const sum = await invoke<MacBackupSummary>("cmd_backup_macos", {
            devicePath: drive.device_path,
            mode,
            destDir: null,
          });
          setLastMacBackup(sum);
          await refreshDiskSnapshots();
          await refreshUserBackups();
          setStatusLine(`Backup saved (${fmtBytes(sum.total_bytes)}) -> ${sum.backup_path}`);
        } catch (e) {
          setStatusLine(`macOS backup error: ${String(e)}`);
          appendLog(String(e));
        } finally {
          setBusy(false);
          setBackupProgress("");
        }
      },
    });
  }

  function promptRestoreDiskSnapshot(snap: DiskSnapshotInfo, targetDev: string) {
    requestConfirm({
      severity: "danger",
      title: `Restore Disk Snapshot onto ${targetDev}?`,
      description:
        "Writes every CRC32-verified block from this snapshot back onto the target physical drive, reverting EFI and macOS APFS to the exact point-in-time state when the snapshot was taken. Host system disks are unconditionally blocked.",
      details: [
        `Snapshot: ${snap.id} (${snap.format.toUpperCase()}, ${fmtBytes(snap.snapshot_size_bytes)} on disk -> ${fmtBytes(snap.disk_size_bytes)} drive)`,
        `Target Drive: ${targetDev}`,
        `File: ${snap.snapshot_path}`,
      ],
      requireTypedPhrase: "RESTORE",
      confirmLabel: "Restore Disk Snapshot",
      onConfirm: async () => {
        setBusy(true);
        try {
          const res = await invoke<DiskRestoreSummary>("cmd_restore_disk_snapshot", {
            devicePath: targetDev,
            snapshotPath: snap.snapshot_path,
          });
          setStatusLine(
            `Restored ${fmtBytes(res.bytes_written)} (${res.chunks_restored} chunks) onto ${res.device_path} in ${res.elapsed_secs.toFixed(1)}s`
          );
          await refreshDrives();
        } catch (e) {
          setStatusLine(`Disk restore error: ${String(e)}`);
          appendLog(String(e));
        } finally {
          setBusy(false);
          setBackupProgress("");
        }
      },
    });
  }

  function promptDeleteDiskSnapshot(snap: DiskSnapshotInfo) {
    const osBadge = formatMacosBadge(snap.macos_version, snap.macos_build) || snap.macos_summary || "Unknown macOS";
    requestConfirm({
      severity: "danger",
      title: `Delete Disk Snapshot (${fmtBytes(snap.snapshot_size_bytes)})?`,
      description:
        "Permanently removes this disk rollback snapshot file and its metadata manifest from your Studio backups folder. This cannot be undone.",
      details: [
        `Snapshot ID: ${snap.id}`,
        `Drive / OS: ${snap.drive_model} · ${osBadge}`,
        `Created: ${fmtEpoch(snap.created_at_epoch)}`,
        `Space to free: ${fmtBytes(snap.snapshot_size_bytes)}`,
        `File: ${snap.snapshot_path}`,
      ],
      confirmLabel: "Delete Snapshot",
      onConfirm: async () => {
        setBusy(true);
        try {
          const freed = await invoke<number>("cmd_delete_disk_snapshot", {
            snapshotPath: snap.snapshot_path,
          });
          await refreshDiskSnapshots();
          setStatusLine(`Deleted snapshot ${snap.id} (freed ${fmtBytes(freed)})`);
        } catch (e) {
          setStatusLine(`Delete snapshot error: ${String(e)}`);
          appendLog(String(e));
        } finally {
          setBusy(false);
        }
      },
    });
  }

  function promptDeleteEspBackup(backup: EspBackupInfo) {
    requestConfirm({
      severity: "danger",
      title: `Delete ${backup.bootloader_kind} Bootloader Backup?`,
      description:
        "Permanently removes this saved EFI bootloader backup folder from your Studio backups directory. This cannot be undone.",
      details: [
        `Backup ID: ${backup.id}`,
        `Drive / Bootloader: ${backup.drive_model} · ${backup.bootloader_kind}${backup.smbios_model ? ` (${backup.smbios_model})` : ""}`,
        `Created: ${fmtEpoch(backup.created_at_epoch)}`,
        `Contents: ${backup.file_count} files (${fmtBytes(backup.total_bytes)})`,
        `Folder: ${backup.backup_dir}`,
      ],
      confirmLabel: "Delete Bootloader Backup",
      onConfirm: async () => {
        setBusy(true);
        try {
          const freed = await invoke<number>("cmd_delete_esp_backup", {
            backupId: backup.id,
          });
          await refreshEspBackups();
          setStatusLine(`Deleted EFI backup ${backup.id} (freed ${fmtBytes(freed)})`);
        } catch (e) {
          setStatusLine(`Delete EFI backup error: ${String(e)}`);
          appendLog(String(e));
        } finally {
          setBusy(false);
        }
      },
    });
  }

  function promptDeleteUserBackup(bkp: MacBackupSummary) {
    requestConfirm({
      severity: "danger",
      title: `Delete macOS User Data Backup (${fmtBytes(bkp.total_bytes)})?`,
      description:
        "Permanently deletes this exported macOS user-data backup folder from your Studio backups directory. This cannot be undone.",
      details: [
        `Backup ID: ${bkp.id}`,
        `Source Drive: ${bkp.drive_model} (${bkp.device_path})`,
        `Created: ${fmtEpoch(bkp.created_at_epoch)}`,
        `Contents: ${bkp.files_copied} files (${fmtBytes(bkp.total_bytes)})`,
        `Folder: ${bkp.backup_path}`,
      ],
      confirmLabel: "Delete User Backup",
      onConfirm: async () => {
        setBusy(true);
        try {
          const freed = await invoke<number>("cmd_delete_macos_user_backup", {
            backupId: bkp.id,
          });
          await refreshUserBackups();
          setStatusLine(`Deleted user backup ${bkp.id} (freed ${fmtBytes(freed)})`);
        } catch (e) {
          setStatusLine(`Delete user backup error: ${String(e)}`);
          appendLog(String(e));
        } finally {
          setBusy(false);
        }
      },
    });
  }

  useEffect(() => {
    if (page === "vms") refreshVms();
    if (page === "drives") {
      if (drives.length === 0) refreshDrives();
      refreshEspBackups();
      refreshDiskSnapshots();
      refreshUserBackups();
    }
    if (page === "builder" && drives.length === 0) refreshDrives();
  }, [page]);

  useEffect(() => {
    updateDefaultExportPath(targetMacOS, exportFormat);
    if (profile) {
      invoke<BuildPlan>("cmd_solve_plan", { targetMacos: targetMacOS, catalogPath: null })
        .then((b) => setPlan(b))
        .catch(() => {});
    }
  }, [targetMacOS, exportFormat]);

  function requestConfirm(cfg: PendingConfirm) {
    setTypedConfirm("");
    setConfirmModal(cfg);
  }

  async function executeConfirmed() {
    if (!confirmModal) return;
    const fn = confirmModal.onConfirm;
    setConfirmModal(null);
    setTypedConfirm("");
    await fn();
  }

  async function runScanMachine() {
    setBusy(true);
    try {
      const p = await invoke<HardwareProfile>("cmd_probe_host");
      setProfile(p);
      const b = await invoke<BuildPlan>("cmd_solve_plan", {
        targetMacos: targetMacOS,
        catalogPath: null,
      });
      setPlan(b);
      setStatusLine(`Detected ${p.hostname} → ${b.recommended_smbios}`);
    } catch (e) {
      setStatusLine(`Scan error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runRelaunchAdmin() {
    try {
      await invoke<string>("cmd_relaunch_as_admin");
    } catch (e) {
      setStatusLine(String(e));
      appendLog(String(e));
    }
  }

  // Boot & EFI Builder actions
  async function runBuildEfiOnly() {
    setBusy(true);
    try {
      await invoke("cmd_synthesize_efi", {
        targetMacos: targetMacOS,
        outputDir: null,
        lpcScope: null,
        bundleOpencore: bundleOpenCore,
        cacheDir: null,
      });
      if (includeVmGpu) {
        await invoke("cmd_inject_vm_gpu_kexts", { efiDir: null }).catch(() => null);
      }
      await refreshWorkspace();
      setStatusLine("OpenCore EFI synthesized & validated.");
    } catch (e) {
      setStatusLine(`EFI error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  function promptSavePortableImage() {
    requestConfirm({
      severity: "warn",
      title: `Build & Save Bootable .${exportFormat.toUpperCase()} for Rufus / Later?`,
      description:
        "Synthesizes hardware-matched OpenCore 1.0.8 EFI + ACPI patches + kexts" +
        (includeRecovery ? " + Apple macOS Recovery (~700 MB)" : "") +
        " and packages everything into a single self-contained UEFI boot image you can write anytime with Rufus (DD Mode) or OpenDarwinBoot.",
      details: [
        `Target macOS: ${targetMacOS}`,
        `Include macOS Recovery Installer: ${includeRecovery ? "Yes (~700 MB download)" : "No (EFI only)"}`,
        `Include x86_64 Metal VM GPU Kexts: ${includeVmGpu ? "Yes" : "No"}`,
        `Output File: ${exportFilePath}`,
      ],
      confirmLabel: `Build & Save .${exportFormat.toUpperCase()}`,
      onConfirm: async () => {
        setBusy(true);
        try {
          const sum = await invoke<CompleteInstallerSummary>("cmd_build_complete_installer", {
            targetMacos: targetMacOS,
            includeRecovery,
            includeVmGpuKexts: includeVmGpu,
            outputImagePath: exportFilePath,
            flashDevicePath: null,
            allowMacosDrive: false,
          });
          setLastBuildSummary(sum);
          await refreshWorkspace();
        } catch (e) {
          setStatusLine(`Build error: ${String(e)}`);
          appendLog(String(e));
        } finally {
          setBusy(false);
        }
      },
    });
  }

  function promptBuildAndFlashUsb() {
    const drive = drives.find((d) => d.device_path === selectedUsbPath);
    if (!drive) {
      setStatusLine("Select a removable USB drive first.");
      return;
    }
    const isMacNonUsb = !drive.is_removable_usb && drive.has_macos_partitions;
    requestConfirm({
      severity: "danger",
      title: `Build Complete macOS Installer & ERASE ${drive.model}?`,
      description:
        "This synthesizes your hardware-matched OpenCore EFI, downloads macOS Recovery (if checked), builds the full UEFI boot image, and PERMANENTLY ERASES & FLASHES the selected drive.",
      details: [
        `Target USB Drive: ${drive.device_path} — ${drive.model} (${fmtBytes(drive.size_bytes)}, ${drive.bus_type})`,
        `Target macOS: ${targetMacOS}`,
        `Include macOS Recovery OS: ${includeRecovery ? "Yes (~700 MB)" : "No (EFI only)"}`,
        `Elevation: ${workspace?.is_elevated ? "Administrator active" : "Requires Administrator (UAC)"}`,
      ],
      requireTypedPhrase: "ERASE",
      confirmLabel: "Build & Flash USB Drive",
      onConfirm: async () => {
        setBusy(true);
        setFlashPct(0);
        try {
          const sum = await invoke<CompleteInstallerSummary>("cmd_build_complete_installer", {
            targetMacos: targetMacOS,
            includeRecovery,
            includeVmGpuKexts: includeVmGpu,
            outputImagePath: null,
            flashDevicePath: drive.device_path,
            allowMacosDrive: isMacNonUsb,
          });
          setLastBuildSummary(sum);
          await refreshWorkspace();
        } catch (e) {
          setStatusLine(`Flash error: ${String(e)}`);
          appendLog(String(e));
        } finally {
          setBusy(false);
          setFlashPct(null);
        }
      },
    });
  }

  // Popup File Explorer actions
  async function openDriveExplorer(drive: TargetDriveInfo) {
    setExplorerDrive(drive);
    setExplorerTarget(drive.device_path);
    setExplorerOpen(true);
    setFilePreview(null);
    setBrowseResult(null);
    setBrowseError(null);
    setFsFilter("");
    const firstMac = drive.partitions.find((p) => p.is_macos);
    const firstEfi = drive.partitions.find((p) => p.is_efi);
    const part = firstMac?.partition_number ?? firstEfi?.partition_number ?? 1;
    await runBrowse(drive.device_path, part, null, "/");
  }

  async function openImageExplorer(imgPath: string) {
    if (!imgPath.trim()) return;
    setExplorerDrive(null);
    setExplorerTarget(imgPath.trim());
    setExplorerOpen(true);
    setFilePreview(null);
    setBrowseResult(null);
    setBrowseError(null);
    setFsFilter("");
    await runBrowse(imgPath.trim(), 2, null, "/");
  }

  async function runBrowse(target: string, partNum: number, volIdx: number | null, dirPath: string) {
    setBusy(true);
    setFilePreview(null);
    setBrowseError(null);
    try {
      const br = await invoke<DriveBrowseResult>("cmd_browse_drive", {
        devicePath: target,
        partitionNumber: partNum,
        volumeIndex: volIdx,
        path: dirPath,
      });
      setBrowsePartNum(partNum);
      if (br.selected_volume_index !== undefined && br.selected_volume_index !== null) {
        setBrowseVolIdx(br.selected_volume_index);
      } else if (volIdx !== null) {
        setBrowseVolIdx(volIdx);
      } else if (br.apfs_container?.volumes?.length) {
        const matched = br.apfs_container.volumes.find(
          (v) => br.filesystem_kind === `APFS (${v.name} — ${v.role})`,
        );
        setBrowseVolIdx(matched ? matched.index : 0);
      } else {
        setBrowseVolIdx(0);
      }
      setBrowsePath(dirPath);
      setBrowseResult(br);
    } catch (e) {
      setBrowseError(String(e));
      appendLog(`Browse error: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function runReadFile(target: string, partNum: number, volIdx: number, fullPath: string) {
    setBusy(true);
    try {
      const fp = await invoke<ApfsFilePreview>("cmd_read_drive_file", {
        devicePath: target,
        partitionNumber: partNum,
        volumeIndex: volIdx,
        filePath: fullPath,
      });
      setFilePreview(fp);
      setPreviewMode(fp.is_binary ? "hex" : "text");
    } catch (e) {
      setStatusLine(`Read error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runExportFile(target: string, partNum: number, volIdx: number, fullPath: string) {
    setBusy(true);
    try {
      const msg = await invoke<string>("cmd_export_drive_file", {
        devicePath: target,
        partitionNumber: partNum,
        volumeIndex: volIdx,
        filePath: fullPath,
      });
      setStatusLine(msg);
    } catch (e) {
      setStatusLine(`Export error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runExportFolder(target: string, partNum: number, volIdx: number, folderPath: string) {
    setBusy(true);
    try {
      const msg = await invoke<string>("cmd_export_drive_folder", {
        devicePath: target,
        partitionNumber: partNum,
        volumeIndex: volIdx,
        folderPath,
      });
      setStatusLine(msg);
    } catch (e) {
      setStatusLine(`Folder export error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  // Boot Config & Update Modal actions
  async function openBootConfigModal(drive: TargetDriveInfo) {
    setBootModalDrive(drive);
    setEspSummary(null);
    setBusy(true);
    try {
      const esp = await invoke<EspBootConfigSummary>("cmd_inspect_esp", {
        devicePath: drive.device_path,
      });
      setEspSummary(esp);
      setEditBootArgs(esp.boot_args ?? "");
      setEditSmbios(esp.smbios_model ?? "");
      setEditSecureBoot(esp.secure_boot_model ?? "");
      setEditCsr(esp.csr_active_config_b64 ?? "");

      // Auto-detect installed macOS version on APFS partition so Repair EFI defaults to the matching OS kext set
      const macPart = drive.partitions.find((p) => p.is_macos);
      if (macPart) {
        try {
          const br = await invoke<DriveBrowseResult>("cmd_browse_drive", {
            devicePath: drive.device_path,
            partitionNumber: macPart.partition_number,
            volumeIndex: null,
            path: "/",
          });
          const ver = br.apfs_container?.volumes.find((v) => v.detected_macos_version)?.detected_macos_version;
          if (ver) {
            if (ver.startsWith("10.15")) setRepairTargetMacos("catalina-10.15");
            else if (ver.startsWith("11.")) setRepairTargetMacos("bigsur-11");
            else if (ver.startsWith("12.")) setRepairTargetMacos("monterey-12.7");
            else if (ver.startsWith("13.")) setRepairTargetMacos("ventura-13.6");
            else if (ver.startsWith("14.")) setRepairTargetMacos("sonoma-14");
            else if (ver.startsWith("15.")) setRepairTargetMacos("sequoia-15");
            else if (ver.startsWith("26.")) setRepairTargetMacos("tahoe-26");
            else if (ver.startsWith("27.")) setRepairTargetMacos("goldengate-27");
          }
        } catch {
          // Non-fatal if unprivileged
        }
      }
    } catch (e) {
      appendLog(`ESP inspect error: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  function promptSaveBootConfig(drive: TargetDriveInfo) {
    requestConfirm({
      severity: "warn",
      title: `Save OpenCore config.plist on ${drive.model}?`,
      description:
        "Backs up EFI/OC/config.plist on the drive's EFI partition before writing your changes. macOS APFS data is untouched.",
      details: [
        `Drive: ${drive.device_path}`,
        `boot-args: ${editBootArgs || "(unchanged)"}`,
        `SMBIOS: ${editSmbios || "(unchanged)"}`,
        `SecureBootModel: ${editSecureBoot || "(unchanged)"}`,
      ],
      confirmLabel: "Backup & Save config.plist",
      onConfirm: async () => {
        setBusy(true);
        try {
          await invoke("cmd_edit_boot_config", {
            devicePath: drive.device_path,
            bootArgs: editBootArgs,
            smbiosModel: editSmbios,
            secureBootModel: editSecureBoot,
            csrActiveConfigB64: editCsr,
          });
          await openBootConfigModal(drive);
        } catch (e) {
          setStatusLine(`Save error: ${String(e)}`);
          appendLog(String(e));
        } finally {
          setBusy(false);
        }
      },
    });
  }

  function promptRepairDriveEfi(drive: TargetDriveInfo) {
    requestConfirm({
      severity: "warn",
      title: `Repair / Update EFI on ${drive.model} for ${repairTargetMacos}?`,
      description:
        "Synthesizes a hardware-matched OpenCore 1.0.8 EFI for this computer and chosen macOS release, backs up the existing EFI, and installs safely without touching APFS partitions.",
      details: [`Drive: ${drive.device_path} (${drive.model})`, `Target macOS: ${repairTargetMacos}`],
      confirmLabel: "Synthesize & Install EFI",
      onConfirm: async () => {
        setBusy(true);
        try {
          await invoke("cmd_repair_drive_efi", {
            devicePath: drive.device_path,
            targetMacos: repairTargetMacos,
          });
          await refreshWorkspace();
          await openBootConfigModal(drive);
        } catch (e) {
          setStatusLine(`Repair error: ${String(e)}`);
          appendLog(String(e));
        } finally {
          setBusy(false);
        }
      },
    });
  }

  // VM Manager actions
  async function runCreateVm() {
    if (!newVmName.trim()) return;
    setBusy(true);
    try {
      await invoke<ManagedVm>("cmd_create_managed_vm", {
        req: {
          name: newVmName.trim(),
          macos_version: newVmOs,
          arch: newVmArch,
          gpu_mode: newVmGpu,
          cpu_cores: Number(newVmCores) || 8,
          memory_mb: Number(newVmRamMb) || 12288,
          disk_gb: Number(newVmDiskGb) || 64,
          resolution: newVmRes,
          boot_img_path: newVmBootImg.trim() || null,
          existing_disk_path: null,
          existing_aux_path: null,
          existing_cpio_path: null,
          existing_ecid: null,
        },
      });
      setCreateVmOpen(false);
      await refreshVms();
    } catch (e) {
      setStatusLine(`Create VM error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  function openAdvancedVmEditor(vm: ManagedVm) {
    setAdvVm(vm);
    setAdvName(vm.name);
    setAdvOs(vm.macos_version);
    setAdvArch(vm.arch);
    setAdvCores(vm.cpu_cores);
    setAdvRamMb(vm.memory_mb);
    setAdvRes(vm.resolution);
    setAdvGpu(vm.gpu_mode);
    setAdvSshPort(vm.ssh_port);
    setAdvBootImg(vm.boot_img_path ?? "");
    setAdvDiskPath(vm.disk_path);
    setAdvAuxPath(vm.aux_path ?? "");
    setAdvCpioPath(vm.config_cpio_path ?? "");
    setAdvEcid(vm.ecid ?? "");
    setAdvExtraArgs((vm.extra_qemu_args ?? []).join(" "));
  }

  async function saveAdvancedVmConfig() {
    if (!advVm) return;
    setBusy(true);
    try {
      await invoke<ManagedVm>("cmd_update_vm_config", {
        req: {
          vm_id: advVm.id,
          name: advName,
          macos_version: advOs,
          arch: advArch,
          cpu_cores: Number(advCores) || 8,
          memory_mb: Number(advRamMb) || 12288,
          resolution: advRes,
          gpu_mode: advGpu,
          ssh_port: Number(advSshPort) || 10022,
          boot_img_path: advBootImg,
          disk_path: advDiskPath,
          aux_path: advAuxPath,
          config_cpio_path: advCpioPath,
          ecid: advEcid,
          extra_qemu_args: advExtraArgs,
        },
      });
      setAdvVm(null);
      await refreshVms();
    } catch (e) {
      setStatusLine(`Update VM error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runStartVm(vm: ManagedVm) {
    setBusy(true);
    try {
      await invoke<ManagedVm>("cmd_start_managed_vm", { vmId: vm.id });
      await refreshVms();
    } catch (e) {
      setStatusLine(`Launch error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runStopVm(vm: ManagedVm) {
    setBusy(true);
    try {
      await invoke<ManagedVm>("cmd_stop_managed_vm", { vmId: vm.id });
      await refreshVms();
    } catch (e) {
      setStatusLine(`Stop error: ${String(e)}`);
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runViewVmLogs(vm: ManagedVm) {
    setBusy(true);
    try {
      setVmLogs(await invoke<VmLogSnapshot>("cmd_read_vm_logs", { vmId: vm.id }));
    } catch (e) {
      setStatusLine(`Log error: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  function promptDeleteVm(vm: ManagedVm) {
    requestConfirm({
      severity: "danger",
      title: `Delete '${vm.name}'?`,
      description: "Stops the VM and permanently deletes its virtual disk directory in your workspace.",
      details: [`VM: ${vm.id} (${vm.macos_version})`, `Path: ${vm.vm_dir}`],
      requireTypedPhrase: "DELETE",
      confirmLabel: "Delete VM & Disk",
      onConfirm: async () => {
        setBusy(true);
        try {
          await invoke("cmd_delete_managed_vm", { vmId: vm.id, deleteFiles: true });
          await refreshVms();
        } catch (e) {
          setStatusLine(`Delete error: ${String(e)}`);
        } finally {
          setBusy(false);
        }
      },
    });
  }

  // Developer Lab actions
  async function runInspectMacho() {
    if (!machoPath.trim()) return;
    setBusy(true);
    try {
      const res = await invoke("cmd_inspect_macho", { path: machoPath.trim() });
      appendLog(JSON.stringify(res, null, 2));
      setCliExpanded(true);
    } catch (e) {
      setStatusLine(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runInspectAmbrosia() {
    setBusy(true);
    try {
      setAmbrosiaSummary(await invoke<AmbrosiaUnpackSummary>("cmd_inspect_ambrosia", { path: null }));
    } catch (e) {
      setStatusLine(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runAnalyzeMacos27() {
    setBusy(true);
    try {
      setMac27Summary(await invoke<MacOS27ExtractSummary>("cmd_analyze_macos27", { ipswUrl: null }));
    } catch (e) {
      setStatusLine(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runExportVmScript() {
    setBusy(true);
    try {
      const res = await invoke("cmd_export_vm_bundle", {
        vmName: "opendarwin-macos",
        backend: exportBackend,
        targetMacos: targetMacOS,
        cpuCores: 8,
        memoryMb: 12288,
        diskGb: 64,
        gpuBdf: null,
      });
      appendLog(JSON.stringify(res, null, 2));
      setCliExpanded(true);
    } catch (e) {
      setStatusLine(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runX86DiffKc() {
    setBusy(true);
    try {
      setKcDelta(await invoke<KernelDeltaReport>("cmd_x86_diff_kc", { baselinePath: null, targetPath: null }));
    } catch (e) {
      setStatusLine(String(e));
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runX86PreflightKext() {
    setBusy(true);
    try {
      setKextPreflight(
        await invoke<KextPreflightReport>("cmd_x86_preflight_kext", {
          kextPath: preflightKextPath.trim() || null,
          kernelcachePath: null,
        })
      );
    } catch (e) {
      setStatusLine(String(e));
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runX86GenerateKit() {
    setBusy(true);
    try {
      setXnuKit(await invoke<Xnu27KitSummary>("cmd_x86_generate_kit", { outputDir: null }));
    } catch (e) {
      setStatusLine(String(e));
      appendLog(String(e));
    } finally {
      setBusy(false);
    }
  }

  const isBrowsingApfs = browseResult?.filesystem_kind?.startsWith("APFS") ?? false;
  const filteredEntries = (browseResult?.entries ?? [])
    .filter((e) => !fsFilter.trim() || e.name.toLowerCase().includes(fsFilter.trim().toLowerCase()))
    .sort((a, b) => {
      if (a.kind === "dir" && b.kind !== "dir") return -1;
      if (a.kind !== "dir" && b.kind === "dir") return 1;
      if (fsSort === "size") return (b.size_bytes ?? 0) - (a.size_bytes ?? 0);
      if (fsSort === "kind") return a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name);
      return a.name.localeCompare(b.name);
    });

  const breadcrumbs = browsePath
    .split("/")
    .filter(Boolean)
    .reduce<{ label: string; full: string }[]>(
      (acc, seg) => {
        const prev = acc[acc.length - 1].full;
        acc.push({ label: seg, full: prev === "/" ? `/${seg}` : `${prev}/${seg}` });
        return acc;
      },
      [{ label: "/", full: "/" }]
    );

  const confirmDisabled =
    confirmModal?.requireTypedPhrase !== undefined &&
    typedConfirm.trim().toUpperCase() !== confirmModal.requireTypedPhrase;

  const pageMeta: Record<NavPage, { title: string; sub: string }> = {
    overview: { title: "Overview", sub: "Hardware telemetry, compatibility & quick actions" },
    builder: { title: "Boot & EFI Builder", sub: "Build OpenCore EFI + macOS installer directly to USB or Rufus .img / .iso" },
    drives: { title: "Mac Drives", sub: "Browse APFS/EFI filesystems, edit boot configs & repair macOS drives" },
    vms: { title: "Virtual Machines", sub: "Create, configure & run native desktop GUI macOS VMs with Vulkan Metal GPU" },
    lab: { title: "Developer Lab", sub: "Mach-O inspection, Ambrosia firmware unpacker & IPSW research tools" },
  };

  return (
    <div className="app-shell">
      {/* Sleek Navigation Sidebar */}
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-mark">OD</div>
          <div className="brand-text">
            <strong>OpenDarwinBoot</strong>
            <span>Studio v{APP_VERSION}</span>
          </div>
        </div>

        <div className="nav-section">Workspace</div>
        <button className={`nav-btn ${page === "overview" ? "active" : ""}`} onClick={() => setPage("overview")}>
          <span className="nav-icon">◎</span> Overview
        </button>
        <button className={`nav-btn ${page === "builder" ? "active" : ""}`} onClick={() => setPage("builder")}>
          <span className="nav-icon">⚡</span> Boot &amp; EFI Builder
        </button>
        <button className={`nav-btn ${page === "drives" ? "active" : ""}`} onClick={() => setPage("drives")}>
          <span className="nav-icon">▤</span> Mac Drives
        </button>
        <button className={`nav-btn ${page === "vms" ? "active" : ""}`} onClick={() => setPage("vms")}>
          <span className="nav-icon">▣</span> Virtual Machines
        </button>

        <div className="nav-section">Advanced</div>
        <button className={`nav-btn ${page === "lab" ? "active" : ""}`} onClick={() => setPage("lab")}>
          <span className="nav-icon">⌘</span> Developer Lab
        </button>

        <div className="sidebar-footer">
          {workspace && (
            <>
              <div className="ws-dots">
                <span className={`pill ${workspace.has_efi ? "ok" : ""}`}>EFI</span>
                <span className={`pill ${workspace.has_recovery ? "ok" : ""}`}>Recovery</span>
                <span className={`pill ${workspace.has_image ? "ok" : ""}`}>Image</span>
                <span className={`pill ${workspace.is_elevated ? "ok" : "warn"}`}>
                  {workspace.is_elevated ? "Admin" : "Standard"}
                </span>
              </div>
              {!workspace.is_elevated && (
                <button className="btn warn sm" style={{ width: "100%" }} onClick={runRelaunchAdmin}>
                  Relaunch as Admin
                </button>
              )}
            </>
          )}
        </div>
      </aside>

      {/* Right Main Area */}
      <div className="workspace">
        <header className="topbar">
          <div className="topbar-title">
            <h1>{pageMeta[page].title}</h1>
            <p>{pageMeta[page].sub}</p>
          </div>
          <div className="row">
            <div className="status-chip" title={statusLine}>
              <span className={`status-dot ${busy ? "busy" : ""}`} />
              <span>{flashPct !== null ? `Flashing ${flashPct}%` : statusLine}</span>
            </div>
            <button className="btn secondary sm" onClick={runScanMachine} disabled={busy}>
              {busy ? "Working…" : "Scan Machine"}
            </button>
          </div>
        </header>

        <div className="content">
          {profile?.windows_fast_startup_enabled && (
            <div className="alert-bar warn" style={{ marginBottom: 14 }}>
              <div style={{ flex: 1 }}>
                <strong>Windows Fast Startup Enabled (Intel Wi-Fi Radio Lock Risk)</strong>
                <div style={{ fontSize: 12, color: "var(--muted)", marginTop: 3 }}>
                  Windows Fast Startup (<code>HiberbootEnabled=1</code>) leaves Intel CNVi Wi-Fi cards (AC-9560 / AX201 / AX211) locked across shutdowns so macOS Wi-Fi stays stuck Off. Disable it here, then do one full power-off (10s power drain) before booting macOS.
                </div>
              </div>
              <button className="btn warn sm" onClick={runDisableFastStartup} disabled={busy}>
                Disable Fast Startup
              </button>
            </div>
          )}
          {/* PAGE 1: OVERVIEW */}
          {page === "overview" && (
            <>
              <div className="grid-3">
                <button className="action-tile" onClick={() => setPage("builder")}>
                  <div className="tile-icon">⚡</div>
                  <strong>Create Boot USB or ISO</strong>
                  <span>Build hardware-matched OpenCore EFI + macOS Recovery directly to USB or save a Rufus-ready .img / .iso.</span>
                </button>
                <button className="action-tile" onClick={() => setPage("drives")}>
                  <div className="tile-icon">▤</div>
                  <strong>Browse &amp; Manage Mac Drives</strong>
                  <span>Open a full APFS &amp; EFI file explorer, edit config.plist, or repair/update EFI for macOS upgrades.</span>
                </button>
                <button className="action-tile" onClick={() => setPage("vms")}>
                  <div className="tile-icon">▣</div>
                  <strong>Run macOS Virtual Machines</strong>
                  <span>Launch native desktop GUI VMs (Monterey through Golden Gate 27) with Vulkan Metal GPU acceleration.</span>
                </button>
              </div>

              <div className="grid-2">
                <div className="card">
                  <div className="card-header">
                    <h2>Host Hardware Profile</h2>
                    <button className="btn sm" onClick={runScanMachine} disabled={busy}>
                      {profile ? "Rescan" : "Scan Now"}
                    </button>
                  </div>
                  {profile ? (
                    <div style={{ fontSize: 13, lineHeight: 1.65 }}>
                      <div><strong>{profile.hostname}</strong> · {profile.os_host} ({profile.arch})</div>
                      <div style={{ color: "var(--muted)" }}>{profile.board.manufacturer} {profile.board.product} · BIOS {profile.board.bios_version}</div>
                      {profile.cpu.map((c, idx) => (
                        <div key={idx} style={{ marginTop: 8 }}>
                          <div>{c.name} ({c.cores}C / {c.logical_processors}T)</div>
                          <span className={`pill ${c.has_avx2 ? "ok" : "warn"}`}>AVX2: {c.has_avx2 ? "Yes" : "No"}</span>
                          <span className={`pill ${c.has_avx512 ? "ok" : ""}`}>AVX-512: {c.has_avx512 ? "Yes" : "No"}</span>
                        </div>
                      ))}
                    </div>
                  ) : (
                    <p className="subtitle" style={{ marginBottom: 0 }}>
                      Click <strong>Scan Now</strong> to detect your CPU, motherboard, ACPI tables, and GPUs so OpenDarwinBoot can tailor your OpenCore EFI and VM settings automatically.
                    </p>
                  )}
                </div>

                <div className="card">
                  <div className="card-header">
                    <h2>Detected GPUs &amp; Target Plan</h2>
                    <select value={targetMacOS} onChange={(e) => setTargetMacOS(e.target.value)} style={{ padding: "5px 9px", fontSize: 12 }}>
                      {MACOS_RELEASES.map((r) => (
                        <option key={r.value} value={r.value}>{r.label}</option>
                      ))}
                    </select>
                  </div>
                  {profile?.gpus.map((g, i) => (
                    <div key={i} style={{ fontSize: 13, marginBottom: 6 }}>
                      <strong>{g.name}</strong> <span style={{ color: "var(--muted)" }}>({g.vendor_id}:{g.device_id})</span>
                    </div>
                  ))}
                  {plan ? (
                    <div style={{ marginTop: 10 }}>
                      <span className="pill ok">SMBIOS: {plan.recommended_smbios}</span>
                      {plan.required_kexts.map((k) => (
                        <span className="pill mac" key={k}>{k}</span>
                      ))}
                    </div>
                  ) : (
                    <p className="subtitle" style={{ marginBottom: 0 }}>
                      Run a hardware scan to preview the recommended SMBIOS, kexts, and ACPI patches for {targetMacOS}.
                    </p>
                  )}
                </div>
              </div>
            </>
          )}

          {/* PAGE 2: BOOT & EFI BUILDER */}
          {page === "builder" && (
            <>
              <div className="card">
                <h3>Step 1 · Target macOS &amp; Components</h3>
                <div className="form-grid">
                  <div className="field">
                    <label>macOS Release</label>
                    <select value={targetMacOS} onChange={(e) => setTargetMacOS(e.target.value)} disabled={busy}>
                      {MACOS_RELEASES.map((r) => (
                        <option key={r.value} value={r.value}>{r.label}</option>
                      ))}
                    </select>
                  </div>
                </div>
                <div className="grid-3" style={{ marginBottom: 0 }}>
                  <label className="toggle-card">
                    <input type="checkbox" checked={bundleOpenCore} onChange={(e) => setBundleOpenCore(e.target.checked)} />
                    <div>
                      <strong>OpenCore 1.0.8 + ocvalidate</strong>
                      <small>Hardware-matched config.plist, ACPI SSDTs &amp; kexts</small>
                    </div>
                  </label>
                  <label className="toggle-card">
                    <input type="checkbox" checked={includeRecovery} onChange={(e) => setIncludeRecovery(e.target.checked)} />
                    <div>
                      <strong>Include macOS Recovery OS</strong>
                      <small>Downloads &amp; SHA-256 verifies Apple BaseSystem (~700 MB)</small>
                    </div>
                  </label>
                  <label className="toggle-card">
                    <input type="checkbox" checked={includeVmGpu} onChange={(e) => setIncludeVmGpu(e.target.checked)} />
                    <div>
                      <strong>x86_64 Metal GPU VM Kexts</strong>
                      <small>Adds Graft + ReimsGraphics for RTX/Vulkan VM acceleration</small>
                    </div>
                  </label>
                </div>
              </div>

              <div className="card">
                <div className="card-header">
                  <div>
                    <h3 style={{ marginBottom: 4 }}>Step 2 · Choose Output Destination</h3>
                    <div className="segmented">
                      <button className={`seg-btn ${builderDest === "usb" ? "active" : ""}`} onClick={() => setBuilderDest("usb")}>
                        Flash Directly to USB Drive
                      </button>
                      <button className={`seg-btn ${builderDest === "file" ? "active" : ""}`} onClick={() => setBuilderDest("file")}>
                        Save File for Rufus / Later (.img / .iso)
                      </button>
                      <button className={`seg-btn ${builderDest === "efi" ? "active" : ""}`} onClick={() => setBuilderDest("efi")}>
                        Build EFI Folder Only
                      </button>
                    </div>
                  </div>
                  {builderDest === "usb" && (
                    <button className="btn secondary sm" onClick={refreshDrives} disabled={busy}>
                      Refresh USB Drives
                    </button>
                  )}
                </div>

                {builderDest === "usb" && (
                  <>
                    <p className="subtitle">
                      Builds OpenCore EFI, patches, and Apple Recovery OS, then flashes &amp; verifies the complete bootable installer directly onto your USB drive.
                    </p>
                    <div className="row" style={{ marginBottom: 12 }}>
                      <select
                        style={{ flex: 1, minWidth: 280 }}
                        value={selectedUsbPath}
                        onChange={(e) => setSelectedUsbPath(e.target.value)}
                      >
                        <option value="">-- Select a target USB / external drive --</option>
                        {drives
                          .filter((d) => !d.is_system_disk)
                          .map((d) => (
                            <option key={d.device_path} value={d.device_path}>
                              {d.model} ({d.bus_type}, {fmtBytes(d.size_bytes)}) — {d.device_path}
                              {d.safe_to_flash ? " [USB]" : d.has_macos_partitions ? " [macOS]" : ""}
                            </option>
                          ))}
                      </select>
                      <button
                        className="btn danger"
                        disabled={busy || !selectedUsbPath}
                        onClick={promptBuildAndFlashUsb}
                      >
                        Build Everything &amp; Flash USB
                      </button>
                    </div>
                    {!workspace?.is_elevated && (
                      <div className="alert-bar warn" style={{ marginBottom: 0 }}>
                        <span>Raw USB flashing requires Administrator privileges on Windows.</span>
                        <button className="btn warn sm" onClick={runRelaunchAdmin}>Relaunch as Admin</button>
                      </div>
                    )}
                  </>
                )}

                {builderDest === "file" && (
                  <>
                    <p className="subtitle">
                      Saves a complete self-contained UEFI GPT boot image containing OpenCore EFI, hardware patches, and macOS Recovery so you can write it later with <strong>Rufus (DD Mode)</strong>, balenaEtcher, or attach it to a VM.
                    </p>
                    <div className="row" style={{ marginBottom: 12 }}>
                      <div className="segmented">
                        <button className={`seg-btn ${exportFormat === "img" ? "active" : ""}`} onClick={() => setExportFormat("img")}>
                          .IMG (Rufus DD / VM Ready)
                        </button>
                        <button className={`seg-btn ${exportFormat === "iso" ? "active" : ""}`} onClick={() => setExportFormat("iso")}>
                          .ISO (Hybrid Bootable Image)
                        </button>
                      </div>
                    </div>
                    <div className="row">
                      <input
                        style={{ flex: 1, minWidth: 320 }}
                        value={exportFilePath}
                        onChange={(e) => setExportFilePath(e.target.value)}
                        placeholder="Output file path..."
                      />
                      <button className="btn" disabled={busy || !exportFilePath.trim()} onClick={promptSavePortableImage}>
                        Build &amp; Save .{exportFormat.toUpperCase()} File
                      </button>
                    </div>
                  </>
                )}

                {builderDest === "efi" && (
                  <>
                    <p className="subtitle">
                      Synthesizes your OpenCore 1.0.8 EFI folder into <code>{workspace?.efi_dir ?? "workspace/studio_efi"}</code> without creating a disk image or modifying any drive.
                    </p>
                    <button className="btn" disabled={busy} onClick={runBuildEfiOnly}>
                      Build &amp; Validate EFI Folder
                    </button>
                  </>
                )}
              </div>

              {lastBuildSummary && (
                <div className="alert-bar ok">
                  <div>
                    <strong>Build Complete ({lastBuildSummary.target_macos} · {lastBuildSummary.smbios})</strong>
                    <div style={{ fontSize: 12, color: "var(--muted)", marginTop: 3 }}>
                      Saved <code>{lastBuildSummary.image_path}</code> ({fmtBytes(lastBuildSummary.image_size_bytes)}, {lastBuildSummary.files_copied} files
                      {lastBuildSummary.included_recovery ? ", with macOS Recovery" : ""}
                      {lastBuildSummary.flashed_device ? `, flashed & verified on ${lastBuildSummary.flashed_device}` : ""})
                    </div>
                  </div>
                </div>
              )}

              <div className="card">
                <div className="card-header">
                  <h2>Hardware Driver Compatibility &amp; BIOS Checklist ({targetMacOS})</h2>
                  <button className="btn secondary sm" onClick={runScanMachine} disabled={busy}>
                    {plan ? "Refresh Plan" : "Scan Hardware"}
                  </button>
                </div>
                {plan?.hardware_compatibility && plan.hardware_compatibility.length > 0 ? (
                  <>
                    <div style={{ marginBottom: 10 }}>
                      <span className="pill ok">SMBIOS: {plan.recommended_smbios}</span>
                      <span className="pill">boot-args: {plan.boot_args}</span>
                    </div>
                    <div style={{ display: "grid", gap: 8, marginBottom: 14 }}>
                      {plan.hardware_compatibility.map((item, idx) => (
                        <div key={idx} className="item-card" style={{ marginBottom: 0, padding: "10px 12px" }}>
                          <div className="row" style={{ justifyContent: "space-between", marginBottom: 4 }}>
                            <div>
                              <strong>{item.category}:</strong> {item.device_name}{" "}
                              <span style={{ color: "var(--muted)", fontSize: 12 }}>({item.pci_id})</span>
                            </div>
                            <span
                              className={`pill ${
                                item.status === "supported"
                                  ? "ok"
                                  : item.status === "quirk_needed"
                                    ? "warn"
                                    : "danger"
                              }`}
                            >
                              {item.status === "supported"
                                ? "Supported"
                                : item.status === "quirk_needed"
                                  ? "BIOS / Quirk"
                                  : "Disabled / No Driver"}
                            </span>
                          </div>
                          <div style={{ fontSize: 12, color: "var(--accent)", marginBottom: 2 }}>
                            Driver: {item.assigned_driver}
                          </div>
                          <div style={{ fontSize: 12, color: "var(--muted)" }}>{item.notes}</div>
                        </div>
                      ))}
                    </div>
                    {plan.bios_checklist && plan.bios_checklist.length > 0 && (
                      <div className="item-card" style={{ marginBottom: 0 }}>
                        <strong style={{ display: "block", marginBottom: 6 }}>Required BIOS / UEFI Settings for This Computer</strong>
                        <ul style={{ margin: 0, paddingLeft: 18, fontSize: 12, color: "var(--muted)", lineHeight: 1.7 }}>
                          {plan.bios_checklist.map((b, i) => (
                            <li key={i}>{b}</li>
                          ))}
                        </ul>
                      </div>
                    )}
                  </>
                ) : (
                  <p className="subtitle" style={{ marginBottom: 0 }}>
                    Click <strong>Scan Hardware</strong> to audit every CPU, GPU, Ethernet, Wi-Fi/BT, Audio, NVMe, and USB device on this machine and preview the exact drivers &amp; BIOS checklist for <code>{targetMacOS}</code>.
                  </p>
                )}
              </div>
            </>
          )}

          {/* PAGE 3: MAC DRIVES */}
          {page === "drives" && (
            <>
              {workspace && !workspace.is_elevated && (
                <div className="alert-bar warn">
                  <span>
                    <strong>Administrator Needed for Physical Drives:</strong> Click to elevate with UAC so Studio can browse APFS volumes and edit EFI partitions on physical disks.
                  </span>
                  <button className="btn warn sm" onClick={runRelaunchAdmin}>Relaunch as Admin</button>
                </div>
              )}

              <div className="card">
                <div className="card-header">
                  <h2>Connected Physical Drives</h2>
                  <button className="btn secondary sm" onClick={refreshDrives} disabled={busy}>
                    Refresh Drives
                  </button>
                </div>

                {drives.map((d) => (
                  <div key={d.device_path} className={`item-card ${d.has_macos_partitions ? "highlight" : ""}`}>
                    <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
                      <div>
                        <strong>{d.model}</strong>{" "}
                        <span style={{ color: "var(--muted)", fontSize: 12 }}>
                          {d.device_path} · {d.bus_type} · {d.partition_style} · {fmtBytes(d.size_bytes)}
                        </span>
                      </div>
                      <div>
                        {d.is_system_disk && <span className="pill danger">Host System Protected</span>}
                        {d.safe_to_flash && <span className="pill ok">USB Removable</span>}
                        {d.has_macos_partitions && <span className="pill mac">macOS APFS</span>}
                        {d.has_efi_partition && <span className="pill">EFI Partition</span>}
                      </div>
                    </div>

                    <div style={{ marginBottom: 10 }}>
                      {d.partitions.map((p) => (
                        <span key={p.partition_number} className={`pill ${p.is_macos ? "mac" : p.is_efi ? "ok" : ""}`}>
                          P{p.partition_number}: {p.filesystem_kind} ({fmtBytes(p.size_bytes)})
                          {p.drive_letter ? ` [${p.drive_letter}:]` : ""}
                        </span>
                      ))}
                    </div>

                    <div className="row">
                      {(d.has_macos_partitions || d.has_efi_partition) && (
                        <button className="btn sm" onClick={() => openDriveExplorer(d)} disabled={busy}>
                          Open File Explorer ↗
                        </button>
                      )}
                      {(!d.is_system_disk || profile?.os_host === "macos") && d.has_efi_partition && (
                        <button className="btn secondary sm" onClick={() => openBootConfigModal(d)} disabled={busy}>
                          Boot Config &amp; Repair EFI
                        </button>
                      )}
                      {d.has_efi_partition && (
                        <button className="btn secondary sm" onClick={() => runBackupEsp(d)} disabled={busy}>
                          Backup Bootloader (EFI)
                        </button>
                      )}
                      {d.has_macos_partitions && (
                        <>
                          <button className="btn secondary sm" onClick={() => promptBackupMacos(d, "user_data")} disabled={busy}>
                            Backup macOS Data
                          </button>
                          <button className="btn sm" onClick={() => promptBackupMacos(d, "smart_disk")} disabled={busy}>
                            Smart Disk Snapshot (.odbimg)
                          </button>
                        </>
                      )}
                    </div>
                  </div>
                ))}
              </div>

              {backupProgress && (
                <div className="alert-bar warn">
                  <div>
                    <strong>Disk Snapshot / Restore In Progress</strong>
                    <div style={{ fontSize: 12, color: "var(--muted)", marginTop: 3 }}>
                      {backupProgress}
                    </div>
                  </div>
                </div>
              )}

              {lastMacBackup && (
                <div className="alert-bar ok">
                  <div>
                    <strong>macOS Backup Saved ({lastMacBackup.mode})</strong>
                    <div style={{ fontSize: 12, color: "var(--muted)", marginTop: 3 }}>
                      {lastMacBackup.files_copied} item(s) ({fmtBytes(lastMacBackup.total_bytes)}) → <code>{lastMacBackup.backup_path}</code>
                    </div>
                    {lastMacBackup.notes && lastMacBackup.notes.length > 0 && (
                      <div style={{ fontSize: 11, color: "var(--muted)", marginTop: 3 }}>
                        {lastMacBackup.notes.join(" · ")}
                      </div>
                    )}
                  </div>
                </div>
              )}

              <div className="card">
                <div className="card-header">
                  <h2>Saved Disk Rollback Snapshots (.odbimg / .img)</h2>
                  <button className="btn secondary sm" onClick={refreshDiskSnapshots} disabled={busy}>
                    Refresh Snapshots
                  </button>
                </div>
                {diskSnapshots.length === 0 ? (
                  <p className="subtitle" style={{ marginBottom: 0 }}>
                    No disk snapshots saved yet. Click <strong>Smart Disk Snapshot (.odbimg)</strong> on a macOS drive above to create a fast, APFS-aware sparse + compressed rollback image (skips unallocated free space).
                  </p>
                ) : (
                  diskSnapshots.map((s) => {
                    const targetDev =
                      s.device_path ||
                      drives.find((d) => !d.is_system_disk && d.has_macos_partitions)?.device_path ||
                      "";
                    const osBadge =
                      formatMacosBadge(s.macos_version, s.macos_build) || s.macos_summary || null;
                    const metaParts: string[] = [];
                    metaParts.push(`Saved ${fmtEpoch(s.created_at_epoch)}`);
                    if (s.bootloader_kind) metaParts.push(`Bootloader: ${s.bootloader_kind}`);
                    if (s.smbios_model) metaParts.push(`SMBIOS: ${s.smbios_model}`);
                    if (s.volume_names && s.volume_names.length > 0) {
                      metaParts.push(`Volumes: ${s.volume_names.join(", ")}`);
                    }
                    if (s.saved_chunks > 0) metaParts.push(`${s.saved_chunks.toLocaleString()} CRC32 chunks`);
                    return (
                      <div key={s.id} className="item-card" style={{ marginBottom: 8 }}>
                        <div className="row" style={{ justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                          <div style={{ flex: 1, minWidth: 260 }}>
                            <div style={{ display: "flex", flexWrap: "wrap", gap: 6, alignItems: "center" }}>
                              <strong>{s.drive_model}</strong>
                              {osBadge && <span className="pill ok">{osBadge}</span>}
                              <span className="pill mac">{s.format === "odbimg" ? "Smart .odbimg" : "Raw .img"}</span>
                              {s.apfs_aware && <span className="pill ok">APFS-Aware Sparse</span>}
                              <span className="pill">
                                {fmtBytes(s.snapshot_size_bytes)} saved (from {fmtBytes(s.disk_size_bytes)})
                              </span>
                              {(s.skipped_free_bytes + s.skipped_zero_bytes) > 0 && (
                                <span className="pill">
                                  {fmtBytes(s.skipped_free_bytes + s.skipped_zero_bytes)} skipped
                                </span>
                              )}
                            </div>
                            <div style={{ fontSize: 12, color: "var(--muted)", marginTop: 4 }}>
                              {metaParts.join(" · ")}
                            </div>
                            {s.notes && s.notes.length > 0 && (
                              <div style={{ fontSize: 11, color: "var(--muted)", marginTop: 2 }}>
                                {s.notes.join(" · ")}
                              </div>
                            )}
                            <div style={{ fontSize: 11, color: "var(--muted)", marginTop: 3 }}>
                              <code>{s.snapshot_path}</code>
                            </div>
                          </div>
                          <div className="row" style={{ gap: 6, flexShrink: 0 }}>
                            {targetDev && (
                              <button
                                className="btn warn sm"
                                disabled={busy}
                                onClick={() => promptRestoreDiskSnapshot(s, targetDev)}
                              >
                                Restore to {targetDev}
                              </button>
                            )}
                            <button
                              className="btn danger sm"
                              disabled={busy}
                              onClick={() => promptDeleteDiskSnapshot(s)}
                            >
                              Delete
                            </button>
                          </div>
                        </div>
                      </div>
                    );
                  })
                )}
              </div>

              <div className="card">
                <div className="card-header">
                  <h2>Saved Bootloader Backups (Clover / OpenCore / Apple EFI)</h2>
                  <button className="btn secondary sm" onClick={refreshEspBackups} disabled={busy}>
                    Refresh Backups
                  </button>
                </div>
                {espBackups.length === 0 ? (
                  <p className="subtitle" style={{ marginBottom: 0 }}>
                    No EFI backups saved yet. Click <strong>Backup Bootloader (EFI)</strong> on any drive above (or run <strong>Repair / Update OpenCore EFI</strong>, which backs up your current Clover/OpenCore bootloader automatically first).
                  </p>
                ) : (
                  espBackups.map((b) => (
                    <div key={b.id} className="item-card" style={{ marginBottom: 8 }}>
                      <div className="row" style={{ justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                        <div style={{ flex: 1, minWidth: 260 }}>
                          <div style={{ display: "flex", flexWrap: "wrap", gap: 6, alignItems: "center" }}>
                            <strong>{b.drive_model}</strong>
                            <span className="pill mac">{b.bootloader_kind}</span>
                            {b.smbios_model && <span className="pill ok">{b.smbios_model}</span>}
                            {b.kext_count != null && <span className="pill">{b.kext_count} kexts</span>}
                            <span className="pill">{b.file_count} files · {fmtBytes(b.total_bytes)}</span>
                          </div>
                          <div style={{ fontSize: 12, color: "var(--muted)", marginTop: 4 }}>
                            Saved {fmtEpoch(b.created_at_epoch)} · Partition {b.esp_partition_number}
                            {b.top_level_efi_dirs.length > 0 ? ` · EFI/${b.top_level_efi_dirs.join(", EFI/")}` : ""}
                          </div>
                          <div style={{ fontSize: 11, color: "var(--muted)", marginTop: 3 }}>
                            <code>{b.backup_dir}</code>
                          </div>
                        </div>
                        <div className="row" style={{ gap: 6, flexShrink: 0 }}>
                          <button
                            className="btn warn sm"
                            disabled={busy}
                            onClick={() => promptRestoreEsp(b, b.device_path)}
                          >
                            Restore to {b.device_path}
                          </button>
                          <button
                            className="btn danger sm"
                            disabled={busy}
                            onClick={() => promptDeleteEspBackup(b)}
                          >
                            Delete
                          </button>
                        </div>
                      </div>
                    </div>
                  ))
                )}
              </div>

              {userBackups.length > 0 && (
                <div className="card">
                  <div className="card-header">
                    <h2>Saved macOS User Data Backups</h2>
                    <button className="btn secondary sm" onClick={refreshUserBackups} disabled={busy}>
                      Refresh
                    </button>
                  </div>
                  {userBackups.map((u) => (
                    <div key={u.id} className="item-card" style={{ marginBottom: 8 }}>
                      <div className="row" style={{ justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                        <div style={{ flex: 1, minWidth: 260 }}>
                          <div style={{ display: "flex", flexWrap: "wrap", gap: 6, alignItems: "center" }}>
                            <strong>{u.drive_model}</strong>
                            <span className="pill mac">User Data</span>
                            <span className="pill">{u.files_copied.toLocaleString()} files · {fmtBytes(u.total_bytes)}</span>
                          </div>
                          <div style={{ fontSize: 12, color: "var(--muted)", marginTop: 4 }}>
                            Saved {fmtEpoch(u.created_at_epoch)}
                            {u.notes && u.notes.length > 0 ? ` · ${u.notes.join(" · ")}` : ""}
                          </div>
                          <div style={{ fontSize: 11, color: "var(--muted)", marginTop: 3 }}>
                            <code>{u.backup_path}</code>
                          </div>
                        </div>
                        <button
                          className="btn danger sm"
                          disabled={busy}
                          onClick={() => promptDeleteUserBackup(u)}
                        >
                          Delete
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              )}

              <div className="card">
                <h3>Browse a Local Disk Image (.img / VM Disk)</h3>
                <div className="row">
                  <input
                    style={{ flex: 1, minWidth: 280 }}
                    placeholder="Path to any raw macOS .img (e.g. Golden Gate disk.img)..."
                    value={customImagePath}
                    onChange={(e) => setCustomImagePath(e.target.value)}
                  />
                  <button
                    className="btn secondary"
                    disabled={busy || !customImagePath.trim()}
                    onClick={() => openImageExplorer(customImagePath)}
                  >
                    Open Image in File Explorer ↗
                  </button>
                </div>
              </div>
            </>
          )}

          {/* PAGE 4: VIRTUAL MACHINES */}
          {page === "vms" && (
            <>
              <div className="card">
                <div className="card-header">
                  <div>
                    <h2>Virtual Machines</h2>
                    <div style={{ marginTop: 6 }}>
                      {nativeRuntime && (
                        <>
                          <span className={`pill ${nativeRuntime.has_reims_vgpu ? "ok" : "warn"}`}>
                            Vulkan Metal GPU: {nativeRuntime.has_reims_vgpu ? "Active" : "Missing"}
                          </span>
                          <span className={`pill ${nativeRuntime.qemu_x86_exe ? "ok" : ""}`}>
                            x86_64 ({nativeRuntime.default_accel_x86})
                          </span>
                          <span className={`pill ${nativeRuntime.qemu_arm64_exe ? "ok" : ""}`}>
                            ARM64 (IMPDEF PAC + 1 GiB JIT)
                          </span>
                        </>
                      )}
                    </div>
                  </div>
                  <div className="row">
                    <button className="btn secondary sm" onClick={refreshVms} disabled={busy}>Refresh</button>
                    <button className="btn" onClick={() => setCreateVmOpen(true)} disabled={busy}>+ New VM</button>
                  </div>
                </div>

                {managedVms.length === 0 ? (
                  <p className="subtitle" style={{ marginBottom: 0 }}>
                    No virtual machines yet. Click <strong>+ New VM</strong> to create a macOS Monterey–Golden Gate 27 VM.
                  </p>
                ) : (
                  managedVms.map((vm) => (
                    <div key={vm.id} className={`item-card ${vm.running ? "running" : ""}`}>
                      <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
                        <div>
                          <strong>{vm.name}</strong>{" "}
                          <span className="pill mac">{vm.macos_version}</span>
                          <span className="pill">{vm.arch}</span>
                          <span className={`pill ${vm.gpu_mode === "reims-vgpu" ? "ok" : ""}`}>
                            {vm.gpu_mode === "reims-vgpu" ? "Vulkan Metal GPU" : vm.gpu_mode}
                          </span>
                        </div>
                        <span className={`pill ${vm.running ? "ok" : ""}`}>
                          {vm.running ? `● Running (PID ${vm.pid})` : "Stopped"}
                        </span>
                      </div>
                      <div style={{ fontSize: 12, color: "var(--muted)", marginBottom: 10 }}>
                        {vm.cpu_cores} vCPUs · {(vm.memory_mb / 1024).toFixed(1)} GB RAM · {vm.disk_gb} GB Disk · {vm.resolution} · SSH :{vm.ssh_port}
                        <div style={{ marginTop: 2 }}>{vm.status_note}</div>
                      </div>
                      <div className="row">
                        {!vm.running ? (
                          <button className="btn sm" onClick={() => runStartVm(vm)} disabled={busy}>
                            ▶ Launch Desktop GUI
                          </button>
                        ) : (
                          <button className="btn warn sm" onClick={() => runStopVm(vm)} disabled={busy}>
                            ■ Stop VM
                          </button>
                        )}
                        <button className="btn secondary sm" onClick={() => openAdvancedVmEditor(vm)} disabled={busy || vm.running}>
                          ⚙ Advanced Settings
                        </button>
                        <button className="btn secondary sm" onClick={() => runViewVmLogs(vm)} disabled={busy}>
                          Console Logs
                        </button>
                        <button className="btn danger sm" onClick={() => promptDeleteVm(vm)} disabled={busy}>
                          Delete
                        </button>
                      </div>
                    </div>
                  ))
                )}
              </div>
            </>
          )}

          {/* PAGE 5: DEVELOPER LAB */}
          {page === "lab" && (
            <>
              <div className="card">
                <h2>Ambrosia 0.1.3 Firmware Unpacker &amp; x86_64 Bring-Up</h2>
                <p className="subtitle">
                  Decodes Ambrosia&apos;s bare-metal AArch64 reset vector, AuxKC/vtable-disc hooks, and maps them to native Intel x86_64 macOS 27+ bring-up.
                </p>
                <div className="row">
                  <button className="btn" onClick={runInspectAmbrosia} disabled={busy}>
                    Unpack Ambrosia Firmware
                  </button>
                  <button className="btn secondary" onClick={runAnalyzeMacos27} disabled={busy}>
                    Inspect macOS 27.2.1 IPSW Kernel (~24 MB Range)
                  </button>
                </div>
                {ambrosiaSummary && (
                  <div style={{ marginTop: 14, fontSize: 12.5 }}>
                    <div style={{ marginBottom: 8 }}>
                      <span className="pill ok">{ambrosiaSummary.detected_version ?? "Ambrosia"}</span>
                      <span className="pill">{fmtBytes(ambrosiaSummary.size_bytes)}</span>
                    </div>
                    {ambrosiaSummary.subsystems_detected.map((s, i) => (
                      <div key={i} style={{ color: "var(--muted)" }}>• {s}</div>
                    ))}
                    <div style={{ marginTop: 8 }}>
                      {ambrosiaSummary.x86_migration_notes.map((n, i) => (
                        <div key={i} style={{ color: "var(--green)", marginTop: 3 }}>• {n}</div>
                      ))}
                    </div>
                    <pre style={{ marginTop: 10, maxHeight: 150 }}>{ambrosiaSummary.entry_instructions.join("\n")}</pre>
                  </div>
                )}
                {mac27Summary && (
                  <div style={{ marginTop: 12, fontSize: 12.5 }}>
                    {mac27Summary.x86_porting_summary.map((l, i) => (
                      <div key={i} style={{ marginTop: 4 }}>• {l}</div>
                    ))}
                  </div>
                )}
              </div>

              <div className="card">
                <h2>Ambrosia → Intel/AMD x86_64 Bring-Up Engine (odb-x86port)</h2>
                <p className="subtitle">
                  Diffs XNU 26.6.2 vs 27.2.1 exported KPI symbols, runs Ambrosia-x86 kext symbol/vtable preflighting (ReimsGraphics / Graft / NVDATuring), and generates the xnu-27-x86 forward-port &amp; DYLD_INTERPOSE compatibility kit.
                </p>
                <div className="row" style={{ marginBottom: 10 }}>
                  <button className="btn" onClick={runX86DiffKc} disabled={busy}>
                    1. Diff XNU 26.6.2 vs 27.2.1 KPI Symbols
                  </button>
                  <button className="btn secondary" onClick={runX86PreflightKext} disabled={busy}>
                    2. Preflight x86_64 GPU Kext
                  </button>
                  <button className="btn secondary" onClick={runX86GenerateKit} disabled={busy}>
                    3. Generate xnu-27-x86 Shim Kit
                  </button>
                </div>
                <div className="field" style={{ marginBottom: 10 }}>
                  <label>Optional Kext Bundle Path for Preflight (defaults to x86_64 ReimsGraphics.kext)</label>
                  <input
                    value={preflightKextPath}
                    onChange={(e) => setPreflightKextPath(e.target.value)}
                    placeholder="Leave blank to preflight staged x86_64 ReimsGraphics.kext"
                  />
                </div>

                {kcDelta && (
                  <div style={{ marginTop: 12, fontSize: 12.5 }}>
                    <div style={{ marginBottom: 6 }}>
                      <span className="pill ok">Common KPIs: {kcDelta.common_kernel_symbols}</span>
                      <span className="pill warn">+{kcDelta.added_kernel_symbol_count} Added in macOS 27</span>
                      <span className="pill danger">-{kcDelta.removed_kernel_symbol_count} Removed</span>
                      <span className="pill mac">{kcDelta.ambrosia_vtable_targets.length} Vtable Handover Targets</span>
                    </div>
                    {kcDelta.porting_readiness_notes.map((n, i) => (
                      <div key={i} style={{ marginTop: 3 }}>• {n}</div>
                    ))}
                    <div style={{ marginTop: 8 }}>
                      {kcDelta.added_by_category.map((cat) => (
                        <div key={cat.category} style={{ marginTop: 4, color: "var(--muted)" }}>
                          <strong>{cat.category} ({cat.count}):</strong> {cat.sample_symbols.slice(0, 5).join(", ")}
                        </div>
                      ))}
                    </div>
                  </div>
                )}

                {kextPreflight && (
                  <div style={{ marginTop: 12, fontSize: 12.5, borderTop: "1px solid var(--border)", paddingTop: 10 }}>
                    <div style={{ marginBottom: 6 }}>
                      <strong>{kextPreflight.bundle_name}</strong>{" "}
                      <span className="pill ok">{kextPreflight.selected_slice}</span>
                      <span className="pill">{kextPreflight.imported_symbol_count} Imports</span>
                      <span className="pill ok">{kextPreflight.resolved_against_kernel} Resolved in macOS 27 KC</span>
                    </div>
                    {kextPreflight.ambrosia_x86_notes.map((n, i) => (
                      <div key={i} style={{ color: "var(--muted)" }}>• {n}</div>
                    ))}
                    <pre style={{ marginTop: 8, maxHeight: 150 }}>{kextPreflight.opencore_kernel_add_plist}</pre>
                  </div>
                )}

                {xnuKit && (
                  <div className="alert-bar ok" style={{ marginTop: 12, marginBottom: 0 }}>
                    <div>
                      <strong>Generated xnu-27-x86 Kit:</strong> <code>{xnuKit.output_dir}</code> ({xnuKit.generated_files.length} files)
                    </div>
                  </div>
                )}
              </div>

              <div className="grid-2">
                <div className="card">
                  <h2>Mach-O &amp; KernelCollection (.kc) Inspector</h2>
                  <div className="field" style={{ marginBottom: 10 }}>
                    <label>Binary / Kext / .kc Path</label>
                    <input value={machoPath} onChange={(e) => setMachoPath(e.target.value)} placeholder="Path to Mach-O binary..." />
                  </div>
                  <div className="field" style={{ marginBottom: 10 }}>
                    <label>Ad-Hoc Signing Identifier</label>
                    <input value={signIdent} onChange={(e) => setSignIdent(e.target.value)} />
                  </div>
                  <button className="btn sm" onClick={runInspectMacho} disabled={busy || !machoPath.trim()}>
                    Inspect Mach-O
                  </button>
                </div>

                <div className="card">
                  <h2>Proxmox / KVM Launch Script Exporter</h2>
                  <div className="field" style={{ marginBottom: 10 }}>
                    <label>Target Platform</label>
                    <select value={exportBackend} onChange={(e) => setExportBackend(e.target.value)}>
                      <option value="proxmox-qemu">Proxmox VE Q35 + VFIO Provisioner</option>
                      <option value="wsl2-kvm-x86">Linux / WSL2 KVM x86_64</option>
                      <option value="qemu-arm64-macos27">ARM64 vmapple Script</option>
                    </select>
                  </div>
                  <button className="btn secondary sm" onClick={runExportVmScript} disabled={busy}>
                    Export Launch Script
                  </button>
                </div>
              </div>
            </>
          )}
        </div>

        {/* Collapsible Bottom Console Drawer */}
        <div className="cli-drawer">
          <div className="cli-drawer-header" onClick={() => setCliExpanded((v) => !v)}>
            <span>{cliExpanded ? "▼" : "▶"} Activity &amp; Command-Line Log ({logs.length})</span>
            <div className="row" onClick={(e) => e.stopPropagation()}>
              {cliExpanded && (
                <button className="btn secondary sm" onClick={() => setLogs([])}>Clear</button>
              )}
              <button className="btn secondary sm" onClick={() => setCliExpanded((v) => !v)}>
                {cliExpanded ? "Hide" : "Show"}
              </button>
            </div>
          </div>
          {cliExpanded && (
            <div className="cli-drawer-body">
              <pre style={{ maxHeight: 180 }}>{logs.join("\n")}</pre>
            </div>
          )}
        </div>
      </div>

      {/* DEDICATED POPUP FILE EXPLORER WINDOW */}
      {explorerOpen && (
        <div className="modal-backdrop" onClick={() => setExplorerOpen(false)}>
          <div className="explorer-window" onClick={(e) => e.stopPropagation()}>
            <div className="explorer-titlebar">
              <div className="row">
                <strong>macOS File Explorer</strong>
                <span className="pill mac">
                  {explorerDrive ? `${explorerDrive.model} (${explorerDrive.device_path})` : explorerTarget}
                </span>
                {browseResult && <span className="pill">{browseResult.filesystem_kind}</span>}
              </div>
              <button className="btn secondary sm" onClick={() => setExplorerOpen(false)}>✕ Close</button>
            </div>

            <div className="explorer-body">
              {/* Left Sidebar: Partitions, APFS Volumes & Quick Jumps */}
              <div className="explorer-sidebar">
                {explorerDrive && (
                  <div>
                    <div className="explorer-group-title">Partitions</div>
                    {explorerDrive.partitions
                      .filter((p) => p.is_macos || p.is_efi)
                      .map((p) => (
                        <button
                          key={p.partition_number}
                          className={`explorer-nav-item ${browsePartNum === p.partition_number ? "active" : ""}`}
                          onClick={() => runBrowse(explorerTarget, p.partition_number, null, "/")}
                        >
                          <span>P{p.partition_number} · {p.is_macos ? "APFS Container" : "EFI FAT32"}</span>
                          <small>{fmtBytes(p.size_bytes)}</small>
                        </button>
                      ))}
                  </div>
                )}

                {browseResult?.apfs_container && (
                  <div>
                    <div className="explorer-group-title">
                      APFS Volumes (XID {browseResult.apfs_container.latest_xid})
                    </div>
                    {browseResult.apfs_container.volumes.map((v) => (
                      <button
                        key={v.index}
                        className={`explorer-nav-item ${browseVolIdx === v.index ? "active" : ""}`}
                        onClick={() => runBrowse(explorerTarget, browsePartNum, v.index, "/")}
                      >
                        <span>{v.encrypted ? "🔒 " : ""}{v.name}</span>
                        <small>
                          {v.role} · {fmtBytes(v.alloc_bytes)}
                          {v.detected_macos_version ? ` · macOS ${v.detected_macos_version}` : ""}
                        </small>
                      </button>
                    ))}
                  </div>
                )}

                <div>
                  <div className="explorer-group-title">Quick Jump</div>
                  {(isBrowsingApfs ? QUICK_JUMPS_APFS : QUICK_JUMPS_EFI).map((q) => (
                    <button
                      key={q.path}
                      className={`explorer-nav-item ${browsePath === q.path ? "active" : ""}`}
                      onClick={() => runBrowse(explorerTarget, browsePartNum, browseVolIdx, q.path)}
                    >
                      <span>{q.label}</span>
                    </button>
                  ))}
                </div>
              </div>

              {/* Center File List */}
              <div className="explorer-center">
                <div className="explorer-toolbar">
                  <div className="breadcrumb">
                    {breadcrumbs.map((c, idx) => (
                      <span key={c.full} className="row" style={{ gap: 4 }}>
                        {idx > 0 && <span style={{ color: "var(--muted)" }}>/</span>}
                        <button
                          className="crumb-btn"
                          onClick={() => runBrowse(explorerTarget, browsePartNum, browseVolIdx, c.full)}
                        >
                          {c.label}
                        </button>
                      </span>
                    ))}
                  </div>
                  <div className="row" style={{ gap: 6 }}>
                    <input
                      style={{ width: 150, padding: "4px 8px", fontSize: 12 }}
                      placeholder="Filter…"
                      value={fsFilter}
                      onChange={(e) => setFsFilter(e.target.value)}
                    />
                    <select
                      style={{ padding: "4px 8px", fontSize: 12 }}
                      value={fsSort}
                      onChange={(e) => setFsSort(e.target.value as SortField)}
                    >
                      <option value="name">Name</option>
                      <option value="size">Size</option>
                      <option value="kind">Kind</option>
                    </select>
                    <button
                      className="btn sm"
                      disabled={busy}
                      title="Recursively export the currently open folder to your PC exports directory"
                      onClick={() => runExportFolder(explorerTarget, browsePartNum, browseVolIdx, browsePath)}
                    >
                      Export Folder to PC
                    </button>
                    <button
                      className="btn secondary sm"
                      onClick={() => runBrowse(explorerTarget, browsePartNum, browseVolIdx, browsePath)}
                    >
                      ↻
                    </button>
                  </div>
                </div>

                {browseError && (
                  <div className="alert-bar danger" style={{ margin: 10 }}>
                    <span>{browseError}</span>
                    {!workspace?.is_elevated && (
                      <button className="btn warn sm" onClick={runRelaunchAdmin}>Relaunch as Admin</button>
                    )}
                  </div>
                )}

                <div className="explorer-table">
                  <div className="fs-row header">
                    <span>Name</span>
                    <span style={{ textAlign: "right" }}>Size</span>
                    <span style={{ textAlign: "right" }}>Type</span>
                  </div>
                  {browsePath !== "/" && (
                    <div
                      className="fs-row"
                      onClick={() => {
                        const parts = browsePath.split("/").filter(Boolean);
                        parts.pop();
                        runBrowse(explorerTarget, browsePartNum, browseVolIdx, "/" + parts.join("/"));
                      }}
                    >
                      <span>📁 ..</span>
                      <span className="meta">—</span>
                      <span className="meta">parent</span>
                    </div>
                  )}
                  {filteredEntries.map((e) => {
                    const full = browsePath === "/" ? `/${e.name}` : `${browsePath}/${e.name}`;
                    return (
                      <div
                        key={`${e.kind}-${e.name}-${e.inode}`}
                        className="fs-row"
                        onClick={() =>
                          e.kind === "dir"
                            ? runBrowse(explorerTarget, browsePartNum, browseVolIdx, full)
                            : runReadFile(explorerTarget, browsePartNum, browseVolIdx, full)
                        }
                      >
                        <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                          {e.kind === "dir" ? "📁" : e.kind === "symlink" ? "🔗" : "📄"} {e.name}
                        </span>
                        <span className="meta">{e.size_bytes != null ? fmtBytes(e.size_bytes) : "—"}</span>
                        <span className="meta">{e.kind}</span>
                      </div>
                    );
                  })}
                  {browseResult && filteredEntries.length === 0 && (
                    <div style={{ padding: 18, fontSize: 12.5, color: "var(--muted)" }}>
                      {browseResult.note}
                    </div>
                  )}
                </div>
              </div>

              {/* Right File Inspector */}
              <div className="explorer-preview">
                {filePreview ? (
                  <>
                    <div style={{ fontSize: 12.5, fontWeight: 700, marginBottom: 4, wordBreak: "break-all" }}>
                      {filePreview.path}
                    </div>
                    <div style={{ fontSize: 11.5, color: "var(--muted)", marginBottom: 10 }}>
                      {fmtBytes(filePreview.size_bytes)} · {filePreview.is_binary ? "Binary" : "Text"}
                      {filePreview.truncated ? " (preview truncated)" : ""}
                    </div>
                    <div className="row" style={{ marginBottom: 10, gap: 6 }}>
                      <div className="segmented">
                        <button className={`seg-btn ${previewMode === "text" ? "active" : ""}`} onClick={() => setPreviewMode("text")}>
                          Text
                        </button>
                        <button className={`seg-btn ${previewMode === "hex" ? "active" : ""}`} onClick={() => setPreviewMode("hex")}>
                          Hex
                        </button>
                      </div>
                      <button
                        className="btn sm"
                        disabled={busy}
                        onClick={() => runExportFile(explorerTarget, browsePartNum, browseVolIdx, filePreview.path)}
                      >
                        Export to PC
                      </button>
                    </div>
                    <pre style={{ flex: 1, maxHeight: "none" }}>
                      {previewMode === "hex" ? filePreview.hex_preview : filePreview.text_preview}
                    </pre>
                  </>
                ) : (
                  <div style={{ color: "var(--muted)", fontSize: 12.5, lineHeight: 1.6, margin: "auto", textAlign: "center", padding: 16 }}>
                    <strong>File Inspector</strong>
                    <br />
                    Select any file in the middle pane to inspect its Text or Hex contents, or export a copy to your PC.
                  </div>
                )}
              </div>
            </div>
          </div>
        </div>
      )}

      {/* BOOT CONFIG & MACOS UPDATE MODAL */}
      {bootModalDrive && (
        <div className="modal-backdrop" onClick={() => setBootModalDrive(null)}>
          <div className="modal wide" onClick={(e) => e.stopPropagation()}>
            <div className="card-header">
              <h2>Boot Config &amp; Updates — {bootModalDrive.model}</h2>
              <button className="btn secondary sm" onClick={() => setBootModalDrive(null)}>✕</button>
            </div>
            <p className="subtitle">{espSummary?.access_note ?? "Loading EFI System Partition…"}</p>

            {espSummary && (
              <div style={{ marginBottom: 14 }}>
                <span className={`pill ${espSummary.has_opencore ? "ok" : "warn"}`}>
                  OpenCore: {espSummary.has_opencore ? "Installed" : "Not Found"}
                </span>
                <span className="pill">Kexts: {espSummary.kexts.length}</span>
                <span className="pill">SSDTs: {espSummary.ssdts.length}</span>
                <span className="pill">Drivers: {espSummary.drivers.length}</span>
              </div>
            )}

            <div className="form-grid">
              <div className="field">
                <label>boot-args</label>
                <input value={editBootArgs} onChange={(e) => setEditBootArgs(e.target.value)} />
              </div>
              <div className="field">
                <label>SMBIOS (SystemProductName)</label>
                <input value={editSmbios} onChange={(e) => setEditSmbios(e.target.value)} />
              </div>
              <div className="field">
                <label>SecureBootModel</label>
                <input value={editSecureBoot} onChange={(e) => setEditSecureBoot(e.target.value)} />
              </div>
              <div className="field">
                <label>csr-active-config (Base64)</label>
                <input value={editCsr} onChange={(e) => setEditCsr(e.target.value)} />
              </div>
            </div>

            <div className="row" style={{ marginBottom: 18 }}>
              <button className="btn warn" disabled={busy} onClick={() => promptSaveBootConfig(bootModalDrive)}>
                Backup &amp; Save config.plist
              </button>
            </div>

            <div style={{ borderTop: "1px solid var(--border)", paddingTop: 14 }}>
              <h3>Repair EFI or Prepare for macOS Version Update</h3>
              <p className="subtitle">
                Re-synthesizes a hardware-matched OpenCore 1.0.8 EFI for this computer and chosen macOS release, backs up the prior EFI, and preserves all APFS volumes.
              </p>
              <div className="row">
                <select value={repairTargetMacos} onChange={(e) => setRepairTargetMacos(e.target.value)}>
                  {MACOS_RELEASES.map((r) => (
                    <option key={r.value} value={r.value}>{r.label}</option>
                  ))}
                </select>
                <button className="btn" disabled={busy} onClick={() => promptRepairDriveEfi(bootModalDrive)}>
                  Repair / Update OpenCore EFI
                </button>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* CREATE NEW VM MODAL */}
      {createVmOpen && (
        <div className="modal-backdrop" onClick={() => setCreateVmOpen(false)}>
          <div className="modal wide" onClick={(e) => e.stopPropagation()}>
            <div className="card-header">
              <h2>Create New macOS Virtual Machine</h2>
              <button className="btn secondary sm" onClick={() => setCreateVmOpen(false)}>✕</button>
            </div>
            <div className="form-grid">
              <div className="field">
                <label>VM Name</label>
                <input value={newVmName} onChange={(e) => setNewVmName(e.target.value)} />
              </div>
              <div className="field">
                <label>macOS Release</label>
                <select value={newVmOs} onChange={(e) => setNewVmOs(e.target.value)}>
                  {MACOS_RELEASES.map((r) => (
                    <option key={r.value} value={r.value}>{r.label}</option>
                  ))}
                </select>
              </div>
              <div className="field">
                <label>Architecture</label>
                <select value={newVmArch} onChange={(e) => setNewVmArch(e.target.value)}>
                  <option value="auto">Auto (x86_64 for 12–26, arm64 for 27)</option>
                  <option value="x86_64">x86_64 (WHPX Near-Bare-Metal + Metal GPU)</option>
                  <option value="arm64">ARM64 (vmapple + Ambrosia + Metal GPU)</option>
                </select>
              </div>
              <div className="field">
                <label>GPU / Display</label>
                <select value={newVmGpu} onChange={(e) => setNewVmGpu(e.target.value)}>
                  <option value="reims-vgpu">reims-vgpu (Vulkan Metal GPU)</option>
                  <option value="vmware-svga">GTK Standard Display</option>
                </select>
              </div>
              <div className="field">
                <label>vCPUs</label>
                <input type="number" min={2} max={16} value={newVmCores} onChange={(e) => setNewVmCores(Number(e.target.value))} />
              </div>
              <div className="field">
                <label>Memory (MB)</label>
                <input type="number" min={4096} max={32768} step={2048} value={newVmRamMb} onChange={(e) => setNewVmRamMb(Number(e.target.value))} />
              </div>
              <div className="field">
                <label>Disk Size (GB)</label>
                <input type="number" min={32} step={16} value={newVmDiskGb} onChange={(e) => setNewVmDiskGb(Number(e.target.value))} />
              </div>
              <div className="field">
                <label>Resolution</label>
                <select value={newVmRes} onChange={(e) => setNewVmRes(e.target.value)}>
                  <option value="1920x1080">1920×1080</option>
                  <option value="2560x1440">2560×1440</option>
                  <option value="1280x800">1280×800</option>
                  <option value="3840x2160">3840×2160</option>
                </select>
              </div>
            </div>
            <div className="field" style={{ marginBottom: 14 }}>
              <label>Optional OpenCore / Installer .img Path (defaults to Studio&apos;s built image)</label>
              <input value={newVmBootImg} onChange={(e) => setNewVmBootImg(e.target.value)} placeholder="Leave blank to auto-attach workspace image" />
            </div>
            <div className="row" style={{ justifyContent: "flex-end" }}>
              <button className="btn secondary" onClick={() => setCreateVmOpen(false)}>Cancel</button>
              <button className="btn" onClick={runCreateVm} disabled={busy}>Create Virtual Machine</button>
            </div>
          </div>
        </div>
      )}

      {/* ADVANCED EXISTING VM CONFIGURATION MODAL */}
      {advVm && (
        <div className="modal-backdrop" onClick={() => setAdvVm(null)}>
          <div className="modal wide" onClick={(e) => e.stopPropagation()}>
            <div className="card-header">
              <h2>Advanced VM Configuration — {advVm.name}</h2>
              <button className="btn secondary sm" onClick={() => setAdvVm(null)}>✕</button>
            </div>
            <div className="form-grid">
              <div className="field">
                <label>Display Name</label>
                <input value={advName} onChange={(e) => setAdvName(e.target.value)} />
              </div>
              <div className="field">
                <label>macOS Version</label>
                <select value={advOs} onChange={(e) => setAdvOs(e.target.value)}>
                  {MACOS_RELEASES.map((r) => (
                    <option key={r.value} value={r.value}>{r.label}</option>
                  ))}
                </select>
              </div>
              <div className="field">
                <label>Architecture</label>
                <select value={advArch} onChange={(e) => setAdvArch(e.target.value)}>
                  <option value="x86_64">x86_64 (WHPX / Q35)</option>
                  <option value="arm64">arm64 (vmapple / Ambrosia)</option>
                </select>
              </div>
              <div className="field">
                <label>GPU Mode</label>
                <select value={advGpu} onChange={(e) => setAdvGpu(e.target.value)}>
                  <option value="reims-vgpu">reims-vgpu (Vulkan Metal GUI)</option>
                  <option value="vmware-svga">GTK Standard Display</option>
                </select>
              </div>
              <div className="field">
                <label>vCPU Cores</label>
                <input type="number" min={2} max={32} value={advCores} onChange={(e) => setAdvCores(Number(e.target.value))} />
              </div>
              <div className="field">
                <label>Memory (MB)</label>
                <input type="number" min={4096} max={65536} step={2048} value={advRamMb} onChange={(e) => setAdvRamMb(Number(e.target.value))} />
              </div>
              <div className="field">
                <label>Resolution</label>
                <select value={advRes} onChange={(e) => setAdvRes(e.target.value)}>
                  <option value="1280x800">1280×800 (Fastest)</option>
                  <option value="1920x1080">1920×1080 (Full HD)</option>
                  <option value="2560x1440">2560×1440 (QHD)</option>
                  <option value="3840x2160">3840×2160 (4K)</option>
                </select>
              </div>
              <div className="field">
                <label>SSH Host Forward Port</label>
                <input type="number" min={1024} max={65535} value={advSshPort} onChange={(e) => setAdvSshPort(Number(e.target.value))} />
              </div>
            </div>

            <div className="field" style={{ marginBottom: 10 }}>
              <label>Primary Virtual Disk Path</label>
              <input value={advDiskPath} onChange={(e) => setAdvDiskPath(e.target.value)} />
            </div>
            <div className="field" style={{ marginBottom: 10 }}>
              <label>OpenCore / Installer Boot Image (.img / .iso — x86_64)</label>
              <input value={advBootImg} onChange={(e) => setAdvBootImg(e.target.value)} placeholder="Optional boot image path" />
            </div>
            {advArch === "arm64" && (
              <div className="form-grid">
                <div className="field">
                  <label>ARM64 Auxiliary Disk (aux.img.trimmed)</label>
                  <input value={advAuxPath} onChange={(e) => setAdvAuxPath(e.target.value)} />
                </div>
                <div className="field">
                  <label>Ambrosia Config Bundle (config-gui.cpio)</label>
                  <input value={advCpioPath} onChange={(e) => setAdvCpioPath(e.target.value)} />
                </div>
                <div className="field">
                  <label>VirtualMac ECID</label>
                  <input value={advEcid} onChange={(e) => setAdvEcid(e.target.value)} />
                </div>
              </div>
            )}
            <div className="field" style={{ marginBottom: 16 }}>
              <label>Extra QEMU Command-Line Flags (space-separated)</label>
              <input value={advExtraArgs} onChange={(e) => setAdvExtraArgs(e.target.value)} placeholder="e.g. -d guest_errors" />
            </div>

            <div className="row" style={{ justifyContent: "flex-end" }}>
              <button className="btn secondary" onClick={() => setAdvVm(null)}>Cancel</button>
              <button className="btn" onClick={saveAdvancedVmConfig} disabled={busy}>Save Configuration</button>
            </div>
          </div>
        </div>
      )}

      {/* VM CONSOLE LOGS MODAL */}
      {vmLogs && (
        <div className="modal-backdrop" onClick={() => setVmLogs(null)}>
          <div className="modal wide" onClick={(e) => e.stopPropagation()}>
            <div className="card-header">
              <h2>VM Console Logs — {vmLogs.vm_id}</h2>
              <button className="btn secondary sm" onClick={() => setVmLogs(null)}>✕</button>
            </div>
            {vmLogs.stderr_tail.length > 0 && (
              <>
                <h3>QEMU / Vulkan GPU stderr</h3>
                <pre style={{ maxHeight: 160, marginBottom: 12 }}>{vmLogs.stderr_tail.join("\n")}</pre>
              </>
            )}
            <h3>Guest Serial Console (serial.log)</h3>
            <pre style={{ maxHeight: 260 }}>{vmLogs.serial_tail.join("\n") || "(no serial output yet)"}</pre>
          </div>
        </div>
      )}

      {/* SAFETY CONFIRMATION MODAL */}
      {confirmModal && (
        <div className="modal-backdrop" onClick={() => setConfirmModal(null)}>
          <div className={`modal ${confirmModal.severity}`} onClick={(e) => e.stopPropagation()}>
            <h2>{confirmModal.title}</h2>
            <p className="subtitle">{confirmModal.description}</p>
            <div className="modal-details">
              {confirmModal.details.map((d, i) => (
                <div key={i}>• {d}</div>
              ))}
            </div>
            {confirmModal.requireTypedPhrase && (
              <div style={{ marginBottom: 14 }}>
                <div style={{ fontSize: 12, color: "var(--red)", marginBottom: 6 }}>
                  Type <strong>{confirmModal.requireTypedPhrase}</strong> to confirm:
                </div>
                <input
                  style={{ width: "100%" }}
                  autoFocus
                  placeholder={`Type ${confirmModal.requireTypedPhrase}`}
                  value={typedConfirm}
                  onChange={(e) => setTypedConfirm(e.target.value)}
                />
              </div>
            )}
            <div className="row" style={{ justifyContent: "flex-end" }}>
              <button className="btn secondary" onClick={() => setConfirmModal(null)}>Cancel</button>
              <button
                className={`btn ${confirmModal.severity === "danger" ? "danger" : "warn"}`}
                disabled={confirmDisabled}
                onClick={executeConfirmed}
              >
                {confirmModal.confirmLabel}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
