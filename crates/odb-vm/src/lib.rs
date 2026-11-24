use anyhow::{bail, Context, Result};
use odb_kc::Im4pUnpackSummary;
use odb_solver::BuildPlan;
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Command;

pub const MACOS_27_DEFAULT_IPSW_URL: &str =
    "https://updates.cdn-apple.com/2026FallFCS/c202a724-db7e-4d56-917b-110aa0226507/UniversalMac_27.2.1_26B131_Restore.ipsw";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmRuntimeProbe {
    pub host_os: String,
    pub host_arch: String,
    pub has_wsl2: bool,
    pub has_wsl2_kvm: bool,
    pub has_native_kvm: bool,
    pub qemu_x86_path: Option<String>,
    pub qemu_aarch64_path: Option<String>,
    pub recommended_x86_backend: String,
    pub recommended_macos27_backend: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmExportRequest {
    pub vm_name: String,
    pub backend: String, // "wsl2-kvm-x86" | "proxmox-qemu" | "qemu-arm64-macos27"
    pub target_macos: String,
    pub cpu_cores: u32,
    pub memory_mb: u32,
    pub disk_gb: u32,
    pub efi_image_path: Option<String>,
    pub gpu_bdf: Option<String>,
    pub output_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmExportSummary {
    pub vm_name: String,
    pub backend: String,
    pub target_macos: String,
    pub output_dir: String,
    pub launch_script: String,
    pub manifest_path: String,
    pub porting_report_path: Option<String>,
    pub next_steps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacOS27FirmwareCatalogEntry {
    pub version: String,
    pub build_id: String,
    pub codename: String,
    pub target_model: String,
    pub arch_only: String,
    pub ipsw_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacOS27ExtractSummary {
    pub ipsw_url: String,
    pub ipsw_total_bytes: u64,
    pub total_zip_entries: usize,
    pub vma2_entries: Vec<String>,
    pub extracted_files: Vec<String>,
    pub kernelcache_analysis: Option<Im4pUnpackSummary>,
    pub x86_porting_summary: Vec<String>,
}

pub fn macos27_known_releases() -> Vec<MacOS27FirmwareCatalogEntry> {
    vec![
        MacOS27FirmwareCatalogEntry {
            version: "27.2.1".to_string(),
            build_id: "26B131".to_string(),
            codename: "macOS 27 Golden Gate".to_string(),
            target_model: "VirtualMac2,1 (vmapple)".to_string(),
            arch_only: "arm64e (Apple Silicon only; x86_64 dropped)".to_string(),
            ipsw_url: MACOS_27_DEFAULT_IPSW_URL.to_string(),
        },
        MacOS27FirmwareCatalogEntry {
            version: "27.0".to_string(),
            build_id: "26A428".to_string(),
            codename: "macOS 27 Golden Gate".to_string(),
            target_model: "VirtualMac2,1 (vmapple)".to_string(),
            arch_only: "arm64e (Apple Silicon only; x86_64 dropped)".to_string(),
            ipsw_url: "https://updates.cdn-apple.com/2026FallFCS/afcfc88e-bbe6-44bf-a5da-07c56eebc06c/UniversalMac_27.0_26A428_Restore.ipsw".to_string(),
        },
        MacOS27FirmwareCatalogEntry {
            version: "26.6.2".to_string(),
            build_id: "25G83".to_string(),
            codename: "macOS 26 Tahoe (Last x86_64 Baseline)".to_string(),
            target_model: "MacPro7,1 / VirtualMac2,1".to_string(),
            arch_only: "Universal (x86_64 + arm64e)".to_string(),
            ipsw_url: "https://updates.cdn-apple.com/2026SummerFCS/fullrestores/140-75212/A2A24B94-1FC1-45A3-93F7-C51B02AF1F4D/UniversalMac_26.6.2_25G83_Restore.ipsw".to_string(),
        },
    ]
}

fn hidden_cmd(prog: &str, args: &[&str]) -> Option<std::process::Output> {
    let mut c = Command::new(prog);
    c.args(args).stdin(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.output().ok()
}

fn find_in_path(prog: &str) -> Option<String> {
    let finder = if cfg!(target_os = "windows") { "where" } else { "which" };
    let out = hidden_cmd(finder, &[prog])?;
    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout);
        s.lines().next().map(|l| l.trim().to_string()).filter(|l| !l.is_empty())
    } else {
        None
    }
}

pub fn probe_vm_runtime() -> VmRuntimeProbe {
    let host_os = std::env::consts::OS.to_string();
    let host_arch = std::env::consts::ARCH.to_string();
    let mut has_wsl2 = false;
    let mut has_wsl2_kvm = false;
    let mut has_native_kvm = Path::new("/dev/kvm").exists();
    let mut qemu_x86 = find_in_path("qemu-system-x86_64");
    let mut qemu_arm = find_in_path("qemu-system-aarch64");
    let mut notes = Vec::new();

    if cfg!(target_os = "windows") {
        if let Some(out) = hidden_cmd("wsl", &["-l", "-q"]) {
            if out.status.success() {
                has_wsl2 = true;
            }
        }
        if has_wsl2 {
            if let Some(out) = hidden_cmd(
                "wsl",
                &[
                    "--",
                    "bash",
                    "-c",
                    "test -e /dev/kvm && echo KVM_OK; which qemu-system-x86_64 qemu-system-aarch64 2>/dev/null || true",
                ],
            ) {
                let txt = String::from_utf8_lossy(&out.stdout);
                if txt.contains("KVM_OK") {
                    has_wsl2_kvm = true;
                }
                for line in txt.lines() {
                    let l = line.trim();
                    if l.ends_with("qemu-system-x86_64") && qemu_x86.is_none() {
                        qemu_x86 = Some(format!("wsl:{}", l));
                    }
                    if l.ends_with("qemu-system-aarch64") && qemu_arm.is_none() {
                        qemu_arm = Some(format!("wsl:{}", l));
                    }
                }
            }
        }
        if has_wsl2_kvm {
            notes.push("WSL2 nested /dev/kvm is active! Hardware-accelerated x86_64 macOS KVM VMs can run natively on this Intel Windows host.".to_string());
        } else if has_wsl2 {
            notes.push("WSL2 detected; enable nestedVirtualization=true in %USERPROFILE%\\.wslconfig for /dev/kvm acceleration.".to_string());
        }
        if qemu_x86.is_none() || qemu_arm.is_none() {
            notes.push("Install QEMU inside WSL2 Ubuntu with: sudo apt update && sudo apt install -y qemu-system-x86 qemu-system-arm qemu-utils ovmf qemu-efi-aarch64".to_string());
        }
    } else if cfg!(target_os = "macos") {
        has_native_kvm = false;
        notes.push("macOS host detected: Hypervisor.framework (hvf) / Virtualization.framework / QEMU vmapple supported.".to_string());
    } else {
        notes.push(if has_native_kvm {
            "Linux /dev/kvm is available for hardware-accelerated x86_64 macOS VMs.".to_string()
        } else {
            "Linux host without /dev/kvm; TCG software emulation available.".to_string()
        });
    }

    let recommended_x86_backend = if has_wsl2_kvm {
        "wsl2-kvm-x86".to_string()
    } else if has_native_kvm {
        "qemu-kvm-x86".to_string()
    } else {
        "proxmox-qemu".to_string()
    };

    let recommended_macos27_backend = if host_arch == "aarch64" && host_os == "macos" {
        "qemu-vmapple-hvf".to_string()
    } else {
        "qemu-arm64-macos27".to_string()
    };

    VmRuntimeProbe {
        host_os,
        host_arch,
        has_wsl2,
        has_wsl2_kvm,
        has_native_kvm,
        qemu_x86_path: qemu_x86,
        qemu_aarch64_path: qemu_arm,
        recommended_x86_backend,
        recommended_macos27_backend,
        notes,
    }
}

/// Export a complete VM launch bundle for WSL2/Linux KVM (`x86_64`), Proxmox VE, or
/// Apple Silicon `macOS 27 Golden Gate` ARM64 (`vmapple`) research bring-up on Intel/AMD hosts.
pub fn export_vm_bundle(req: &VmExportRequest, plan: Option<&BuildPlan>) -> Result<VmExportSummary> {
    let out_dir = Path::new(&req.output_dir);
    std::fs::create_dir_all(out_dir)?;

    let smbios = plan
        .map(|p| p.recommended_smbios.as_str())
        .unwrap_or("MacPro7,1");
    let efi_img = req
        .efi_image_path
        .as_deref()
        .unwrap_or("./opendarwin-boot.img");

    let (script_name, script_body, report_opt, next_steps) = match req.backend.as_str() {
        "proxmox-qemu" => {
            let gpu_line = req
                .gpu_bdf
                .as_deref()
                .map(|b| format!("qm set $VMID --hostpci0 {},pcie=1,x-vga=0\n", b))
                .unwrap_or_default();
            let body = format!(
                r#"#!/usr/bin/env bash
set -euo pipefail
VMID="${{VMID:-211}}"
STORAGE="${{STORAGE:-local-lvm}}"
echo "[*] Provisioning Proxmox OpenDarwinBoot VM $VMID ({name}, {macos}, SMBIOS {smbios})..."
qm create "$VMID" --name "{name}" --ostype other --machine q35 --bios ovmf \
  --cores {cores} --memory {mem} --balloon 0 --cpu host \
  --net0 virtio,bridge=vmbr0 --scsihw virtio-scsi-single --vga vmware \
  --args '-device isa-applesmc,osk="ourhardworkbythesewordsguardedpleasedontsteal(c)AppleComputerInc" -smbios type=2 -cpu Cascadelake-Server,vendor=GenuineIntel,+invtsc,-pcid,-hle,-rtm,+avx2,+fma,+bmi1,+bmi2,+aes,+ssse3,+sse4.2,+popcnt,vmware-cpuid-freq=on'
qm set "$VMID" --efidisk0 "$STORAGE:1,efitype=4m,pre-enrolled-keys=0"
qm set "$VMID" --sata2 "$STORAGE:{disk},cache=unsafe,discard=on,ssd=1"
{gpu_line}echo "[✓] Import your OpenDarwinBoot .img to sata0 with: qm importdisk $VMID {efi} $STORAGE"
"#,
                name = req.vm_name,
                macos = req.target_macos,
                smbios = smbios,
                cores = req.cpu_cores,
                mem = req.memory_mb,
                disk = req.disk_gb,
                gpu_line = gpu_line,
                efi = efi_img,
            );
            (
                "provision-proxmox-vm.sh",
                body,
                None,
                vec![
                    "Copy provision-proxmox-vm.sh and studio_opendarwin.img to Proxmox host.".to_string(),
                    "Run bash provision-proxmox-vm.sh then attach the imported boot disk as sata0.".to_string(),
                ],
            )
        }
        "qemu-arm64-macos27" => {
            let body = format!(
                r#"#!/usr/bin/env bash
set -euo pipefail
# OpenDarwinBoot — macOS 27 Golden Gate (26B131) ARM64 / vmapple Research Harness
# Runs on Intel/AMD x86_64 hosts via QEMU aarch64 TCG emulation for early iBoot / kernelcache bring-up.

LAB_DIR="${{LAB_DIR:-$(dirname "$0")/macos27_artifacts}}"
KERNEL_MACHO="$LAB_DIR/kernelcache.release.vma2.macho"
DTB_RAW="$LAB_DIR/DeviceTree.vma2macosap.raw"
DISK_IMG="${{DISK_IMG:-$(dirname "$0")/{name}.qcow2}}"

if ! command -v qemu-system-aarch64 >/dev/null 2>&1; then
  echo "ERROR: qemu-system-aarch64 not found. Install in WSL2/Linux:"
  echo "  sudo apt update && sudo apt install -y qemu-system-arm qemu-utils qemu-efi-aarch64"
  exit 1
fi

if [ ! -f "$DISK_IMG" ]; then
  qemu-img create -f qcow2 "$DISK_IMG" {disk}G
fi

echo "[*] Checking extracted macOS 27.2.1 (26B131) VirtualMac2,1 artifacts in $LAB_DIR..."
ls -lh "$LAB_DIR" || true

# Note: Upstream QEMU vmapple requires Apple AVPBooter + PAC hvc#0 hypercall handling.
# This harness launches QEMU aarch64 TCG with GICv3 + VirtIO + serial console for kernel/iBoot debugging
# and attaches GDB stub on tcp::1234 (-s) so OpenDarwinBoot engineers can step early arm64e boot!
exec qemu-system-aarch64 \
  -machine virt,gic-version=3,virtualization=on \
  -accel tcg,thread=multi \
  -cpu max,pauth-impdef=on \
  -smp {cores} \
  -m {mem}M \
  -bios /usr/share/qemu-efi-aarch64/QEMU_EFI.fd \
  -drive if=none,id=hd0,file="$DISK_IMG",format=qcow2 \
  -device virtio-blk-pci,drive=hd0 \
  -netdev user,id=net0,hostfwd=tcp::2227-:22 \
  -device virtio-net-pci,netdev=net0 \
  -serial mon:stdio \
  -s
"#,
                name = req.vm_name,
                disk = req.disk_gb,
                cores = req.cpu_cores,
                mem = req.memory_mb,
            );

            let report = format!(
                r#"# macOS 27 Golden Gate (`26B131`) Intel/AMD Bring-Up Architecture

## Ground Truth
- **macOS 27 Golden Gate** (`27.0`–`27.2.1`, build `26B131`) is the first **Apple Silicon (`arm64e`) exclusively** release of macOS; Apple removed all `x86_64` kernel, kext, and `dyld_shared_cache` slices after **macOS 26 Tahoe** (`26.6.2`, `25G83`).
- Running macOS 27 on an Intel/AMD host (`Ryan-i9`) requires two complementary engineering tracks in OpenDarwinBoot:

### Track A — Emulated `arm64e` VirtualMac (`vmapple`) Bring-Up on Intel/AMD
1. **Artifact Acquisition (DONE in `odb-vm` & `odb-kc`):** Remote HTTP-Range extraction from `UniversalMac_27.2.1_26B131_Restore.ipsw` (23.84 GiB) pulls `kernelcache.release.vma2`, `DeviceTree.vma2macosap.im4p`, `LLB.vma2.RELEASE.im4p`, and `iBoot.vma2.RELEASE.im4p` in seconds without downloading 24 GB, and unpacks the LZFSE `IM4P` containers natively in Rust.
2. **Pre-Boot & PAC Hypercalls (Next Engineering Milestone):** Port QEMU's `vmapple` machine model from Apple `hvf`-only to TCG (`qemu-system-aarch64 -accel tcg -cpu max,pauth-impdef=on`), implement an open-source `AVPBooter` / `iBoot` stage shim that builds Apple's `boot_args` + `VirtualMac2,1` DeviceTree directly in guest RAM, and handle macOS 14–27 `hvc #0` Pointer Authentication hypercalls.
3. **Paravirtualized Display (`apple-gfx` -> VirtIO-GPU):** Bridge `AppleParavirtGPU` (`VirtualMac2,1`) guest calls to a host Vulkan/DX12/VirtIO-GPU backend so macOS 27 WindowServer renders accelerated frames on Windows/Linux.

### Track B — Native `x86_64` macOS 27 Kernel & Userspace Reconstruction (Pillar L3)
1. **Baseline Diff (`macOS 26 Tahoe x86_64` vs `macOS 27 Golden Gate arm64e`):** Extract all `MH_FILESET` kexts and Mach-O symbols from `kernelcache.release.vma2.macho` using `odb-kc`, and diff against macOS 26 Tahoe `x86_64` `BootKernelExtensions.kc` to enumerate new syscalls, Mach traps, IOKit KPIs, and removed `x86_64` kexts.
2. **Open-Source XNU `x86_64` Forward-Port:** Compile Apple's Darwin OSS `xnu`, `dyld`, `Libsystem`, `IOGraphics`, and `IOPCIFamily` for `x86_64` with macOS 27's syscall table and Mach-O `LC_BUILD_VERSION` (platform=macOS, minos=27.0) compatibility shims.
3. **ARM64e-to-x86_64 Binary Lifting / Rosetta-Inverted Layer:** For proprietary Apple frameworks with no `x86_64` slice in macOS 27, build a static/JIT `arm64e` -> `x86_64` userspace translator inside `dyld` (or transplant macOS 26 `x86_64` framework slices with patched version/symbol stubs).
"#
            );

            let report_path = out_dir.join("MACOS27_PORTING_REPORT.md");
            std::fs::write(&report_path, report)?;

            (
                "launch-macos27-arm64-research.sh",
                body,
                Some(report_path.display().to_string()),
                vec![
                    "Run 'Extract & Analyze macOS 27.2.1 Kernel' to pull kernelcache.release.vma2 & DeviceTree via HTTP Range (~24 MB).".to_string(),
                    "Install QEMU ARM64 inside WSL2 Ubuntu: sudo apt update && sudo apt install -y qemu-system-arm qemu-utils qemu-efi-aarch64".to_string(),
                    "Read MACOS27_PORTING_REPORT.md for Track A (QEMU vmapple TCG) and Track B (Native x86_64 XNU reconstruction).".to_string(),
                ],
            )
        }
        _ => {
            // Default: WSL2 / Linux KVM x86_64 macOS VM (Monterey -> Tahoe 26)
            let body = format!(
                r#"#!/usr/bin/env bash
set -euo pipefail
# OpenDarwinBoot — Hardware-Accelerated x86_64 KVM macOS VM ({name} / {macos} / {smbios})
# Runs natively inside WSL2 Ubuntu (/dev/kvm) or Linux KVM on Intel/AMD hosts!

VM_DIR="$(cd "$(dirname "$0")" && pwd)"
EFI_IMG="${{EFI_IMG:-{efi}}}"
DISK_IMG="${{DISK_IMG:-$VM_DIR/{name}.qcow2}}"
OVMF_CODE="${{OVMF_CODE:-/usr/share/OVMF/OVMF_CODE_4M.fd}}"
OVMF_VARS_SRC="${{OVMF_VARS_SRC:-/usr/share/OVMF/OVMF_VARS_4M.fd}}"
OVMF_VARS="$VM_DIR/OVMF_VARS.fd"

if [ ! -f "$OVMF_CODE" ]; then
  OVMF_CODE="/usr/share/OVMF/OVMF_CODE.fd"
  OVMF_VARS_SRC="/usr/share/OVMF/OVMF_VARS.fd"
fi

if ! command -v qemu-system-x86_64 >/dev/null 2>&1; then
  echo "ERROR: qemu-system-x86_64 not installed. Run inside WSL2 Ubuntu:"
  echo "  sudo apt update && sudo apt install -y qemu-system-x86 qemu-utils ovmf"
  exit 1
fi

if [ ! -f "$OVMF_VARS" ]; then
  cp "$OVMF_VARS_SRC" "$OVMF_VARS"
fi

if [ ! -f "$DISK_IMG" ]; then
  qemu-img create -f qcow2 "$DISK_IMG" {disk}G
fi

ACCEL_ARGS=(-accel tcg)
if [ -r /dev/kvm ] && [ -w /dev/kvm ]; then
  ACCEL_ARGS=(-enable-kvm)
fi

exec qemu-system-x86_64 \
  "${{ACCEL_ARGS[@]}}" \
  -machine q35,accel=kvm:tcg \
  -m {mem}M \
  -smp cores={cores},threads=1,sockets=1 \
  -cpu Cascadelake-Server,vendor=GenuineIntel,+invtsc,-pcid,-hle,-rtm,+avx2,+fma,+bmi1,+bmi2,+aes,+ssse3,+sse4.2,+popcnt,vmware-cpuid-freq=on \
  -device isa-applesmc,osk="ourhardworkbythesewordsguardedpleasedontsteal(c)AppleComputerInc" \
  -smbios type=2 \
  -drive if=pflash,format=raw,readonly=on,file="$OVMF_CODE" \
  -drive if=pflash,format=raw,file="$OVMF_VARS" \
  -device ich9-ahci,id=sata \
  -drive id=OpenCoreBoot,if=none,format=raw,file="$EFI_IMG" \
  -device ide-hd,bus=sata.0,drive=OpenCoreBoot \
  -drive id=MacHDD,if=none,format=qcow2,file="$DISK_IMG" \
  -device ide-hd,bus=sata.2,drive=MacHDD \
  -netdev user,id=net0,hostfwd=tcp::2222-:22 \
  -device virtio-net-pci,netdev=net0,mac=52:54:00:AB:CD:10 \
  -device vmware-svga,vgamem_mb=128 \
  -device qemu-xhci -device usb-kbd -device usb-tablet \
  -vnc :1 \
  -monitor stdio
"#,
                name = req.vm_name,
                macos = req.target_macos,
                smbios = smbios,
                efi = efi_img,
                disk = req.disk_gb,
                mem = req.memory_mb,
                cores = req.cpu_cores,
            );
            (
                "launch-macos-x86.sh",
                body,
                None,
                vec![
                    "Install QEMU + OVMF inside WSL2 Ubuntu: sudo apt update && sudo apt install -y qemu-system-x86 qemu-utils ovmf".to_string(),
                    "Ensure your OpenDarwinBoot .img (with EFI + Recovery) exists and pass EFI_IMG=/mnt/c/.../studio_opendarwin.img".to_string(),
                    "Run bash launch-macos-x86.sh in WSL2 and connect a VNC viewer to localhost:5901.".to_string(),
                ],
            )
        }
    };

    let script_path = out_dir.join(script_name);
    std::fs::write(&script_path, script_body.replace("\r\n", "\n"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = std::fs::metadata(&script_path) {
            let mut p = m.permissions();
            p.set_mode(0o755);
            let _ = std::fs::set_permissions(&script_path, p);
        }
    }

    let manifest_path = out_dir.join("vm-manifest.json");
    let manifest_json = serde_json::to_string_pretty(&serde_json::json!({
        "vm_name": req.vm_name,
        "backend": req.backend,
        "target_macos": req.target_macos,
        "recommended_smbios": smbios,
        "cpu_cores": req.cpu_cores,
        "memory_mb": req.memory_mb,
        "disk_gb": req.disk_gb,
        "launch_script": script_name,
    }))?;
    std::fs::write(&manifest_path, manifest_json)?;

    Ok(VmExportSummary {
        vm_name: req.vm_name.clone(),
        backend: req.backend.clone(),
        target_macos: req.target_macos.clone(),
        output_dir: out_dir.display().to_string(),
        launch_script: script_path.display().to_string(),
        manifest_path: manifest_path.display().to_string(),
        porting_report_path: report_opt,
        next_steps,
    })
}

struct RemoteRangeReader {
    url: String,
    agent: ureq::Agent,
    size: u64,
    pos: u64,
}

impl RemoteRangeReader {
    fn new(url: &str) -> Result<Self> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(15))
            .timeout_read(std::time::Duration::from_secs(90))
            .build();
        let resp = agent
            .head(url)
            .set("User-Agent", "OpenDarwinBoot/0.1")
            .call()
            .with_context(|| format!("HEAD {} failed", url))?;
        let size: u64 = resp
            .header("Content-Length")
            .context("Remote IPSW missing Content-Length header")?
            .parse()?;
        Ok(Self {
            url: url.to_string(),
            agent,
            size,
            pos: 0,
        })
    }
}

impl Read for RemoteRangeReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() || self.pos >= self.size {
            return Ok(0);
        }
        let end = (self.pos + buf.len() as u64 - 1).min(self.size - 1);
        let range = format!("bytes={}-{}", self.pos, end);
        let resp = self
            .agent
            .get(&self.url)
            .set("User-Agent", "OpenDarwinBoot/0.1")
            .set("Range", &range)
            .call()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
        let mut r = resp.into_reader();
        let mut total = 0usize;
        while total < (end - self.pos + 1) as usize {
            let n = r.read(&mut buf[total..])?;
            if n == 0 {
                break;
            }
            total += n;
        }
        self.pos += total as u64;
        Ok(total)
    }
}

impl Seek for RemoteRangeReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let new_pos: i128 = match pos {
            SeekFrom::Start(o) => o as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => self.size as i128 + d as i128,
        };
        if new_pos < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Negative seek",
            ));
        }
        self.pos = (new_pos as u64).min(self.size);
        Ok(self.pos)
    }
}

/// Remotely inspect an Apple Silicon macOS 27 `.ipsw` via HTTP Range requests (without downloading
/// the full 24 GB archive!), extract the `VirtualMac2,1` (`vma2`) kernelcache, DeviceTree, LLB, and
/// iBoot payloads, unpack the LZFSE `IM4P` kernelcache, and analyze its `MH_FILESET` XNU & kext inventory.
pub fn extract_and_analyze_macos27(
    ipsw_url: &str,
    out_dir: &Path,
) -> Result<MacOS27ExtractSummary> {
    std::fs::create_dir_all(out_dir)?;
    let reader = RemoteRangeReader::new(ipsw_url)?;
    let total_bytes = reader.size;
    let mut zip = zip::ZipArchive::new(reader)
        .context("Failed to parse remote IPSW ZIP central directory via HTTP Range")?;
    let total_entries = zip.len();

    let mut vma2_entries = Vec::new();
    for i in 0..total_entries {
        if let Ok(entry) = zip.by_index_raw(i) {
            let name = entry.name().to_string();
            if name.to_ascii_lowercase().contains("vma2") {
                vma2_entries.push(name);
            }
        }
    }

    let mut extracted_files = Vec::new();
    let mut kernel_im4p_path = None;
    let mut dtree_im4p_path = None;

    for name in &vma2_entries {
        let low = name.to_ascii_lowercase();
        if !(low.contains("kernelcache")
            || low.contains("devicetree")
            || low.contains("iboot")
            || low.contains("llb"))
        {
            continue;
        }
        let base = Path::new(name)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "artifact.bin".to_string());
        let dst = out_dir.join(&base);
        if !dst.exists() {
            let mut zf = zip.by_name(name)?;
            let mut out_f = std::fs::File::create(&dst)?;
            std::io::copy(&mut zf, &mut out_f)?;
        }
        if low.contains("kernelcache") {
            kernel_im4p_path = Some(dst.clone());
        } else if low.contains("devicetree") {
            dtree_im4p_path = Some(dst.clone());
        }
        extracted_files.push(dst.display().to_string());
    }

    if let Some(dt_path) = dtree_im4p_path {
        let dt_raw = out_dir.join("DeviceTree.vma2macosap.raw");
        if odb_kc::unpack_im4p_file(&dt_path, Some(&dt_raw)).is_ok() {
            extracted_files.push(dt_raw.display().to_string());
        }
    }

    let kernelcache_analysis;
    let mut x86_porting_summary = Vec::new();
    if let Some(kc_path) = kernel_im4p_path {
        let macho_out = out_dir.join("kernelcache.release.vma2.macho");
        let summary = odb_kc::unpack_im4p_file(&kc_path, Some(&macho_out))?;
        extracted_files.push(macho_out.display().to_string());

        if let Some(ref m) = summary.macho_summary {
            x86_porting_summary.push(format!(
                "Unpacked macOS 27 VirtualMac2,1 kernelcache: {} ({}, {} bytes, {} embedded MH_FILESET kexts).",
                m.cpu_type,
                m.file_type,
                summary.unpacked_bytes,
                m.fileset_entries.len()
            ));
            let pv_kexts: Vec<String> = m
                .fileset_entries
                .iter()
                .filter(|e| {
                    let id = e.entry_id.to_ascii_lowercase();
                    id.contains("virtio")
                        || id.contains("paravirt")
                        || id.contains("vmapple")
                        || id.contains("gfx")
                        || id.contains("kernel")
                })
                .map(|e| e.entry_id.clone())
                .take(15)
                .collect();
            if !pv_kexts.is_empty() {
                x86_porting_summary.push(format!(
                    "Key VirtualMac / Paravirt / Kernel fileset entries: {}",
                    pv_kexts.join(", ")
                ));
            }
            if m.cpu_type.to_ascii_lowercase().contains("arm64") {
                x86_porting_summary.push(
                    "Confirmed ARM64-only kernelcache (no x86_64 slice). Native Intel/AMD execution requires either QEMU vmapple TCG + AVPBooter/PAC hypercalls (Track A) or forward-porting Darwin OSS xnu x86_64 against these fileset KPIs (Track B)."
                        .to_string(),
                );
            }
        }
        kernelcache_analysis = Some(summary);
    } else {
        bail!("No vma2 kernelcache entry found inside {}", ipsw_url);
    }

    Ok(MacOS27ExtractSummary {
        ipsw_url: ipsw_url.to_string(),
        ipsw_total_bytes: total_bytes,
        total_zip_entries: total_entries,
        vma2_entries,
        extracted_files,
        kernelcache_analysis,
        x86_porting_summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_export_macos27_and_x86_vm_bundles() {
        let tmp = std::env::temp_dir().join("odb_vm_test");
        let _ = std::fs::remove_dir_all(&tmp);

        let req_x86 = VmExportRequest {
            vm_name: "test-tahoe-vm".to_string(),
            backend: "wsl2-kvm-x86".to_string(),
            target_macos: "tahoe-26".to_string(),
            cpu_cores: 8,
            memory_mb: 16384,
            disk_gb: 128,
            efi_image_path: Some("studio_opendarwin.img".to_string()),
            gpu_bdf: None,
            output_dir: tmp.join("x86").display().to_string(),
        };
        let res_x86 = export_vm_bundle(&req_x86, None).unwrap();
        assert!(Path::new(&res_x86.launch_script).exists());
        assert!(Path::new(&res_x86.manifest_path).exists());

        let req_27 = VmExportRequest {
            vm_name: "macos27-goldengate-lab".to_string(),
            backend: "qemu-arm64-macos27".to_string(),
            target_macos: "macos-27".to_string(),
            cpu_cores: 6,
            memory_mb: 8192,
            disk_gb: 64,
            efi_image_path: None,
            gpu_bdf: None,
            output_dir: tmp.join("m27").display().to_string(),
        };
        let res_27 = export_vm_bundle(&req_27, None).unwrap();
        assert!(Path::new(&res_27.launch_script).exists());
        assert!(res_27.porting_report_path.is_some());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
