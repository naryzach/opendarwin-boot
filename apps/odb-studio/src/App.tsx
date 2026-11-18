import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Tab = "scan" | "efi" | "flash" | "lab";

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

interface TargetDriveInfo {
  device_path: string;
  model: string;
  bus_type: string;
  size_bytes: number;
  is_removable_usb: boolean;
  is_system_disk: boolean;
  safe_to_flash: boolean;
}

export default function App() {
  const [tab, setTab] = useState<Tab>("scan");
  const [busy, setBusy] = useState(false);
  const [targetMacOS, setTargetMacOS] = useState("monterey-12.7");
  const [profile, setProfile] = useState<HardwareProfile | null>(null);
  const [plan, setPlan] = useState<BuildPlan | null>(null);
  const [drives, setDrives] = useState<TargetDriveInfo[]>([]);
  const [selectedUsb, setSelectedUsb] = useState("");
  const [bundleOpenCore, setBundleOpenCore] = useState(true);
  const [machoPath, setMachoPath] = useState("");
  const [signIdent, setSignIdent] = useState("org.opendarwinboot.signed");
  const [flashPct, setFlashPct] = useState<number | null>(null);
  const [logOut, setLogOut] = useState<string>("Ready. Click 'Scan This Machine' to begin.");

  useEffect(() => {
    const unlisten1 = listen<{ pct: number }>("flash-progress", (e) => {
      setFlashPct(e.payload.pct);
    });
    const unlisten2 = listen<string>("odb-status", (e) => {
      setLogOut((prev) => `${e.payload}\n${prev}`);
    });
    return () => {
      unlisten1.then((f) => f());
      unlisten2.then((f) => f());
    };
  }, []);

  async function runScan() {
    setBusy(true);
    try {
      const p = await invoke<HardwareProfile>("cmd_probe_host");
      setProfile(p);
      const b = await invoke<BuildPlan>("cmd_solve_plan", {
        targetMacos: targetMacOS,
        catalogPath: null,
      });
      setPlan(b);
      setLogOut(JSON.stringify({ profile: p, plan: b }, null, 2));
    } catch (e) {
      setLogOut(`Error: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function runSynthesize() {
    setBusy(true);
    try {
      const res = await invoke("cmd_synthesize_efi", {
        targetMacos: targetMacOS,
        outputDir: "../../build/studio_efi",
        lpcScope: null,
        cacheDir: bundleOpenCore ? "../../build/cache" : null,
      });
      setLogOut(JSON.stringify(res, null, 2));
    } catch (e) {
      setLogOut(`Error: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function runFetchRecovery() {
    setBusy(true);
    try {
      const slug = targetMacOS.split("-")[0];
      const res = await invoke("cmd_fetch_recovery", {
        osSlug: slug,
        outputDir: "../../build/studio_recovery",
      });
      setLogOut(JSON.stringify(res, null, 2));
    } catch (e) {
      setLogOut(`Error: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function runListDrives() {
    setBusy(true);
    try {
      const d = await invoke<TargetDriveInfo[]>("cmd_list_drives");
      setDrives(d);
      const safe = d.find((x) => x.safe_to_flash);
      if (safe) setSelectedUsb(safe.device_path);
      setLogOut(JSON.stringify(d, null, 2));
    } catch (e) {
      setLogOut(`Error: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function runBuildImage() {
    setBusy(true);
    try {
      const res = await invoke("cmd_build_image", {
        efiDir: "../../build/studio_efi",
        recoveryDir: null,
        outputPath: "../../build/studio_opendarwin.img",
        espMb: 256,
        recoveryMb: 800,
      });
      setLogOut(JSON.stringify(res, null, 2));
    } catch (e) {
      setLogOut(`Error: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function runFlashUsb() {
    if (!selectedUsb) return;
    setBusy(true);
    setFlashPct(0);
    try {
      const res = await invoke("cmd_flash_usb", {
        imagePath: "../../build/studio_opendarwin.img",
        devicePath: selectedUsb,
      });
      setLogOut(JSON.stringify(res, null, 2));
    } catch (e) {
      setLogOut(`Error: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function runInspectMacho() {
    if (!machoPath.trim()) return;
    setBusy(true);
    try {
      const res = await invoke("cmd_inspect_macho", { path: machoPath.trim() });
      setLogOut(JSON.stringify(res, null, 2));
    } catch (e) {
      setLogOut(`Error: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function runSignMacho() {
    if (!machoPath.trim()) return;
    setBusy(true);
    try {
      const res = await invoke("cmd_sign_macho", {
        inputPath: machoPath.trim(),
        outputPath: `${machoPath.trim()}.signed`,
        identifier: signIdent.trim(),
      });
      setLogOut(JSON.stringify(res, null, 2));
    } catch (e) {
      setLogOut(`Error: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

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
          3. Boot Disk &amp; Recovery
        </button>
        <button className={`nav-btn ${tab === "lab" ? "active" : ""}`} onClick={() => setTab("lab")}>
          4. Kernel &amp; Binary Lab
        </button>
      </aside>

      <main className="main">
        <div className="header">
          <h1>
            {tab === "scan" && "Hardware Telemetry & Compatibility Solver"}
            {tab === "efi" && "OpenCore EFI, ACPI SSDT & Driver Synthesizer"}
            {tab === "flash" && "Zero-Mac Installer Fetcher & Rufus-Style Imager"}
            {tab === "lab" && "Mach-O & Kernel Collection (.kc) Inspector"}
          </h1>
          <div className="row">
            <select value={targetMacOS} onChange={(e) => setTargetMacOS(e.target.value)}>
              <option value="monterey-12.7">macOS Monterey (12.7)</option>
              <option value="ventura-13.6">macOS Ventura (13.6)</option>
              <option value="sonoma-14">macOS Sonoma (14)</option>
              <option value="sequoia-15">macOS Sequoia (15)</option>
              <option value="tahoe-16">macOS Tahoe (16+)</option>
            </select>
            <button className="btn" onClick={runScan} disabled={busy}>
              Scan This Machine
            </button>
          </div>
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
                <div style={{ color: "var(--muted)" }}>Run a scan to inspect CPUID, GPUs, and ACPI tables.</div>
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
          <div className="card" style={{ marginBottom: 18 }}>
            <h3>Synthesize OpenCore 1.0.8 EFI + ACPI Hotpatches + ocvalidate</h3>
            <div className="row" style={{ marginBottom: 10 }}>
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
                Build &amp; Validate EFI
              </button>
              <span style={{ color: "var(--muted)", fontSize: 13 }}>
                Target: {targetMacOS}
              </span>
            </div>
          </div>
        )}

        {tab === "flash" && (
          <div className="card" style={{ marginBottom: 18 }}>
            <h3>Apple CDN Recovery, GPT/FAT32 Imager &amp; USB Flasher</h3>
            <div className="row" style={{ marginBottom: 12 }}>
              <button className="btn secondary" onClick={runFetchRecovery} disabled={busy}>
                1. Fetch Apple Recovery
              </button>
              <button className="btn secondary" onClick={runListDrives} disabled={busy}>
                2. Scan Drives
              </button>
              <button className="btn" onClick={runBuildImage} disabled={busy}>
                3. Build Bootable .img
              </button>
              {selectedUsb && (
                <button className="btn" onClick={runFlashUsb} disabled={busy}>
                  4. Flash USB ({selectedUsb})
                </button>
              )}
            </div>
            {flashPct !== null && (
              <div style={{ marginBottom: 10, color: "var(--green)" }}>
                Flash progress: {flashPct}%
              </div>
            )}
            {drives.map((d) => (
              <div key={d.device_path} style={{ padding: "6px 0", borderTop: "1px solid var(--border)" }}>
                <strong>{d.device_path}</strong> — {d.model} ({d.bus_type}, {(d.size_bytes / 1e9).toFixed(1)} GB){" "}
                <span className={`pill ${d.safe_to_flash ? "ok" : "warn"}`}>
                  {d.safe_to_flash ? "USB Target" : d.is_system_disk ? "System Protected" : "Internal"}
                </span>
              </div>
            ))}
          </div>
        )}

        {tab === "lab" && (
          <div className="card" style={{ marginBottom: 18 }}>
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
              <button className="btn secondary" onClick={runSignMacho} disabled={busy}>
                Ad-Hoc SHA-256 Sign
              </button>
            </div>
          </div>
        )}

        <div className="card">
          <h3>Telemetry &amp; Build Output</h3>
          <pre>{logOut}</pre>
        </div>
      </main>
    </div>
  );
}
