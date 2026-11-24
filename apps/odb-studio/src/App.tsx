import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Tab = "scan" | "efi" | "flash" | "lab" | "vm";
type DriveSubTab = "browser" | "bootconfig" | "overview";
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
  subsystem_id?: string;
}

interface HardwareProfile {
  hostname: string;
  os_host: string;
  arch: string;
  cpu: CpuInfo[];
  board: { manufacturer: string; product: string; bios_version: string };
  gpus: GpuDevice[];
  acpi_tables_detected: string[];
}

interface BuildPlan {
  target_macos: string;
  recommended_smbios: string;
  boot_args: string;
  required_ssdt_patches: string[];
  required_kexts: string[];
  opencore_quirks: string[];
}

interface PartitionInfo {
  partition_number: number;
  offset_bytes: number;
  size_bytes: number;
  gpt_type_guid: string;
  filesystem_kind: string;
  drive_letter?: string | null;
  volume_guid_path?: string | null;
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

interface MacDriveInspectSummary {
  drive: TargetDriveInfo;
  raw_header_status: string;
  efi_entries: string[];
  recommendations: string[];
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
  raw_config_plist_preview?: string | null;
  access_note: string;
}

interface NativeVmRuntime {
  qemu_x86_exe?: string | null;
  qemu_arm64_exe?: string | null;
  qemu_img_exe?: string | null;
  has_reims_vgpu: boolean;
  reims_rom_path?: string | null;
  ambrosia_bin_path?: string | null;
  ovmf_code_path?: string | null;
  ovmf_vars_path?: string | null;
  default_accel_x86: string;
  default_accel_arm64: string;
  notes: string[];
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

interface MacOS27ExtractSummary {
  ipsw_url: string;
  ipsw_total_bytes: number;
  total_zip_entries: number;
  vma2_entries: string[];
  extracted_files: string[];
  x86_porting_summary: string[];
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

interface PendingConfirm {
  severity: "danger" | "warn";
  title: string;
  description: string;
  details: string[];
  requireTypedPhrase?: string;
  confirmLabel: string;
  onConfirm: () => Promise<void>;
}

const MACOS_RELEASES = [
  { value: "monterey-12.7", label: "macOS Monterey (12.7 — x86_64 WHPX/Bare-Metal)" },
  { value: "ventura-13.6", label: "macOS Ventura (13.6 — x86_64 WHPX/Bare-Metal)" },
  { value: "sonoma-14", label: "macOS Sonoma (14 — x86_64 WHPX / arm64)" },
  { value: "sequoia-15", label: "macOS Sequoia (15 — x86_64 WHPX / arm64)" },
  { value: "tahoe-26", label: "macOS Tahoe (26.6.2 — Fastest x86_64 WHPX + Metal)" },
  { value: "goldengate-27", label: "macOS 27 Golden Gate (arm64 vmapple + Metal)" },
];

const QUICK_JUMPS_APFS = [
  { label: "/", path: "/" },
  { label: "Applications", path: "/Applications" },
  { label: "Users", path: "/Users" },
  { label: "Library", path: "/Library" },
  { label: "CoreServices", path: "/System/Library/CoreServices" },
  { label: "Extensions", path: "/System/Library/Extensions" },
];

const QUICK_JUMPS_EFI = [
  { label: "/", path: "/" },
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

export default function App() {
  const [tab, setTab] = useState<Tab>("scan");
  const [busy, setBusy] = useState(false);
  const [statusLine, setStatusLine] = useState<string>("Ready. Click 'Scan This Machine' to begin.");
  const [cliExpanded, setCliExpanded] = useState(false);
  const [logEntries, setLogEntries] = useState<string[]>([
    "[init] OpenDarwinBoot Studio v0.2.1 ready.",
  ]);

  const [workspace, setWorkspace] = useState<WorkspaceInfo | null>(null);
  const [targetMacOS, setTargetMacOS] = useState("tahoe-26");
  const [profile, setProfile] = useState<HardwareProfile | null>(null);
  const [plan, setPlan] = useState<BuildPlan | null>(null);
  const [bundleOpenCore, setBundleOpenCore] = useState(true);

  // Tab 3: Full-Featured macOS Drive Manager & File Explorer state
  const [drives, setDrives] = useState<TargetDriveInfo[]>([]);
  const [selectedDrivePath, setSelectedDrivePath] = useState<string>("");
  const [driveSubTab, setDriveSubTab] = useState<DriveSubTab>("browser");
  const [inspectedDrive, setInspectedDrive] = useState<MacDriveInspectSummary | null>(null);
  const [espSummary, setEspSummary] = useState<EspBootConfigSummary | null>(null);
  const [editBootArgs, setEditBootArgs] = useState("");
  const [editSmbios, setEditSmbios] = useState("");
  const [editSecureBoot, setEditSecureBoot] = useState("");
  const [editCsr, setEditCsr] = useState("");
  const [repairTargetMacos, setRepairTargetMacos] = useState("sequoia-15");
  const [browsePartNum, setBrowsePartNum] = useState<number>(2);
  const [browseVolIdx, setBrowseVolIdx] = useState<number>(0);
  const [browsePath, setBrowsePath] = useState<string>("/");
  const [browseResult, setBrowseResult] = useState<DriveBrowseResult | null>(null);
  const [browseError, setBrowseError] = useState<string | null>(null);
  const [fsFilter, setFsFilter] = useState<string>("");
  const [fsSort, setFsSort] = useState<SortField>("name");
  const [filePreview, setFilePreview] = useState<ApfsFilePreview | null>(null);
  const [previewMode, setPreviewMode] = useState<"text" | "hex">("text");
  const [customImagePath, setCustomImagePath] = useState<string>("");
  const [flashPct, setFlashPct] = useState<number | null>(null);

  // Tab 4: Kernel, Ambrosia & Binary Lab state
  const [machoPath, setMachoPath] = useState("");
  const [signIdent, setSignIdent] = useState("org.opendarwinboot.signed");
  const [ambrosiaSummary, setAmbrosiaSummary] = useState<AmbrosiaUnpackSummary | null>(null);

  // Tab 5: Full-Featured Virtual Machines state
  const [nativeRuntime, setNativeRuntime] = useState<NativeVmRuntime | null>(null);
  const [managedVms, setManagedVms] = useState<ManagedVm[]>([]);
  const [vmLogs, setVmLogs] = useState<VmLogSnapshot | null>(null);
  const [editingVmId, setEditingVmId] = useState<string | null>(null);
  const [editVmCores, setEditVmCores] = useState(8);
  const [editVmRamMb, setEditVmRamMb] = useState(12288);
  const [editVmRes, setEditVmRes] = useState("1920x1080");
  const [editVmGpu, setEditVmGpu] = useState("reims-vgpu");

  const [newVmName, setNewVmName] = useState("macOS Tahoe x86_64 (WHPX + Metal)");
  const [newVmOs, setNewVmOs] = useState("tahoe-26");
  const [newVmArch, setNewVmArch] = useState("auto");
  const [newVmGpu, setNewVmGpu] = useState("reims-vgpu");
  const [newVmCores, setNewVmCores] = useState(8);
  const [newVmRamMb, setNewVmRamMb] = useState(12288);
  const [newVmDiskGb, setNewVmDiskGb] = useState(64);
  const [newVmRes, setNewVmRes] = useState("1920x1080");
  const [newVmBootImg, setNewVmBootImg] = useState("");
  const [showAdvancedVmTools, setShowAdvancedVmTools] = useState(false);
  const [exportBackend, setExportBackend] = useState("proxmox-qemu");
  const [mac27Summary, setMac27Summary] = useState<MacOS27ExtractSummary | null>(null);

  const [confirmModal, setConfirmModal] = useState<PendingConfirm | null>(null);
  const [typedConfirm, setTypedConfirm] = useState("");

  function appendLog(msg: string) {
    const ts = new Date().toLocaleTimeString();
    setLogEntries((prev) => [`[${ts}] ${msg}`, ...prev].slice(0, 150));
  }

  async function refreshWorkspace() {
    try {
      const ws = await invoke<WorkspaceInfo>("cmd_get_workspace_info");
      setWorkspace(ws);
    } catch (e) {
      appendLog(`Workspace check warning: ${String(e)}`);
    }
  }

  async function refreshVmDashboard() {
    try {
      const [rt, vms] = await Promise.all([
        invoke<NativeVmRuntime>("cmd_detect_native_vm_runtime"),
        invoke<ManagedVm[]>("cmd_list_managed_vms"),
      ]);
      setNativeRuntime(rt);
      setManagedVms(vms);
    } catch (e) {
      appendLog(`VM refresh warning: ${String(e)}`);
    }
  }

  useEffect(() => {
    refreshWorkspace();
    const unlisten1 = listen<{ pct: number }>("flash-progress", (e) => {
      setFlashPct(e.payload.pct);
      setStatusLine(`Flashing raw disk image: ${e.payload.pct}%`);
    });
    const unlisten2 = listen<string>("odb-status", (e) => {
      setStatusLine(e.payload);
      appendLog(e.payload);
    });
    return () => {
      unlisten1.then((f) => f());
      unlisten2.then((f) => f());
    };
  }, []);

  useEffect(() => {
    if (tab === "vm") {
      refreshVmDashboard();
    } else if (tab === "flash" && drives.length === 0) {
      runListDrives();
    }
  }, [tab]);

  function requestConfirm(cfg: PendingConfirm) {
    setTypedConfirm("");
    setConfirmModal(cfg);
  }

  async function executeConfirmed() {
    if (!confirmModal) return;
    const action = confirmModal.onConfirm;
    setConfirmModal(null);
    setTypedConfirm("");
    await action();
  }

  async function runRelaunchAdmin() {
    try {
      await invoke<string>("cmd_relaunch_as_admin");
    } catch (e) {
      const err = `Elevation error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    }
  }

  async function runScan() {
    setBusy(true);
    setStatusLine("Scanning hardware and solving OpenCore compatibility plan...");
    try {
      const p = await invoke<HardwareProfile>("cmd_probe_host");
      setProfile(p);
      const b = await invoke<BuildPlan>("cmd_solve_plan", {
        targetMacos: targetMacOS,
        catalogPath: null,
      });
      setPlan(b);
      appendLog(JSON.stringify({ profile: p, plan: b }, null, 2));
      setStatusLine(`Scan complete: ${p.hostname} -> SMBIOS ${b.recommended_smbios}`);
    } catch (e) {
      const err = `Error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  async function runSynthesize() {
    setBusy(true);
    setStatusLine("Synthesizing OpenCore EFI, ACPI SSDTs, and validating config.plist...");
    try {
      const res = await invoke("cmd_synthesize_efi", {
        targetMacos: targetMacOS,
        outputDir: null,
        lpcScope: null,
        bundleOpencore: bundleOpenCore,
        cacheDir: null,
      });
      appendLog(JSON.stringify(res, null, 2));
      await refreshWorkspace();
      setStatusLine("OpenCore EFI built and validated successfully.");
    } catch (e) {
      const err = `Error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  async function runInjectVmGpuKexts() {
    setBusy(true);
    try {
      const msg = await invoke<string>("cmd_inject_vm_gpu_kexts", { efiDir: null });
      appendLog(msg);
      setStatusLine(msg);
    } catch (e) {
      const err = `GPU kext injection error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  function promptFetchRecovery() {
    const slug = targetMacOS.split("-")[0];
    requestConfirm({
      severity: "warn",
      title: "Download macOS Recovery Image (~700 MB)?",
      description:
        "Downloads Apple's BaseSystem.dmg and .chunklist from osrecovery.apple.com into your local OpenDarwinBoot workspace and verifies every SHA-256 chunk.",
      details: [
        `Target macOS release: ${targetMacOS} (slug: ${slug})`,
        `Destination: ${workspace?.recovery_dir ?? "AppData/workspace/studio_recovery"}`,
        "Impact: Uses ~700 MB disk space. Does NOT modify any physical drives.",
      ],
      confirmLabel: "Download & Verify Recovery",
      onConfirm: async () => {
        setBusy(true);
        try {
          const res = await invoke("cmd_fetch_recovery", {
            osSlug: slug,
            outputDir: null,
          });
          appendLog(JSON.stringify(res, null, 2));
          await refreshWorkspace();
        } catch (e) {
          const err = `Error: ${String(e)}`;
          setStatusLine(err);
          appendLog(err);
        } finally {
          setBusy(false);
        }
      },
    });
  }

  async function runListDrives() {
    setBusy(true);
    try {
      const d = await invoke<TargetDriveInfo[]>("cmd_list_drives");
      setDrives(d);
      const preferred =
        d.find((x) => x.has_macos_partitions) ||
        d.find((x) => !x.is_system_disk) ||
        d[0];
      if (preferred && !selectedDrivePath) {
        setSelectedDrivePath(preferred.device_path);
      }
      appendLog(`Scanned ${d.length} drive(s).`);
    } catch (e) {
      const err = `Error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  async function selectAndInspectDrive(drive: TargetDriveInfo) {
    setSelectedDrivePath(drive.device_path);
    setFilePreview(null);
    setBrowseResult(null);
    setBrowseError(null);
    setFsFilter("");
    setBusy(true);
    try {
      const [insp, esp] = await Promise.all([
        invoke<MacDriveInspectSummary>("cmd_inspect_macos_drive", {
          devicePath: drive.device_path,
        }),
        drive.has_efi_partition
          ? invoke<EspBootConfigSummary>("cmd_inspect_esp", {
              devicePath: drive.device_path,
            }).catch(() => null)
          : Promise.resolve(null),
      ]);
      setInspectedDrive(insp);
      setEspSummary(esp);
      if (esp) {
        setEditBootArgs(esp.boot_args ?? "");
        setEditSmbios(esp.smbios_model ?? "");
        setEditSecureBoot(esp.secure_boot_model ?? "");
        setEditCsr(esp.csr_active_config_b64 ?? "");
      }
      const firstMac = drive.partitions.find((p) => p.is_macos);
      const firstEfi = drive.partitions.find((p) => p.is_efi);
      const defaultPart = firstMac?.partition_number ?? firstEfi?.partition_number ?? 1;
      setBrowsePartNum(defaultPart);
      setBrowsePath("/");
      try {
        // Pass volumeIndex: null so backend auto-selects System / Data / Standard volume!
        const br = await invoke<DriveBrowseResult>("cmd_browse_drive", {
          devicePath: drive.device_path,
          partitionNumber: defaultPart,
          volumeIndex: null,
          path: "/",
        });
        setBrowseResult(br);
        setBrowseError(null);
        if (br.apfs_container?.volumes?.length) {
          const matched = br.apfs_container.volumes.find((v) =>
            br.filesystem_kind.includes(v.name)
          );
          setBrowseVolIdx(matched ? matched.index : 0);
        } else {
          setBrowseVolIdx(0);
        }
      } catch (be) {
        const msg = String(be);
        setBrowseError(msg);
        appendLog(`Filesystem browse error: ${msg}`);
      }
    } catch (e) {
      const err = `Error: ${String(e)}`;
      setBrowseError(err);
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  async function runBrowse(
    targetPath: string,
    partNum: number,
    volIdx: number | null,
    dirPath: string
  ) {
    setBusy(true);
    setFilePreview(null);
    setBrowseError(null);
    try {
      const br = await invoke<DriveBrowseResult>("cmd_browse_drive", {
        devicePath: targetPath,
        partitionNumber: partNum,
        volumeIndex: volIdx,
        path: dirPath,
      });
      setBrowsePartNum(partNum);
      if (volIdx !== null) {
        setBrowseVolIdx(volIdx);
      } else if (br.apfs_container?.volumes?.length) {
        const matched = br.apfs_container.volumes.find((v) =>
          br.filesystem_kind.includes(v.name)
        );
        setBrowseVolIdx(matched ? matched.index : 0);
      }
      setBrowsePath(dirPath);
      setBrowseResult(br);
      setStatusLine(`Browsing ${targetPath} P${partNum} (${br.filesystem_kind}): ${dirPath}`);
    } catch (e) {
      const err = String(e);
      setBrowseError(err);
      setStatusLine(`Browse error: ${err}`);
      appendLog(`Browse error: ${err}`);
    } finally {
      setBusy(false);
    }
  }

  async function runReadFile(targetPath: string, partNum: number, volIdx: number, fullPath: string) {
    setBusy(true);
    try {
      const fp = await invoke<ApfsFilePreview>("cmd_read_drive_file", {
        devicePath: targetPath,
        partitionNumber: partNum,
        volumeIndex: volIdx,
        filePath: fullPath,
      });
      setFilePreview(fp);
      setPreviewMode(fp.is_binary ? "hex" : "text");
      setStatusLine(`Loaded ${fullPath} (${fmtBytes(fp.size_bytes)})`);
    } catch (e) {
      const err = `Read file error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  async function runExportFile(targetPath: string, partNum: number, volIdx: number, fullPath: string) {
    setBusy(true);
    try {
      const msg = await invoke<string>("cmd_export_drive_file", {
        devicePath: targetPath,
        partitionNumber: partNum,
        volumeIndex: volIdx,
        filePath: fullPath,
      });
      setStatusLine(msg);
      appendLog(msg);
    } catch (e) {
      const err = `Export error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  function promptSaveBootConfig(drive: TargetDriveInfo) {
    requestConfirm({
      severity: "warn",
      title: `Save OpenCore config.plist on ${drive.model}?`,
      description:
        "Backs up the existing EFI/OC/config.plist to config.plist.odb-backup-<timestamp> on the drive's EFI System Partition and applies your edits. Your APFS macOS volumes are untouched.",
      details: [
        `Target Disk: ${drive.device_path} (${drive.model})`,
        `boot-args: ${editBootArgs || "(unchanged)"}`,
        `SystemProductName (SMBIOS): ${editSmbios || "(unchanged)"}`,
        `SecureBootModel: ${editSecureBoot || "(unchanged)"}`,
        `csr-active-config: ${editCsr || "(unchanged)"}`,
      ],
      confirmLabel: "Backup & Save config.plist",
      onConfirm: async () => {
        setBusy(true);
        try {
          const res = await invoke("cmd_edit_boot_config", {
            devicePath: drive.device_path,
            bootArgs: editBootArgs,
            smbiosModel: editSmbios,
            secureBootModel: editSecureBoot,
            csrActiveConfigB64: editCsr,
          });
          appendLog(JSON.stringify(res, null, 2));
          await selectAndInspectDrive(drive);
        } catch (e) {
          const err = `Edit error: ${String(e)}`;
          setStatusLine(err);
          appendLog(err);
        } finally {
          setBusy(false);
        }
      },
    });
  }

  function promptRepairDriveEfi(drive: TargetDriveInfo) {
    requestConfirm({
      severity: "warn",
      title: `Repair / Update OpenCore EFI on ${drive.model} for ${repairTargetMacos}?`,
      description:
        "Probes THIS computer's hardware, synthesizes a fresh hardware-matched OpenCore 1.0.8 EFI + ACPI SSDTs + kexts validated with ocvalidate for the chosen macOS version, backs up the drive's previous EFI folder, and installs the new EFI to its ESP. Your APFS macOS data is NOT wiped.",
      details: [
        `Target Drive: ${drive.device_path} — ${drive.model}`,
        `Target macOS Version / Update: ${repairTargetMacos}`,
        "Safety: Existing EFI is renamed to EFI.odb-backup-<timestamp>. APFS volumes stay intact.",
      ],
      confirmLabel: "Synthesize & Install Hardware-Matched EFI",
      onConfirm: async () => {
        setBusy(true);
        try {
          const res = await invoke("cmd_repair_drive_efi", {
            devicePath: drive.device_path,
            targetMacos: repairTargetMacos,
          });
          appendLog(JSON.stringify(res, null, 2));
          await refreshWorkspace();
          await selectAndInspectDrive(drive);
        } catch (e) {
          const err = `Repair EFI error: ${String(e)}`;
          setStatusLine(err);
          appendLog(err);
        } finally {
          setBusy(false);
        }
      },
    });
  }

  function promptBuildImage() {
    if (!workspace?.has_efi) {
      setStatusLine("Build an EFI in tab 2 ('Driver & EFI Builder') before creating a bootable .img.");
      return;
    }
    requestConfirm({
      severity: "warn",
      title: "Build UEFI Bootable Disk Image (.img)?",
      description:
        "Creates a raw GPT + FAT32 bootable disk image file inside your local workspace containing your synthesized OpenCore EFI (and Apple Recovery if downloaded).",
      details: [
        `EFI Source: ${workspace.efi_dir}`,
        `Include Recovery: ${workspace.has_recovery ? `Yes (${workspace.recovery_dir})` : "No (EFI-only boot image)"}`,
        `Output Image: ${workspace.image_path}`,
      ],
      confirmLabel: "Build .img File",
      onConfirm: async () => {
        setBusy(true);
        try {
          const res = await invoke("cmd_build_image", {
            efiDir: null,
            recoveryDir: null,
            outputPath: null,
            espMb: 256,
            recoveryMb: 800,
          });
          appendLog(JSON.stringify(res, null, 2));
          await refreshWorkspace();
        } catch (e) {
          const err = `Error: ${String(e)}`;
          setStatusLine(err);
          appendLog(err);
        } finally {
          setBusy(false);
        }
      },
    });
  }

  function promptFlashDrive(drive: TargetDriveInfo) {
    if (!workspace?.has_image) {
      setStatusLine("Build a bootable .img first before raw flashing a physical drive.");
      return;
    }
    const isMacNonUsb = !drive.is_removable_usb && drive.has_macos_partitions;
    requestConfirm({
      severity: "danger",
      title: `PERMANENTLY ERASE & FLASH ${drive.model}?`,
      description:
        "WARNING: Raw flashing overwrites the GPT partition table and EVERY partition on this physical disk. All existing files and macOS APFS volumes will be permanently destroyed.",
      details: [
        `Target Disk: ${drive.device_path} — ${drive.model}`,
        `Bus & Size: ${drive.bus_type} — ${(drive.size_bytes / 1e9).toFixed(1)} GB`,
        `Existing Layout: ${drive.macos_summary ?? `${drive.partitions.length} partition(s)`}`,
        `Source Image: ${workspace.image_path}`,
      ],
      requireTypedPhrase: "ERASE",
      confirmLabel: "Permanently Erase & Flash",
      onConfirm: async () => {
        setBusy(true);
        setFlashPct(0);
        try {
          const res = await invoke("cmd_flash_usb", {
            imagePath: null,
            devicePath: drive.device_path,
            allowMacosDrive: isMacNonUsb,
          });
          appendLog(JSON.stringify(res, null, 2));
        } catch (e) {
          const err = `Error: ${String(e)}`;
          setStatusLine(err);
          appendLog(err);
        } finally {
          setBusy(false);
        }
      },
    });
  }

  async function runCreateVm() {
    if (!newVmName.trim()) return;
    setBusy(true);
    try {
      const vm = await invoke<ManagedVm>("cmd_create_managed_vm", {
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
      appendLog(`Created VM '${vm.name}' (${vm.arch}, ${vm.gpu_mode})`);
      await refreshVmDashboard();
    } catch (e) {
      const err = `Create VM error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  function startEditingVm(vm: ManagedVm) {
    setEditingVmId(vm.id);
    setEditVmCores(vm.cpu_cores);
    setEditVmRamMb(vm.memory_mb);
    setEditVmRes(vm.resolution);
    setEditVmGpu(vm.gpu_mode);
  }

  async function saveVmEdits(vmId: string) {
    setBusy(true);
    try {
      await invoke<ManagedVm>("cmd_update_vm_config", {
        req: {
          vm_id: vmId,
          cpu_cores: Number(editVmCores) || 8,
          memory_mb: Number(editVmRamMb) || 12288,
          resolution: editVmRes,
          gpu_mode: editVmGpu,
          boot_img_path: null,
        },
      });
      setEditingVmId(null);
      await refreshVmDashboard();
    } catch (e) {
      const err = `Update VM error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  async function runStartVm(vm: ManagedVm) {
    setBusy(true);
    try {
      const started = await invoke<ManagedVm>("cmd_start_managed_vm", { vmId: vm.id });
      appendLog(`Launched VM '${started.name}': ${started.status_note}`);
      await refreshVmDashboard();
    } catch (e) {
      const err = `Launch VM error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  async function runStopVm(vm: ManagedVm) {
    setBusy(true);
    try {
      await invoke<ManagedVm>("cmd_stop_managed_vm", { vmId: vm.id });
      await refreshVmDashboard();
    } catch (e) {
      const err = `Stop VM error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  async function runViewVmLogs(vm: ManagedVm) {
    setBusy(true);
    try {
      const snap = await invoke<VmLogSnapshot>("cmd_read_vm_logs", { vmId: vm.id });
      setVmLogs(snap);
      setStatusLine(`Loaded live serial & GPU logs for '${vm.name}'.`);
    } catch (e) {
      const err = `Log read error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  function promptDeleteVm(vm: ManagedVm) {
    requestConfirm({
      severity: "danger",
      title: `Delete Virtual Machine '${vm.name}'?`,
      description:
        "Stops the VM if running, removes it from OpenDarwinBoot's VM registry, and permanently deletes its virtual disk directory in your Studio workspace.",
      details: [
        `VM ID: ${vm.id} (${vm.macos_version} / ${vm.arch})`,
        `Directory: ${vm.vm_dir}`,
      ],
      requireTypedPhrase: "DELETE",
      confirmLabel: "Delete VM & Disk",
      onConfirm: async () => {
        setBusy(true);
        try {
          await invoke("cmd_delete_managed_vm", { vmId: vm.id, deleteFiles: true });
          if (vmLogs?.vm_id === vm.id) setVmLogs(null);
          await refreshVmDashboard();
        } catch (e) {
          const err = `Delete VM error: ${String(e)}`;
          setStatusLine(err);
          appendLog(err);
        } finally {
          setBusy(false);
        }
      },
    });
  }

  async function runInspectMacho() {
    if (!machoPath.trim()) return;
    setBusy(true);
    try {
      const res = await invoke("cmd_inspect_macho", { path: machoPath.trim() });
      appendLog(JSON.stringify(res, null, 2));
      setStatusLine(`Inspected Mach-O binary: ${machoPath.trim()}`);
    } catch (e) {
      const err = `Error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  async function runInspectAmbrosia() {
    setBusy(true);
    try {
      const res = await invoke<AmbrosiaUnpackSummary>("cmd_inspect_ambrosia", { path: null });
      setAmbrosiaSummary(res);
      appendLog(JSON.stringify(res, null, 2));
    } catch (e) {
      const err = `Ambrosia unpack error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  function promptSignMacho() {
    if (!machoPath.trim()) return;
    const outPath = `${machoPath.trim()}.signed`;
    requestConfirm({
      severity: "warn",
      title: "Ad-Hoc SHA-256 Sign Mach-O Binary?",
      description:
        "Writes a newly signed Mach-O binary alongside the original file with a fresh SHA-256 CS_CodeDirectory (LC_CODE_SIGNATURE). The original input file is left untouched.",
      details: [
        `Input: ${machoPath.trim()}`,
        `Output: ${outPath}`,
        `Identifier: ${signIdent.trim()}`,
      ],
      confirmLabel: "Write Signed Binary",
      onConfirm: async () => {
        setBusy(true);
        try {
          const res = await invoke("cmd_sign_macho", {
            inputPath: machoPath.trim(),
            outputPath: outPath,
            identifier: signIdent.trim(),
          });
          appendLog(JSON.stringify(res, null, 2));
          setStatusLine(`Signed binary written to ${outPath}`);
        } catch (e) {
          const err = `Error: ${String(e)}`;
          setStatusLine(err);
          appendLog(err);
        } finally {
          setBusy(false);
        }
      },
    });
  }

  async function runAnalyzeMacos27() {
    setBusy(true);
    try {
      const res = await invoke<MacOS27ExtractSummary>("cmd_analyze_macos27", {
        ipswUrl: null,
      });
      setMac27Summary(res);
      appendLog(JSON.stringify(res, null, 2));
    } catch (e) {
      const err = `Error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  async function runExportVm() {
    setBusy(true);
    try {
      const res = await invoke("cmd_export_vm_bundle", {
        vmName: newVmName.trim() || "opendarwin-macos",
        backend: exportBackend,
        targetMacos: newVmOs,
        cpuCores: Number(newVmCores) || 8,
        memoryMb: Number(newVmRamMb) || 12288,
        diskGb: Number(newVmDiskGb) || 64,
        gpuBdf: null,
      });
      appendLog(JSON.stringify(res, null, 2));
    } catch (e) {
      const err = `Error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  const selectedDrive = drives.find((d) => d.device_path === selectedDrivePath) || null;
  const activeBrowseTarget = browseResult?.device_path || selectedDrivePath;
  const isBrowsingApfs = browseResult?.filesystem_kind?.startsWith("APFS") ?? false;

  const filteredEntries = (browseResult?.entries ?? [])
    .filter((e) => !fsFilter.trim() || e.name.toLowerCase().includes(fsFilter.trim().toLowerCase()))
    .sort((a, b) => {
      // Directories always first
      if (a.kind === "dir" && b.kind !== "dir") return -1;
      if (a.kind !== "dir" && b.kind === "dir") return 1;
      if (fsSort === "size") return (b.size_bytes ?? 0) - (a.size_bytes ?? 0);
      if (fsSort === "kind") return a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name);
      return a.name.localeCompare(b.name);
    });

  const confirmDisabled =
    confirmModal?.requireTypedPhrase !== undefined &&
    typedConfirm.trim().toUpperCase() !== confirmModal.requireTypedPhrase;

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

  return (
    <div className="layout">
      <aside className="sidebar">
        <div className="brand">
          OpenDarwinBoot
          <span>Universal macOS Driver, Drive &amp; VM Studio</span>
        </div>
        <button className={`nav-btn ${tab === "scan" ? "active" : ""}`} onClick={() => setTab("scan")}>
          1. Hardware Scan &amp; Plan
        </button>
        <button className={`nav-btn ${tab === "efi" ? "active" : ""}`} onClick={() => setTab("efi")}>
          2. Driver &amp; EFI Builder
        </button>
        <button className={`nav-btn ${tab === "flash" ? "active" : ""}`} onClick={() => setTab("flash")}>
          3. macOS Drive Manager
        </button>
        <button className={`nav-btn ${tab === "lab" ? "active" : ""}`} onClick={() => setTab("lab")}>
          4. Kernel &amp; Ambrosia Lab
        </button>
        <button className={`nav-btn ${tab === "vm" ? "active" : ""}`} onClick={() => setTab("vm")}>
          5. Virtual Machines
        </button>

        {workspace && (
          <div style={{ marginTop: "auto", padding: "10px 6px", fontSize: 11, color: "var(--muted)", borderTop: "1px solid var(--border)" }}>
            <div style={{ marginBottom: 6 }}>
              <strong>Workspace Status</strong>
            </div>
            <div>
              <span className={`pill ${workspace.has_efi ? "ok" : ""}`}>EFI: {workspace.has_efi ? "Ready" : "None"}</span>
              <span className={`pill ${workspace.has_recovery ? "ok" : ""}`}>Recovery: {workspace.has_recovery ? "Ready" : "None"}</span>
              <span className={`pill ${workspace.has_image ? "ok" : ""}`}>.img: {workspace.has_image ? "Ready" : "None"}</span>
              <span className={`pill ${workspace.is_elevated ? "ok" : "warn"}`}>
                {workspace.is_elevated ? "Administrator" : "Standard User"}
              </span>
            </div>
            {!workspace.is_elevated && (
              <button
                className="btn warn sm"
                style={{ width: "100%", marginTop: 8 }}
                onClick={runRelaunchAdmin}
              >
                Relaunch as Admin (UAC)
              </button>
            )}
          </div>
        )}
      </aside>

      <main className="main">
        <div className="header">
          <h1>
            {tab === "scan" && "Hardware Telemetry & Compatibility Solver"}
            {tab === "efi" && "OpenCore EFI, ACPI SSDT & Driver Synthesizer"}
            {tab === "flash" && "macOS Drive Manager — APFS Explorer, Boot Config & Imager"}
            {tab === "lab" && "Mach-O, KernelCollection (.kc) & Ambrosia Unpacker"}
            {tab === "vm" && "macOS Virtual Machines — Creator & Native Desktop GUI"}
          </h1>
          <div className="row">
            <select value={targetMacOS} onChange={(e) => setTargetMacOS(e.target.value)} disabled={busy}>
              {MACOS_RELEASES.map((r) => (
                <option key={r.value} value={r.value}>
                  {r.label}
                </option>
              ))}
            </select>
            <button className="btn" onClick={runScan} disabled={busy}>
              {busy ? "Working..." : "Scan This Machine"}
            </button>
          </div>
        </div>

        <div className="status-banner">
          <span>
            <strong>{busy ? "Working:" : "Status:"}</strong> {statusLine}
          </span>
          {flashPct !== null && <span className="pill ok">Flash {flashPct}%</span>}
        </div>

        {tab === "scan" && (
          <div className="grid">
            <div className="card">
              <h3>Host Silicon &amp; Board</h3>
              {profile ? (
                <>
                  <div>
                    <strong>{profile.hostname}</strong> ({profile.os_host} / {profile.arch})
                  </div>
                  <div>
                    {profile.board.manufacturer} {profile.board.product} (BIOS {profile.board.bios_version})
                  </div>
                  {profile.cpu.map((c, idx) => (
                    <div key={idx} style={{ marginTop: 8 }}>
                      <div>
                        {c.name} ({c.cores}C / {c.logical_processors}T)
                      </div>
                      <span className={`pill ${c.has_avx2 ? "ok" : "warn"}`}>AVX2: {String(c.has_avx2)}</span>
                      <span className={`pill ${c.has_avx512 ? "ok" : "warn"}`}>AVX-512: {String(c.has_avx512)}</span>
                    </div>
                  ))}
                </>
              ) : (
                <div style={{ color: "var(--muted)" }}>
                  Run a scan to inspect CPUID, GPUs, and ACPI tables without freezing the UI.
                </div>
              )}
            </div>
            <div className="card">
              <h3>Detected GPUs &amp; Driver Plan</h3>
              {profile?.gpus.map((g, i) => (
                <div key={i} style={{ marginBottom: 8 }}>
                  <strong>{g.name}</strong> ({g.vendor_id}:{g.device_id})
                </div>
              ))}
              {plan && (
                <div>
                  <div className="pill ok">SMBIOS: {plan.recommended_smbios}</div>
                  {plan.required_kexts.map((k) => (
                    <span className="pill" key={k}>
                      {k}
                    </span>
                  ))}
                </div>
              )}
            </div>
          </div>
        )}

        {tab === "efi" && (
          <div className="card">
            <h3>Synthesize OpenCore 1.0.8 EFI + ACPI Hotpatches + Metal VM GPU Drivers</h3>
            <p style={{ fontSize: 13, color: "var(--muted)", marginTop: 0 }}>
              Output Folder: <code>{workspace?.efi_dir ?? "(loading workspace...)"}</code>
            </p>
            <div className="row" style={{ marginBottom: 12 }}>
              <label className="row" style={{ fontSize: 13 }}>
                <input
                  type="checkbox"
                  checked={bundleOpenCore}
                  onChange={(e) => setBundleOpenCore(e.target.checked)}
                />
                Download &amp; Bundle OpenCore 1.0.8 + Validate with ocvalidate
              </label>
            </div>
            <div className="row">
              <button className="btn" onClick={runSynthesize} disabled={busy}>
                {busy ? "Synthesizing..." : "1. Build & Validate OpenCore EFI"}
              </button>
              <button
                className="btn secondary"
                onClick={runInjectVmGpuKexts}
                disabled={busy || !workspace?.has_efi}
              >
                2. Inject x86_64 Metal Vulkan VM GPU Kexts (Graft + ReimsGraphics)
              </button>
              <span style={{ color: "var(--muted)", fontSize: 13 }}>Target: {targetMacOS}</span>
            </div>
          </div>
        )}

        {tab === "flash" && (
          <>
            {workspace && !workspace.is_elevated && (
              <div className="status-banner" style={{ borderColor: "#7c5b19", background: "#231a08" }}>
                <span>
                  <strong>Administrator Required for Physical Mac Drives:</strong> Windows blocks unprivileged raw reads on <code>\\.\PhysicalDriveN</code> APFS &amp; EFI partitions. Click to elevate with UAC.
                </span>
                <button className="btn warn sm" onClick={runRelaunchAdmin}>
                  Relaunch as Administrator (UAC)
                </button>
              </div>
            )}

            <div className="card">
              <h3>Connected Drives, macOS Volumes &amp; Boot Disk Creator</h3>
              <div className="row" style={{ marginBottom: 12 }}>
                <button className="btn" onClick={runListDrives} disabled={busy}>
                  Refresh Physical Drives
                </button>
                <button className="btn secondary" onClick={promptFetchRecovery} disabled={busy}>
                  Fetch Apple Recovery (~700 MB)
                </button>
                <button className="btn secondary" onClick={promptBuildImage} disabled={busy}>
                  Build Bootable .img
                </button>
              </div>

              {drives.map((d) => {
                const isSelected = d.device_path === selectedDrivePath;
                return (
                  <div
                    key={d.device_path}
                    className={`drive-item ${d.has_macos_partitions ? "mac-highlight" : ""}`}
                    style={isSelected ? { boxShadow: "0 0 0 1px var(--accent)" } : undefined}
                  >
                    <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
                      <div>
                        <strong>{d.device_path}</strong> — {d.model} ({d.bus_type}, {d.partition_style},{" "}
                        {(d.size_bytes / 1e9).toFixed(1)} GB)
                      </div>
                      <div>
                        {d.is_system_disk && <span className="pill danger">Host System Protected</span>}
                        {d.safe_to_flash && <span className="pill ok">USB Target</span>}
                        {d.has_macos_partitions && <span className="pill mac">macOS APFS/HFS+</span>}
                        {d.has_efi_partition && <span className="pill">EFI Partition</span>}
                      </div>
                    </div>

                    {d.partitions.length > 0 && (
                      <div style={{ marginBottom: 8 }}>
                        {d.partitions.map((p) => (
                          <span
                            key={p.partition_number}
                            className={`pill ${p.is_macos ? "mac" : p.is_efi ? "ok" : ""}`}
                          >
                            P{p.partition_number}: {p.filesystem_kind} ({(p.size_bytes / 1e9).toFixed(1)} GB)
                            {p.drive_letter ? ` [${p.drive_letter}:]` : ""}
                          </span>
                        ))}
                      </div>
                    )}

                    <div className="row">
                      <button
                        className="btn sm"
                        onClick={() => selectAndInspectDrive(d)}
                        disabled={busy}
                      >
                        Open in File Explorer &amp; Manager
                      </button>

                      {!d.is_system_disk && d.has_efi_partition && (
                        <button
                          className="btn warn sm"
                          onClick={() => {
                            setSelectedDrivePath(d.device_path);
                            setDriveSubTab("bootconfig");
                            selectAndInspectDrive(d);
                          }}
                          disabled={busy}
                        >
                          Manage Boot Config &amp; macOS Updates
                        </button>
                      )}

                      {!d.is_system_disk && (d.safe_to_flash || d.has_macos_partitions) && (
                        <button
                          className="btn danger sm"
                          onClick={() => promptFlashDrive(d)}
                          disabled={busy}
                        >
                          Full Raw Flash (Erases Drive)
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>

            {/* Full-Featured macOS Drive Workbench & File Explorer */}
            <div className="card">
              <div className="row" style={{ justifyContent: "space-between", marginBottom: 10 }}>
                <h3 style={{ margin: 0 }}>
                  Drive Workbench:{" "}
                  {selectedDrive
                    ? `${selectedDrive.model} (${selectedDrive.device_path})`
                    : customImagePath || "Select a drive above or open a .img disk"}
                </h3>
                <div className="sub-tabs" style={{ marginBottom: 0 }}>
                  <button
                    className={`btn sm ${driveSubTab === "browser" ? "" : "secondary"}`}
                    onClick={() => setDriveSubTab("browser")}
                  >
                    APFS &amp; EFI File Explorer
                  </button>
                  <button
                    className={`btn sm ${driveSubTab === "bootconfig" ? "" : "secondary"}`}
                    onClick={() => setDriveSubTab("bootconfig")}
                  >
                    Boot Config Editor &amp; Repair/Updates
                  </button>
                  <button
                    className={`btn sm ${driveSubTab === "overview" ? "" : "secondary"}`}
                    onClick={() => setDriveSubTab("overview")}
                  >
                    Partition Diagnostics
                  </button>
                </div>
              </div>

              {driveSubTab === "browser" && (
                <>
                  <div className="row" style={{ marginBottom: 10 }}>
                    {selectedDrive?.partitions
                      .filter((p) => p.is_macos || p.is_efi)
                      .map((p) => (
                        <button
                          key={p.partition_number}
                          className={`btn sm ${browsePartNum === p.partition_number && activeBrowseTarget === selectedDrive.device_path ? "" : "secondary"}`}
                          onClick={() =>
                            runBrowse(selectedDrive.device_path, p.partition_number, null, "/")
                          }
                          disabled={busy}
                        >
                          P{p.partition_number}: {p.is_macos ? "APFS Container" : "EFI FAT32"}
                        </button>
                      ))}
                    <input
                      style={{ flex: 1, minWidth: 220 }}
                      placeholder="Or browse a raw macOS .img file (e.g. VM disk.img)..."
                      value={customImagePath}
                      onChange={(e) => setCustomImagePath(e.target.value)}
                    />
                    <button
                      className="btn secondary sm"
                      onClick={() =>
                        customImagePath.trim() &&
                        runBrowse(customImagePath.trim(), 2, null, "/")
                      }
                      disabled={busy || !customImagePath.trim()}
                    >
                      Open .img APFS
                    </button>
                  </div>

                  {browseError && (
                    <div
                      className="status-banner"
                      style={{ borderColor: "#8a2637", background: "#2a0e14", marginBottom: 10 }}
                    >
                      <span>
                        <strong>Could not read partition:</strong> {browseError}
                      </span>
                      {!workspace?.is_elevated && (
                        <button className="btn warn sm" onClick={runRelaunchAdmin}>
                          Relaunch as Admin
                        </button>
                      )}
                    </div>
                  )}

                  {browseResult?.apfs_container && (
                    <div style={{ marginBottom: 10, padding: "8px 10px", background: "#090d14", borderRadius: 8, border: "1px solid var(--border)" }}>
                      <div style={{ fontSize: 11.5, color: "var(--muted)", marginBottom: 6 }}>
                        APFS Container {browseResult.apfs_container.container_uuid} · XID{" "}
                        {browseResult.apfs_container.latest_xid} ·{" "}
                        {fmtBytes(browseResult.apfs_container.total_bytes)} ({browseResult.apfs_container.volumes.length} volume(s)):
                      </div>
                      <div className="row" style={{ gap: 6 }}>
                        {browseResult.apfs_container.volumes.map((v) => (
                          <button
                            key={v.index}
                            className={`btn sm ${browseVolIdx === v.index ? "" : "secondary"}`}
                            onClick={() =>
                              runBrowse(activeBrowseTarget, browsePartNum, v.index, "/")
                            }
                            disabled={busy}
                          >
                            {v.encrypted ? "🔒 " : ""}
                            {v.name} ({v.role}, {fmtBytes(v.alloc_bytes)})
                            {v.detected_macos_version
                              ? ` · macOS ${v.detected_macos_version} (${v.detected_macos_build ?? ""})`
                              : ""}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {browseResult ? (
                    <>
                      {/* Toolbar: Quick-Jumps + Search + Sort + Refresh */}
                      <div className="row" style={{ marginBottom: 8, justifyContent: "space-between" }}>
                        <div className="row" style={{ gap: 4 }}>
                          <span style={{ fontSize: 11.5, color: "var(--muted)" }}>Jump:</span>
                          {(isBrowsingApfs ? QUICK_JUMPS_APFS : QUICK_JUMPS_EFI).map((q) => (
                            <button
                              key={q.path}
                              className="crumb-btn"
                              onClick={() =>
                                runBrowse(activeBrowseTarget, browsePartNum, browseVolIdx, q.path)
                              }
                            >
                              {q.label}
                            </button>
                          ))}
                        </div>
                        <div className="row" style={{ gap: 6 }}>
                          <input
                            style={{ width: 170, padding: "4px 8px", fontSize: 12 }}
                            placeholder="Filter files..."
                            value={fsFilter}
                            onChange={(e) => setFsFilter(e.target.value)}
                          />
                          <select
                            style={{ padding: "4px 8px", fontSize: 12 }}
                            value={fsSort}
                            onChange={(e) => setFsSort(e.target.value as SortField)}
                          >
                            <option value="name">Sort: Name</option>
                            <option value="size">Sort: Size</option>
                            <option value="kind">Sort: Kind</option>
                          </select>
                          <button
                            className="btn secondary sm"
                            onClick={() =>
                              runBrowse(activeBrowseTarget, browsePartNum, browseVolIdx, browsePath)
                            }
                          >
                            ↻
                          </button>
                        </div>
                      </div>

                      {/* Breadcrumbs + Status Note */}
                      <div className="breadcrumb">
                        <span className="pill mac">{browseResult.filesystem_kind}</span>
                        {breadcrumbs.map((c, idx) => (
                          <span key={c.full} className="row" style={{ gap: 4 }}>
                            {idx > 0 && <span style={{ color: "var(--muted)" }}>/</span>}
                            <button
                              className="crumb-btn"
                              onClick={() =>
                                runBrowse(activeBrowseTarget, browsePartNum, browseVolIdx, c.full)
                              }
                            >
                              {c.label}
                            </button>
                          </span>
                        ))}
                        <span style={{ marginLeft: "auto", fontSize: 11.5, color: "var(--muted)" }}>
                          {filteredEntries.length} of {browseResult.entries.length} item(s) · {browseResult.note}
                        </span>
                      </div>

                      <div className="fs-browser">
                        <div className="fs-list" style={{ maxHeight: 360 }}>
                          <div
                            className="fs-row"
                            style={{
                              fontWeight: 700,
                              fontSize: 11,
                              color: "var(--muted)",
                              borderBottom: "1px solid var(--border)",
                              cursor: "default",
                            }}
                          >
                            <span>Name</span>
                            <span>Type / Size / Inode</span>
                          </div>
                          {browsePath !== "/" && (
                            <div
                              className="fs-row"
                              onClick={() => {
                                const parts = browsePath.split("/").filter(Boolean);
                                parts.pop();
                                runBrowse(
                                  activeBrowseTarget,
                                  browsePartNum,
                                  browseVolIdx,
                                  "/" + parts.join("/")
                                );
                              }}
                            >
                              <span>📁 .. (parent directory)</span>
                              <span className="meta">dir</span>
                            </div>
                          )}
                          {filteredEntries.map((e) => {
                            const full =
                              browsePath === "/" ? `/${e.name}` : `${browsePath}/${e.name}`;
                            return (
                              <div
                                key={`${e.kind}-${e.name}-${e.inode}`}
                                className="fs-row"
                                onClick={() => {
                                  if (e.kind === "dir") {
                                    runBrowse(activeBrowseTarget, browsePartNum, browseVolIdx, full);
                                  } else {
                                    runReadFile(activeBrowseTarget, browsePartNum, browseVolIdx, full);
                                  }
                                }}
                              >
                                <span style={{ overflow: "hidden", textOverflow: "ellipsis" }}>
                                  {e.kind === "dir" ? "📁" : e.kind === "symlink" ? "🔗" : "📄"}{" "}
                                  {e.name}
                                </span>
                                <span className="meta">
                                  {e.size_bytes != null ? fmtBytes(e.size_bytes) : e.kind}
                                  {e.inode > 0 ? ` · #${e.inode}` : ""}
                                </span>
                              </div>
                            );
                          })}
                          {filteredEntries.length === 0 && (
                            <div style={{ padding: 14, color: "var(--muted)", fontSize: 12 }}>
                              {browseResult.entries.length === 0
                                ? "This folder or volume is empty (or try selecting another APFS volume pill above, e.g. System / Data)."
                                : "No files match your filter."}
                            </div>
                          )}
                        </div>

                        <div>
                          {filePreview ? (
                            <>
                              <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
                                <div style={{ fontSize: 12, color: "var(--muted)" }}>
                                  <strong>{filePreview.path}</strong> ({fmtBytes(filePreview.size_bytes)}
                                  {filePreview.is_binary ? ", binary" : ", text"}
                                  {filePreview.truncated ? ", truncated" : ""})
                                </div>
                                <div className="row" style={{ gap: 4 }}>
                                  <button
                                    className={`btn sm ${previewMode === "text" ? "" : "secondary"}`}
                                    onClick={() => setPreviewMode("text")}
                                  >
                                    Text
                                  </button>
                                  <button
                                    className={`btn sm ${previewMode === "hex" ? "" : "secondary"}`}
                                    onClick={() => setPreviewMode("hex")}
                                  >
                                    Hex
                                  </button>
                                  <button
                                    className="btn secondary sm"
                                    onClick={() => navigator.clipboard?.writeText(filePreview.path)}
                                  >
                                    Copy Path
                                  </button>
                                  <button
                                    className="btn sm"
                                    disabled={busy}
                                    onClick={() =>
                                      runExportFile(
                                        activeBrowseTarget,
                                        browsePartNum,
                                        browseVolIdx,
                                        filePreview.path
                                      )
                                    }
                                  >
                                    Export to PC
                                  </button>
                                </div>
                              </div>
                              <pre style={{ maxHeight: 320 }}>
                                {previewMode === "hex"
                                  ? filePreview.hex_preview
                                  : filePreview.text_preview}
                              </pre>
                            </>
                          ) : (
                            <div
                              style={{
                                padding: 18,
                                border: "1px dashed var(--border)",
                                borderRadius: 8,
                                color: "var(--muted)",
                                fontSize: 12.5,
                                lineHeight: 1.6,
                              }}
                            >
                              <strong>macOS APFS &amp; EFI File Inspector</strong>
                              <br />
                              • Click any folder to drill into macOS APFS volumes or FAT32 EFI partitions.
                              <br />• Click any file (like <code>SystemVersion.plist</code>,{" "}
                              <code>config.plist</code>, kexts, or binaries) to view Text / Hex dumps or click{" "}
                              <strong>Export to PC</strong> to extract a copy to your Studio workspace.
                            </div>
                          )}
                        </div>
                      </div>
                    </>
                  ) : (
                    <div style={{ fontSize: 13, color: "var(--muted)" }}>
                      Click <strong>Open in File Explorer &amp; Manager</strong> on any drive above (make sure Studio is running as Administrator for raw physical disks), or paste any macOS <code>.img</code> path to browse its APFS &amp; EFI filesystems live.
                    </div>
                  )}
                </>
              )}

              {driveSubTab === "bootconfig" && (
                <>
                  {selectedDrive ? (
                    <>
                      <div style={{ fontSize: 12.5, color: "var(--muted)", marginBottom: 10 }}>
                        {espSummary?.access_note ??
                          "Click 'Open in File Explorer & Manager' to inspect this drive's EFI System Partition."}
                      </div>

                      {espSummary && (
                        <div style={{ marginBottom: 12 }}>
                          <span className={`pill ${espSummary.has_opencore ? "ok" : "warn"}`}>
                            OpenCore: {espSummary.has_opencore ? "Installed" : "Not Found"}
                          </span>
                          <span className="pill">
                            EFI Dirs: {espSummary.top_level_efi_dirs.join(", ") || "None"}
                          </span>
                          <span className="pill">Kexts: {espSummary.kexts.length}</span>
                          <span className="pill">SSDTs: {espSummary.ssdts.length}</span>
                          <span className="pill">Drivers: {espSummary.drivers.length}</span>
                          {espSummary.kexts.length > 0 && (
                            <div style={{ marginTop: 6 }}>
                              {espSummary.kexts.map((k) => (
                                <span key={k} className="pill mac">
                                  {k}
                                </span>
                              ))}
                            </div>
                          )}
                        </div>
                      )}

                      <div className="form-grid">
                        <div className="field">
                          <label>NVRAM boot-args</label>
                          <input
                            value={editBootArgs}
                            onChange={(e) => setEditBootArgs(e.target.value)}
                            placeholder="-v keepsyms=1 debug=0x100"
                          />
                        </div>
                        <div className="field">
                          <label>SMBIOS (SystemProductName)</label>
                          <input
                            value={editSmbios}
                            onChange={(e) => setEditSmbios(e.target.value)}
                            placeholder="MacPro7,1 / iMac19,1"
                          />
                        </div>
                        <div className="field">
                          <label>SecureBootModel</label>
                          <input
                            value={editSecureBoot}
                            onChange={(e) => setEditSecureBoot(e.target.value)}
                            placeholder="Disabled / Default"
                          />
                        </div>
                        <div className="field">
                          <label>csr-active-config (Base64)</label>
                          <input
                            value={editCsr}
                            onChange={(e) => setEditCsr(e.target.value)}
                            placeholder="AAAAAA== or AwgAAA=="
                          />
                        </div>
                      </div>

                      <div className="row" style={{ marginBottom: 16 }}>
                        <button
                          className="btn warn"
                          disabled={busy || selectedDrive.is_system_disk || !selectedDrive.has_efi_partition}
                          onClick={() => promptSaveBootConfig(selectedDrive)}
                        >
                          Save Boot Config (Auto-Backup)
                        </button>
                      </div>

                      <div style={{ borderTop: "1px solid var(--border)", paddingTop: 12 }}>
                        <h3>Repair EFI or Prepare Drive for macOS Version Update</h3>
                        <p style={{ fontSize: 12.5, color: "var(--muted)", marginTop: 0 }}>
                          Automatically re-probes THIS computer&apos;s hardware, generates a hardware-matched OpenCore 1.0.8 EFI + kexts + ACPI patches for the chosen macOS release, runs <code>ocvalidate</code>, backs up the drive&apos;s previous EFI, and installs it without touching APFS data.
                        </p>
                        <div className="row">
                          <select
                            value={repairTargetMacos}
                            onChange={(e) => setRepairTargetMacos(e.target.value)}
                          >
                            {MACOS_RELEASES.map((r) => (
                              <option key={r.value} value={r.value}>
                                {r.label}
                              </option>
                            ))}
                          </select>
                          <button
                            className="btn"
                            disabled={busy || selectedDrive.is_system_disk || !selectedDrive.has_efi_partition}
                            onClick={() => promptRepairDriveEfi(selectedDrive)}
                          >
                            Repair / Update OpenCore EFI on This Drive
                          </button>
                        </div>
                      </div>
                    </>
                  ) : (
                    <div style={{ color: "var(--muted)", fontSize: 13 }}>
                      Select a drive above to edit its OpenCore boot configuration or prepare it for macOS updates.
                    </div>
                  )}
                </>
              )}

              {driveSubTab === "overview" && (
                <>
                  {inspectedDrive ? (
                    <>
                      <div style={{ fontSize: 13, marginBottom: 8 }}>
                        <strong>APFS / HFS+ Header:</strong> {inspectedDrive.raw_header_status}
                      </div>
                      {inspectedDrive.efi_entries.length > 0 && (
                        <div style={{ fontSize: 13, marginBottom: 8 }}>
                          <strong>EFI Partition:</strong> {inspectedDrive.efi_entries.join(", ")}
                        </div>
                      )}
                      {inspectedDrive.recommendations.map((r, i) => (
                        <div key={i} style={{ fontSize: 12, color: "var(--amber)", marginTop: 4 }}>
                          • {r}
                        </div>
                      ))}
                    </>
                  ) : (
                    <div style={{ color: "var(--muted)", fontSize: 13 }}>
                      Click <strong>Open in File Explorer &amp; Manager</strong> on a drive to view partition diagnostics.
                    </div>
                  )}
                </>
              )}
            </div>
          </>
        )}

        {tab === "lab" && (
          <>
            <div className="card">
              <h3>Mach-O, KernelCollection (.kc) &amp; Ad-Hoc Signer</h3>
              <div className="row" style={{ marginBottom: 10 }}>
                <input
                  style={{ flex: 1, minWidth: 280 }}
                  placeholder="Path to Mach-O kext or BootKernelExtensions.kc..."
                  value={machoPath}
                  onChange={(e) => setMachoPath(e.target.value)}
                />
                <input
                  style={{ width: 240 }}
                  placeholder="Signing identifier"
                  value={signIdent}
                  onChange={(e) => setSignIdent(e.target.value)}
                />
              </div>
              <div className="row">
                <button className="btn" onClick={runInspectMacho} disabled={busy}>
                  Inspect Binary
                </button>
                <button className="btn warn" onClick={promptSignMacho} disabled={busy}>
                  Ad-Hoc SHA-256 Sign
                </button>
              </div>
            </div>

            <div className="card">
              <h3>Unpack Ambrosia 0.1.3 Firmware &amp; Intel x86_64 Migration Blueprint</h3>
              <p style={{ fontSize: 12.5, color: "var(--muted)", marginTop: 0 }}>
                Disassembles the bare-metal AArch64 entry vector, locates Ambrosia&apos;s APFS/LocalPolicy/AuxKC/`vtable-disc` subsystems, and maps them directly to native Intel <code>x86_64</code> OpenCore + macOS 27+ bring-up.
              </p>
              <button className="btn" onClick={runInspectAmbrosia} disabled={busy}>
                Unpack &amp; Analyze Ambrosia Firmware
              </button>
              {ambrosiaSummary && (
                <div style={{ marginTop: 12, fontSize: 12.5 }}>
                  <div style={{ marginBottom: 8 }}>
                    <span className="pill ok">{ambrosiaSummary.detected_version ?? "Ambrosia"}</span>
                    <span className="pill">{fmtBytes(ambrosiaSummary.size_bytes)}</span>
                    <span className="pill mac">{ambrosiaSummary.subsystems_detected.length} Subsystems Unpacked</span>
                  </div>
                  <div style={{ marginBottom: 8 }}>
                    <strong>Subsystems Detected:</strong>
                    {ambrosiaSummary.subsystems_detected.map((s, i) => (
                      <div key={i} style={{ color: "var(--muted)" }}>• {s}</div>
                    ))}
                  </div>
                  <div style={{ marginBottom: 8 }}>
                    <strong>AuxKC &amp; Vtable Handover Hooks:</strong>
                    {ambrosiaSummary.vtable_and_auxkc_hooks.map((h, i) => (
                      <div key={i}>• {h}</div>
                    ))}
                  </div>
                  <div style={{ marginBottom: 8 }}>
                    <strong>Moving Away from vmapple → Native Intel x86_64:</strong>
                    {ambrosiaSummary.x86_migration_notes.map((n, i) => (
                      <div key={i} style={{ color: "var(--green)" }}>• {n}</div>
                    ))}
                  </div>
                  <pre style={{ maxHeight: 160 }}>{ambrosiaSummary.entry_instructions.join("\n")}</pre>
                </div>
              )}
            </div>
          </>
        )}

        {tab === "vm" && (
          <>
            {/* Native Desktop Runtime Status Bar */}
            <div className="card">
              <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
                <h3 style={{ margin: 0 }}>Native Desktop Hypervisor &amp; Vulkan Metal GPU Runtime (No Linux Required)</h3>
                <div className="row" style={{ gap: 6 }}>
                  <button
                    className="btn secondary sm"
                    onClick={runInjectVmGpuKexts}
                    disabled={busy || !workspace?.has_efi}
                  >
                    Inject x86_64 Metal GPU Kexts into EFI
                  </button>
                  <button className="btn secondary sm" onClick={refreshVmDashboard} disabled={busy}>
                    Refresh VMs &amp; Runtime
                  </button>
                </div>
              </div>
              {nativeRuntime ? (
                <>
                  <div>
                    <span className={`pill ${nativeRuntime.has_reims_vgpu ? "ok" : "warn"}`}>
                      reims-vgpu Vulkan Metal GUI: {nativeRuntime.has_reims_vgpu ? "READY (Hardware GPU)" : "Not Installed"}
                    </span>
                    <span className={`pill ${nativeRuntime.qemu_x86_exe ? "ok" : "warn"}`}>
                      x86_64 QEMU ({nativeRuntime.default_accel_x86} Near-Bare-Metal): {nativeRuntime.qemu_x86_exe ? "Ready" : "Missing"}
                    </span>
                    <span className={`pill ${nativeRuntime.qemu_arm64_exe ? "ok" : "warn"}`}>
                      ARM64 vmapple ({nativeRuntime.default_accel_arm64} + IMPDEF PAC): {nativeRuntime.qemu_arm64_exe ? "Ready" : "Missing"}
                    </span>
                    <span className={`pill ${nativeRuntime.ambrosia_bin_path ? "ok" : ""}`}>
                      Ambrosia: {nativeRuntime.ambrosia_bin_path ? "Ready" : "Optional"}
                    </span>
                    <span className={`pill ${nativeRuntime.ovmf_code_path ? "ok" : ""}`}>
                      UEFI OVMF: {nativeRuntime.ovmf_code_path ? "Ready" : "Optional"}
                    </span>
                  </div>
                  <div style={{ fontSize: 12, color: "var(--muted)", marginTop: 6 }}>
                    • <strong>Fastest Bare-Metal-Class Speed on Intel:</strong> Choose <strong>x86_64 (macOS 12–26 Tahoe)</strong> for native hardware WHPX CPU + RTX Vulkan Metal GPU. For <strong>macOS 27 Golden Gate (arm64)</strong>, OpenDarwinBoot enables <code>pauth-impdef=on</code>, 1 GiB JIT cache, writeback disk, and 8 vCPUs / 12 GB RAM for maximum TCG speed.
                  </div>
                </>
              ) : (
                <div style={{ color: "var(--muted)", fontSize: 13 }}>Detecting native QEMU &amp; Vulkan GPU runtime...</div>
              )}
            </div>

            {/* Managed VMs Dashboard */}
            <div className="card">
              <h3>Your macOS Virtual Machines ({managedVms.length})</h3>
              {managedVms.length === 0 ? (
                <div style={{ color: "var(--muted)", fontSize: 13 }}>
                  No VMs created yet. Use the <strong>Create New macOS Virtual Machine</strong> builder below to spin up any macOS version (12 Monterey through 27 Golden Gate).
                </div>
              ) : (
                managedVms.map((vm) => (
                  <div key={vm.id} className={`vm-card ${vm.running ? "running" : ""}`}>
                    <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
                      <div>
                        <strong>{vm.name}</strong>{" "}
                        <span className="pill mac">{vm.macos_version}</span>
                        <span className="pill">{vm.arch}</span>
                        <span className={`pill ${vm.gpu_mode === "reims-vgpu" ? "ok" : ""}`}>
                          {vm.gpu_mode === "reims-vgpu" ? "Vulkan Metal GPU" : vm.gpu_mode}
                        </span>
                      </div>
                      <span className={`pill ${vm.running ? "ok" : "warn"}`}>
                        {vm.running ? `RUNNING (PID ${vm.pid})` : "Stopped"}
                      </span>
                    </div>
                    <div style={{ fontSize: 12, color: "var(--muted)", marginBottom: 8 }}>
                      {vm.cpu_cores} vCPUs · {(vm.memory_mb / 1024).toFixed(1)} GB RAM · {vm.disk_gb} GB Disk · {vm.resolution} · SSH localhost:{vm.ssh_port}
                      <div style={{ marginTop: 3 }}>{vm.status_note}</div>
                    </div>

                    {editingVmId === vm.id && !vm.running && (
                      <div style={{ padding: 10, background: "#090d14", borderRadius: 8, border: "1px solid var(--border)", marginBottom: 10 }}>
                        <div className="form-grid" style={{ marginBottom: 8 }}>
                          <div className="field">
                            <label>vCPUs</label>
                            <input
                              type="number"
                              min={2}
                              max={16}
                              value={editVmCores}
                              onChange={(e) => setEditVmCores(Number(e.target.value))}
                            />
                          </div>
                          <div className="field">
                            <label>RAM (MB — e.g. 12288 = 12 GB)</label>
                            <input
                              type="number"
                              min={4096}
                              max={32768}
                              step={2048}
                              value={editVmRamMb}
                              onChange={(e) => setEditVmRamMb(Number(e.target.value))}
                            />
                          </div>
                          <div className="field">
                            <label>Resolution</label>
                            <select value={editVmRes} onChange={(e) => setEditVmRes(e.target.value)}>
                              <option value="1920x1080">1920x1080 (Full HD)</option>
                              <option value="2560x1440">2560x1440 (QHD)</option>
                              <option value="1280x800">1280x800 (Fastest)</option>
                              <option value="3840x2160">3840x2160 (4K)</option>
                            </select>
                          </div>
                          <div className="field">
                            <label>GPU Mode</label>
                            <select value={editVmGpu} onChange={(e) => setEditVmGpu(e.target.value)}>
                              <option value="reims-vgpu">reims-vgpu (Vulkan Metal GPU)</option>
                              <option value="vmware-svga">GTK Standard Display</option>
                            </select>
                          </div>
                        </div>
                        <div className="row">
                          <button className="btn sm" onClick={() => saveVmEdits(vm.id)} disabled={busy}>
                            Save CPU / RAM / GPU Settings
                          </button>
                          <button className="btn secondary sm" onClick={() => setEditingVmId(null)}>
                            Cancel
                          </button>
                        </div>
                      </div>
                    )}

                    <div className="row">
                      {!vm.running ? (
                        <>
                          <button className="btn sm" onClick={() => runStartVm(vm)} disabled={busy}>
                            ▶ Launch Desktop GUI
                          </button>
                          <button
                            className="btn secondary sm"
                            onClick={() => startEditingVm(vm)}
                            disabled={busy}
                          >
                            Tune CPU / RAM / GPU
                          </button>
                        </>
                      ) : (
                        <button className="btn warn sm" onClick={() => runStopVm(vm)} disabled={busy}>
                          ■ Stop VM
                        </button>
                      )}
                      <button className="btn secondary sm" onClick={() => runViewVmLogs(vm)} disabled={busy}>
                        View Serial &amp; GPU Logs
                      </button>
                      <button className="btn danger sm" onClick={() => promptDeleteVm(vm)} disabled={busy}>
                        Delete VM
                      </button>
                    </div>
                  </div>
                ))
              )}

              {vmLogs && (
                <div style={{ marginTop: 14, borderTop: "1px solid var(--border)", paddingTop: 10 }}>
                  <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
                    <strong style={{ fontSize: 12.5 }}>
                      Live Console Logs — {vmLogs.vm_id} ({vmLogs.running ? "Running" : "Stopped"})
                    </strong>
                    <button className="btn secondary sm" onClick={() => setVmLogs(null)}>
                      Close Logs
                    </button>
                  </div>
                  {vmLogs.stderr_tail.length > 0 && (
                    <>
                      <div style={{ fontSize: 11, color: "var(--amber)", marginBottom: 4 }}>QEMU / Vulkan GPU stderr:</div>
                      <pre style={{ maxHeight: 120, marginBottom: 8 }}>{vmLogs.stderr_tail.join("\n")}</pre>
                    </>
                  )}
                  <div style={{ fontSize: 11, color: "var(--muted)", marginBottom: 4 }}>Guest Serial Console (serial.log):</div>
                  <pre style={{ maxHeight: 160 }}>
                    {vmLogs.serial_tail.join("\n") || "(waiting for guest serial output...)"}
                  </pre>
                </div>
              )}
            </div>

            {/* Create New macOS VM Wizard */}
            <div className="card">
              <h3>Create New macOS Virtual Machine (Any macOS Version, Any Hardware)</h3>
              <div className="form-grid">
                <div className="field">
                  <label>VM Name</label>
                  <input value={newVmName} onChange={(e) => setNewVmName(e.target.value)} />
                </div>
                <div className="field">
                  <label>macOS Version</label>
                  <select value={newVmOs} onChange={(e) => setNewVmOs(e.target.value)}>
                    {MACOS_RELEASES.map((r) => (
                      <option key={r.value} value={r.value}>
                        {r.label}
                      </option>
                    ))}
                  </select>
                </div>
                <div className="field">
                  <label>Architecture</label>
                  <select value={newVmArch} onChange={(e) => setNewVmArch(e.target.value)}>
                    <option value="auto">Auto (x86_64 WHPX for 12–26, arm64 for 27)</option>
                    <option value="x86_64">x86_64 (Near-Bare-Metal WHPX/KVM + Metal GPU)</option>
                    <option value="arm64">ARM64 (Apple vmapple + Ambrosia + Metal GPU)</option>
                  </select>
                </div>
                <div className="field">
                  <label>Virtual GPU / Display</label>
                  <select value={newVmGpu} onChange={(e) => setNewVmGpu(e.target.value)}>
                    <option value="reims-vgpu">reims-vgpu (Native Vulkan Metal GPU Window)</option>
                    <option value="vmware-svga">Standard GTK Display (vmware-svga)</option>
                  </select>
                </div>
                <div className="field">
                  <label>vCPU Cores</label>
                  <input
                    type="number"
                    min={2}
                    max={16}
                    value={newVmCores}
                    onChange={(e) => setNewVmCores(Number(e.target.value))}
                  />
                </div>
                <div className="field">
                  <label>Memory (MB)</label>
                  <input
                    type="number"
                    min={4096}
                    max={32768}
                    step={2048}
                    value={newVmRamMb}
                    onChange={(e) => setNewVmRamMb(Number(e.target.value))}
                  />
                </div>
                <div className="field">
                  <label>Virtual Disk (GB)</label>
                  <input
                    type="number"
                    min={32}
                    step={16}
                    value={newVmDiskGb}
                    onChange={(e) => setNewVmDiskGb(Number(e.target.value))}
                  />
                </div>
                <div className="field">
                  <label>Display Resolution</label>
                  <select value={newVmRes} onChange={(e) => setNewVmRes(e.target.value)}>
                    <option value="1920x1080">1920x1080 (Full HD)</option>
                    <option value="2560x1440">2560x1440 (QHD)</option>
                    <option value="1280x800">1280x800 (Fastest)</option>
                    <option value="3840x2160">3840x2160 (4K)</option>
                  </select>
                </div>
              </div>
              <div className="row" style={{ marginBottom: 10 }}>
                <input
                  style={{ flex: 1, minWidth: 260 }}
                  placeholder="Optional custom OpenCore/Recovery .img path (defaults to Studio's built .img if present)"
                  value={newVmBootImg}
                  onChange={(e) => setNewVmBootImg(e.target.value)}
                />
                <button className="btn" onClick={runCreateVm} disabled={busy}>
                  + Create macOS VM
                </button>
              </div>
            </div>

            {/* Secondary Expandable Advanced Tools */}
            <div className="card">
              <div
                className="row"
                style={{ justifyContent: "space-between", cursor: "pointer" }}
                onClick={() => setShowAdvancedVmTools((v) => !v)}
              >
                <h3 style={{ margin: 0 }}>
                  {showAdvancedVmTools ? "▼" : "▶"} Advanced: Proxmox / KVM Script Exporter &amp; macOS 27 IPSW Kernel Analyzer
                </h3>
                <span className="pill">Optional Tools</span>
              </div>
              {showAdvancedVmTools && (
                <div style={{ marginTop: 12 }}>
                  <div className="row" style={{ marginBottom: 10 }}>
                    <select value={exportBackend} onChange={(e) => setExportBackend(e.target.value)}>
                      <option value="proxmox-qemu">Proxmox VE Q35 + VFIO Provisioner</option>
                      <option value="wsl2-kvm-x86">Linux / WSL2 KVM x86_64 Script</option>
                      <option value="qemu-arm64-macos27">ARM64 vmapple Launch Script</option>
                    </select>
                    <button className="btn secondary sm" onClick={runExportVm} disabled={busy}>
                      Export Launcher Script
                    </button>
                    <button className="btn secondary sm" onClick={runAnalyzeMacos27} disabled={busy}>
                      Inspect macOS 27.2.1 IPSW Kernel (~24 MB Range)
                    </button>
                  </div>
                  {mac27Summary && (
                    <div style={{ marginTop: 8, fontSize: 12.5 }}>
                      <div style={{ color: "var(--muted)", marginBottom: 6 }}>
                        Remote IPSW: {(mac27Summary.ipsw_total_bytes / 1024 ** 3).toFixed(2)} GiB ({mac27Summary.total_zip_entries} entries) — extracted {mac27Summary.extracted_files.length} files via HTTP Range.
                      </div>
                      {mac27Summary.x86_porting_summary.map((line, i) => (
                        <div key={i} style={{ marginBottom: 4 }}>
                          • {line}
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
          </>
        )}

        <div className="cli-drawer">
          <div className="cli-drawer-header" onClick={() => setCliExpanded((v) => !v)}>
            <div className="row">
              <strong>{cliExpanded ? "▼" : "▶"} Command-Line &amp; Telemetry Output</strong>
              <span className="pill">{logEntries.length} event(s)</span>
            </div>
            <div className="row" onClick={(e) => e.stopPropagation()}>
              {cliExpanded && (
                <>
                  <button
                    className="btn secondary sm"
                    onClick={() => navigator.clipboard?.writeText(logEntries.join("\n\n"))}
                  >
                    Copy Logs
                  </button>
                  <button className="btn secondary sm" onClick={() => setLogEntries([])}>
                    Clear
                  </button>
                </>
              )}
              <button
                className="btn secondary sm"
                onClick={() => setCliExpanded((v) => !v)}
              >
                {cliExpanded ? "Collapse" : "Expand"}
              </button>
            </div>
          </div>
          {cliExpanded && (
            <div className="cli-drawer-body">
              <pre>{logEntries.join("\n\n") || "(no log output yet)"}</pre>
            </div>
          )}
        </div>
      </main>

      {confirmModal && (
        <div className="modal-backdrop" onClick={() => setConfirmModal(null)}>
          <div className={`modal ${confirmModal.severity}`} onClick={(e) => e.stopPropagation()}>
            <h2>{confirmModal.title}</h2>
            <p>{confirmModal.description}</p>
            <div className="modal-details">
              {confirmModal.details.map((d, i) => (
                <div key={i}>• {d}</div>
              ))}
            </div>
            {confirmModal.requireTypedPhrase && (
              <div style={{ marginBottom: 14 }}>
                <div style={{ fontSize: 12, color: "var(--red)", marginBottom: 6 }}>
                  Type <strong>{confirmModal.requireTypedPhrase}</strong> below to confirm this permanent action:
                </div>
                <input
                  style={{ width: "100%" }}
                  autoFocus
                  placeholder={`Type ${confirmModal.requireTypedPhrase} to proceed`}
                  value={typedConfirm}
                  onChange={(e) => setTypedConfirm(e.target.value)}
                />
              </div>
            )}
            <div className="row" style={{ justifyContent: "flex-end" }}>
              <button className="btn secondary" onClick={() => setConfirmModal(null)}>
                Cancel
              </button>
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
