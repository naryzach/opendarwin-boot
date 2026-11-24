import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Tab = "scan" | "efi" | "flash" | "lab" | "vm";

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

interface VmRuntimeProbe {
  host_os: string;
  host_arch: string;
  has_wsl2: boolean;
  has_wsl2_kvm: boolean;
  has_native_kvm: boolean;
  has_vmapple_toolchain: boolean;
  qemu_x86_path?: string | null;
  qemu_aarch64_path?: string | null;
  ambrosia_firmware_path?: string | null;
  reims_restore_path?: string | null;
  recommended_x86_backend: string;
  recommended_macos27_backend: string;
  notes: string[];
}

interface MacOS27VmStatus {
  vm_dir: string;
  disk_exists: boolean;
  aux_exists: boolean;
  config_cpio_exists: boolean;
  ecid?: string | null;
  qemu_running: boolean;
  ssh_port_open: boolean;
  serial_tail: string[];
}

interface MacOS27ExtractSummary {
  ipsw_url: string;
  ipsw_total_bytes: number;
  total_zip_entries: number;
  vma2_entries: string[];
  extracted_files: string[];
  x86_porting_summary: string[];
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

export default function App() {
  const [tab, setTab] = useState<Tab>("scan");
  const [busy, setBusy] = useState(false);
  const [statusLine, setStatusLine] = useState<string>("Ready. Click 'Scan This Machine' to begin.");
  const [cliExpanded, setCliExpanded] = useState(false);
  const [logEntries, setLogEntries] = useState<string[]>([
    "[init] OpenDarwinBoot Studio ready.",
  ]);

  const [workspace, setWorkspace] = useState<WorkspaceInfo | null>(null);
  const [targetMacOS, setTargetMacOS] = useState("monterey-12.7");
  const [profile, setProfile] = useState<HardwareProfile | null>(null);
  const [plan, setPlan] = useState<BuildPlan | null>(null);
  const [drives, setDrives] = useState<TargetDriveInfo[]>([]);
  const [inspectedDrive, setInspectedDrive] = useState<MacDriveInspectSummary | null>(null);
  const [bundleOpenCore, setBundleOpenCore] = useState(true);
  const [machoPath, setMachoPath] = useState("");
  const [signIdent, setSignIdent] = useState("org.opendarwinboot.signed");
  const [flashPct, setFlashPct] = useState<number | null>(null);
  const [vmProbe, setVmProbe] = useState<VmRuntimeProbe | null>(null);
  const [vmBackend, setVmBackend] = useState("qemu-arm64-macos27");
  const [vmName, setVmName] = useState("macos27-goldengate");
  const [mac27Summary, setMac27Summary] = useState<MacOS27ExtractSummary | null>(null);
  const [mac27Status, setMac27Status] = useState<MacOS27VmStatus | null>(null);

  const [confirmModal, setConfirmModal] = useState<PendingConfirm | null>(null);
  const [typedConfirm, setTypedConfirm] = useState("");

  function appendLog(msg: string) {
    const ts = new Date().toLocaleTimeString();
    setLogEntries((prev) => [`[${ts}] ${msg}`, ...prev].slice(0, 120));
  }

  async function refreshWorkspace() {
    try {
      const ws = await invoke<WorkspaceInfo>("cmd_get_workspace_info");
      setWorkspace(ws);
    } catch (e) {
      appendLog(`Workspace check warning: ${String(e)}`);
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

  function promptFetchRecovery() {
    const slug = targetMacOS.split("-")[0];
    requestConfirm({
      severity: "warn",
      title: "Download macOS Recovery Image (~700 MB)?",
      description:
        "This downloads Apple's BaseSystem.dmg and .chunklist from osrecovery.apple.com into your local OpenDarwinBoot workspace and verifies every SHA-256 chunk.",
      details: [
        `Target macOS release: ${targetMacOS} (slug: ${slug})`,
        `Destination: ${workspace?.recovery_dir ?? "AppData/workspace/studio_recovery"}`,
        "Impact: Uses ~700 MB of disk space. Does NOT modify any drives or partitions.",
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
      appendLog(JSON.stringify(d, null, 2));
    } catch (e) {
      const err = `Error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  async function runInspectDrive(devicePath: string) {
    setBusy(true);
    try {
      const res = await invoke<MacDriveInspectSummary>("cmd_inspect_macos_drive", {
        devicePath,
      });
      setInspectedDrive(res);
      appendLog(JSON.stringify(res, null, 2));
      setStatusLine(`Inspected ${devicePath} (read-only).`);
    } catch (e) {
      const err = `Error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  function promptBuildImage() {
    if (!workspace?.has_efi) {
      setStatusLine("Build an EFI in tab 2 ('Driver & EFI Builder') before creating a bootable .img.");
      appendLog("Blocked image build: no synthesized EFI found in workspace yet.");
      return;
    }
    requestConfirm({
      severity: "warn",
      title: "Build UEFI Bootable Disk Image (.img)?",
      description:
        "Creates a raw GPT + FAT32 bootable disk image file inside your local workspace containing the synthesized OpenCore EFI (and Apple Recovery if downloaded).",
      details: [
        `EFI Source: ${workspace.efi_dir}`,
        `Include Recovery: ${workspace.has_recovery ? `Yes (${workspace.recovery_dir})` : "No (EFI-only boot image)"}`,
        `Output Image: ${workspace.image_path}`,
        "Impact: Writes a ~256 MB to 1.1 GB image file to disk. Does NOT touch physical drives.",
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

  function promptInstallEfiToEsp(drive: TargetDriveInfo) {
    if (!workspace?.has_efi) {
      setStatusLine("Synthesize your OpenCore EFI in tab 2 first before installing to an ESP.");
      return;
    }
    requestConfirm({
      severity: "warn",
      title: `Modify EFI System Partition on ${drive.model}?`,
      description:
        "This mounts ONLY the small FAT32 EFI System Partition on the selected drive, backs up any existing EFI folder to EFI.odb-backup-<timestamp>, and installs your synthesized OpenCore EFI. Your Apple APFS / HFS+ macOS partitions will NOT be wiped.",
      details: [
        `Target Disk: ${drive.device_path} — ${drive.model} (${(drive.size_bytes / 1e9).toFixed(1)} GB, ${drive.bus_type})`,
        `Detected Layout: ${drive.macos_summary ?? "GPT with EFI System Partition"}`,
        `EFI Source: ${workspace.efi_dir}`,
        `Elevation: ${workspace.is_elevated ? "Administrator active" : "Requires running OpenDarwinBoot as Administrator"}`,
      ],
      confirmLabel: "Backup & Install EFI to ESP",
      onConfirm: async () => {
        setBusy(true);
        try {
          const res = await invoke("cmd_install_efi_to_esp", {
            devicePath: drive.device_path,
            efiDir: null,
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

  function promptFlashDrive(drive: TargetDriveInfo) {
    if (!workspace?.has_image) {
      setStatusLine("Build a bootable .img first before flashing a physical drive.");
      return;
    }
    const isMacNonUsb = !drive.is_removable_usb && drive.has_macos_partitions;
    requestConfirm({
      severity: "danger",
      title: `PERMANENTLY ERASE & FLASH ${drive.model}?`,
      description:
        "WARNING: Raw flashing overwrites the GPT partition table and EVERY partition on this physical disk. All existing files, macOS APFS volumes, and data on this drive will be permanently destroyed.",
      details: [
        `Target Disk: ${drive.device_path} — ${drive.model}`,
        `Bus & Size: ${drive.bus_type} — ${(drive.size_bytes / 1e9).toFixed(1)} GB`,
        `Existing Partitions: ${drive.macos_summary ?? `${drive.partitions.length} partition(s)`}`,
        `Source Image: ${workspace.image_path}`,
        isMacNonUsb
          ? "Notice: This is a non-USB macOS drive. Consider 'Update EFI Only' above if you want to keep your macOS installation!"
          : "Notice: Requires Administrator / root privileges for raw block device writes.",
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

  async function runVmProbe() {
    setBusy(true);
    try {
      const p = await invoke<VmRuntimeProbe>("cmd_probe_vm_runtime");
      setVmProbe(p);
      appendLog(JSON.stringify(p, null, 2));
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
        vmName: vmName.trim() || "opendarwin-macos",
        backend: vmBackend,
        targetMacos: vmBackend === "qemu-arm64-macos27" ? "macos-27" : targetMacOS,
        cpuCores: 6,
        memoryMb: 8192,
        diskGb: 96,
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

  async function runCheckMacos27Vm() {
    setBusy(true);
    try {
      const st = await invoke<MacOS27VmStatus>("cmd_macos27_vm_status", {
        vmDir: null,
        sshPort: 10022,
      });
      setMac27Status(st);
      appendLog(JSON.stringify(st, null, 2));
      setStatusLine(
        st.qemu_running
          ? `macOS 27 Golden Gate VM is RUNNING (SSH=${st.ssh_port_open ? "Ready" : "Booting"})`
          : st.disk_exists
          ? "macOS 27 Golden Gate VM disk restored and ready to boot."
          : "macOS 27 Golden Gate VM not restored yet."
      );
    } catch (e) {
      const err = `Error: ${String(e)}`;
      setStatusLine(err);
      appendLog(err);
    } finally {
      setBusy(false);
    }
  }

  const confirmDisabled =
    confirmModal?.requireTypedPhrase !== undefined &&
    typedConfirm.trim().toUpperCase() !== confirmModal.requireTypedPhrase;

  return (
    <div className="layout">
      <aside className="sidebar">
        <div className="brand">
          OpenDarwinBoot
          <span>Universal macOS Driver &amp; Boot Studio</span>
        </div>
        <button className={`nav-btn ${tab === "scan" ? "active" : ""}`} onClick={() => setTab("scan")}>
          1. Hardware Scan &amp; Plan
        </button>
        <button className={`nav-btn ${tab === "efi" ? "active" : ""}`} onClick={() => setTab("efi")}>
          2. Driver &amp; EFI Builder
        </button>
        <button className={`nav-btn ${tab === "flash" ? "active" : ""}`} onClick={() => setTab("flash")}>
          3. Boot Disk &amp; Mac Drives
        </button>
        <button className={`nav-btn ${tab === "lab" ? "active" : ""}`} onClick={() => setTab("lab")}>
          4. Kernel &amp; Binary Lab
        </button>
        <button className={`nav-btn ${tab === "vm" ? "active" : ""}`} onClick={() => setTab("vm")}>
          5. VM &amp; macOS 27 Lab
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
                {workspace.is_elevated ? "Admin" : "Standard User"}
              </span>
            </div>
          </div>
        )}
      </aside>

      <main className="main">
        <div className="header">
          <h1>
            {tab === "scan" && "Hardware Telemetry & Compatibility Solver"}
            {tab === "efi" && "OpenCore EFI, ACPI SSDT & Driver Synthesizer"}
            {tab === "flash" && "Zero-Mac Installer, Mac APFS Drives & Imager"}
            {tab === "lab" && "Mach-O & Kernel Collection (.kc) Inspector"}
            {tab === "vm" && "VM Platform Branch & macOS 27 Bring-Up Lab"}
          </h1>
          <div className="row">
            <select value={targetMacOS} onChange={(e) => setTargetMacOS(e.target.value)} disabled={busy}>
              <option value="monterey-12.7">macOS Monterey (12.7)</option>
              <option value="ventura-13.6">macOS Ventura (13.6)</option>
              <option value="sonoma-14">macOS Sonoma (14)</option>
              <option value="sequoia-15">macOS Sequoia (15)</option>
              <option value="tahoe-26">macOS Tahoe (26)</option>
              <option value="macos-27">macOS 27 (Apple Silicon Research)</option>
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
          {flashPct !== null && (
            <span className="pill ok">Flash {flashPct}%</span>
          )}
        </div>

        {tab === "scan" && (
          <div className="grid">
            <div className="card">
              <h3>Host Silicon &amp; Board</h3>
              {profile ? (
                <>
                  <div><strong>{profile.hostname}</strong> ({profile.os_host} / {profile.arch})</div>
                  <div>{profile.board.manufacturer} {profile.board.product} (BIOS {profile.board.bios_version})</div>
                  {profile.cpu.map((c, idx) => (
                    <div key={idx} style={{ marginTop: 8 }}>
                      <div>{c.name} ({c.cores}C / {c.logical_processors}T)</div>
                      <span className={`pill ${c.has_avx2 ? "ok" : "warn"}`}>AVX2: {String(c.has_avx2)}</span>
                      <span className={`pill ${c.has_avx512 ? "ok" : "warn"}`}>AVX-512: {String(c.has_avx512)}</span>
                    </div>
                  ))}
                </>
              ) : (
                <div style={{ color: "var(--muted)" }}>Run a scan to inspect CPUID, GPUs, and ACPI tables without freezing the UI.</div>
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
                    <span className="pill" key={k}>{k}</span>
                  ))}
                </div>
              )}
            </div>
          </div>
        )}

        {tab === "efi" && (
          <div className="card">
            <h3>Synthesize OpenCore 1.0.8 EFI + ACPI Hotpatches + ocvalidate</h3>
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
                {busy ? "Synthesizing..." : "Build & Validate EFI"}
              </button>
              <span style={{ color: "var(--muted)", fontSize: 13 }}>
                Target: {targetMacOS}
              </span>
            </div>
          </div>
        )}

        {tab === "flash" && (
          <>
            <div className="card">
              <h3>Apple CDN Recovery, Boot Image &amp; Physical / macOS Drive Manager</h3>
              <div className="row" style={{ marginBottom: 12 }}>
                <button className="btn secondary" onClick={promptFetchRecovery} disabled={busy}>
                  1. Fetch Apple Recovery (~700 MB)
                </button>
                <button className="btn secondary" onClick={runListDrives} disabled={busy}>
                  2. Scan Drives &amp; macOS Partitions
                </button>
                <button className="btn" onClick={promptBuildImage} disabled={busy}>
                  3. Build Bootable .img
                </button>
              </div>
              <div style={{ fontSize: 12, color: "var(--muted)" }}>
                Destructive or partition-modifying actions always show a confirmation warning first. Your host system drive is permanently write-protected.
              </div>

              {drives.map((d) => (
                <div
                  key={d.device_path}
                  className={`drive-item ${d.has_macos_partitions ? "mac-highlight" : ""}`}
                >
                  <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
                    <div>
                      <strong>{d.device_path}</strong> — {d.model} ({d.bus_type}, {d.partition_style},{" "}
                      {(d.size_bytes / 1e9).toFixed(1)} GB)
                    </div>
                    <div>
                      {d.is_system_disk && <span className="pill danger">System Protected</span>}
                      {d.safe_to_flash && <span className="pill ok">USB Target</span>}
                      {d.has_macos_partitions && <span className="pill mac">macOS Formatted</span>}
                      {d.has_efi_partition && <span className="pill">Has EFI Partition</span>}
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
                      className="btn secondary sm"
                      onClick={() => runInspectDrive(d.device_path)}
                      disabled={busy}
                    >
                      Inspect Drive (Read-Only)
                    </button>

                    {!d.is_system_disk && d.has_efi_partition && (
                      <button
                        className="btn warn sm"
                        onClick={() => promptInstallEfiToEsp(d)}
                        disabled={busy}
                      >
                        Update EFI Only (Keep APFS/Data)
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
              ))}
            </div>

            {inspectedDrive && (
              <div className="card">
                <h3>Read-Only macOS Drive Inspection: {inspectedDrive.drive.model}</h3>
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
              </div>
            )}
          </>
        )}

        {tab === "lab" && (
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
        )}

        {tab === "vm" && (
          <>
            <div className="card">
              <h3>OpenDarwinBoot VM Branch (WSL2 KVM, Proxmox VE &amp; macOS 27 ARM64 Research)</h3>
              <div className="row" style={{ marginBottom: 12 }}>
                <button className="btn secondary" onClick={runVmProbe} disabled={busy}>
                  1. Probe Host Hypervisor (KVM / WSL2 / vmapple)
                </button>
                <button className="btn" onClick={runAnalyzeMacos27} disabled={busy}>
                  2. Extract &amp; Analyze macOS 27.2.1 Kernel (~24 MB)
                </button>
                <button className="btn secondary" onClick={runCheckMacos27Vm} disabled={busy}>
                  3. Inspect Live Golden Gate VM
                </button>
              </div>
              <div className="row" style={{ marginBottom: 10 }}>
                <input
                  style={{ width: 220 }}
                  value={vmName}
                  onChange={(e) => setVmName(e.target.value)}
                  placeholder="VM name"
                />
                <select value={vmBackend} onChange={(e) => setVmBackend(e.target.value)}>
                  <option value="qemu-arm64-macos27">macOS 27 Golden Gate ARM64 (vmapple TCG + Ambrosia)</option>
                  <option value="wsl2-kvm-x86">WSL2 / Linux KVM x86_64 (Monterey–Tahoe 26)</option>
                  <option value="proxmox-qemu">Proxmox VE Q35 + VFIO Provisioner</option>
                </select>
                <button className="btn" onClick={runExportVm} disabled={busy}>
                  Export VM Launcher
                </button>
              </div>
              {vmProbe && (
                <div style={{ marginTop: 10, fontSize: 13 }}>
                  <span className={`pill ${vmProbe.has_vmapple_toolchain ? "ok" : "warn"}`}>
                    vmapple + Ambrosia: {vmProbe.has_vmapple_toolchain ? "READY" : "Not Installed"}
                  </span>
                  <span className={`pill ${vmProbe.has_wsl2_kvm || vmProbe.has_native_kvm ? "ok" : "warn"}`}>
                    KVM: {vmProbe.has_wsl2_kvm ? "WSL2 /dev/kvm Ready" : vmProbe.has_native_kvm ? "Native /dev/kvm" : "TCG Only"}
                  </span>
                  <span className="pill">ARM64 QEMU: {vmProbe.qemu_aarch64_path ?? "Not installed"}</span>
                  {vmProbe.notes.map((n, i) => (
                    <div key={i} style={{ fontSize: 12, color: "var(--muted)", marginTop: 4 }}>• {n}</div>
                  ))}
                </div>
              )}
              {mac27Status && (
                <div style={{ marginTop: 12, paddingTop: 10, borderTop: "1px solid var(--border)", fontSize: 13 }}>
                  <span className={`pill ${mac27Status.qemu_running ? "ok" : "warn"}`}>
                    QEMU: {mac27Status.qemu_running ? "RUNNING" : "Stopped"}
                  </span>
                  <span className={`pill ${mac27Status.disk_exists ? "ok" : ""}`}>
                    Disk: {mac27Status.disk_exists ? "Restored" : "Missing"}
                  </span>
                  <span className={`pill ${mac27Status.ssh_port_open ? "ok" : ""}`}>
                    SSH :10022: {mac27Status.ssh_port_open ? "Open" : "Waiting"}
                  </span>
                  {mac27Status.ecid && <span className="pill">ECID: {mac27Status.ecid}</span>}
                  {mac27Status.serial_tail.length > 0 && (
                    <pre style={{ marginTop: 8, maxHeight: 160 }}>{mac27Status.serial_tail.join("\n")}</pre>
                  )}
                </div>
              )}
            </div>

            {mac27Summary && (
              <div className="card">
                <h3>macOS 27.2.1 Golden Gate (26B131) VirtualMac2,1 Kernel Analysis</h3>
                <div style={{ fontSize: 12, color: "var(--muted)", marginBottom: 8 }}>
                  Remote IPSW: {(mac27Summary.ipsw_total_bytes / (1024 ** 3)).toFixed(2)} GiB ({mac27Summary.total_zip_entries} entries) — extracted only {mac27Summary.extracted_files.length} targeted files via HTTP Range!
                </div>
                {mac27Summary.x86_porting_summary.map((line, i) => (
                  <div key={i} style={{ fontSize: 13, marginBottom: 6 }}>• {line}</div>
                ))}
              </div>
            )}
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
        <div className="modal-backdrop">
          <div className={`modal ${confirmModal.severity}`}>
            <h2>
              {confirmModal.severity === "danger" ? "⚠ " : "⚡ "}
              {confirmModal.title}
            </h2>
            <p>{confirmModal.description}</p>
            <div className="modal-details">
              {confirmModal.details.map((line, i) => (
                <div key={i}>• {line}</div>
              ))}
            </div>
            {confirmModal.requireTypedPhrase && (
              <div style={{ marginBottom: 14 }}>
                <label style={{ display: "block", fontSize: 12, color: "var(--red)", marginBottom: 6 }}>
                  Type <strong>{confirmModal.requireTypedPhrase}</strong> below to confirm permanent data loss:
                </label>
                <input
                  style={{ width: "100%" }}
                  value={typedConfirm}
                  onChange={(e) => setTypedConfirm(e.target.value)}
                  placeholder={`Type ${confirmModal.requireTypedPhrase} to unlock`}
                />
              </div>
            )}
            <div className="row" style={{ justifyContent: "flex-end" }}>
              <button className="btn secondary" onClick={() => setConfirmModal(null)}>
                Cancel
              </button>
              <button
                className={`btn ${confirmModal.severity}`}
                onClick={executeConfirmed}
                disabled={confirmDisabled}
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
