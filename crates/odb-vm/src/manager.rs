use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeVmRuntime {
    pub qemu_x86_exe: Option<String>,
    pub qemu_arm64_exe: Option<String>,
    pub qemu_img_exe: Option<String>,
    pub has_reims_vgpu: bool,
    pub reims_rom_path: Option<String>,
    pub ambrosia_bin_path: Option<String>,
    pub ovmf_code_path: Option<String>,
    pub ovmf_vars_path: Option<String>,
    pub default_accel_x86: String,
    pub default_accel_arm64: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmLogSnapshot {
    pub vm_id: String,
    pub running: bool,
    pub serial_tail: Vec<String>,
    pub stderr_tail: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedVm {
    pub id: String,
    pub name: String,
    pub macos_version: String,
    pub arch: String,        // "x86_64" | "arm64"
    pub gpu_mode: String,    // "reims-vgpu" | "vmware-svga" | "headless"
    pub cpu_cores: u32,
    pub memory_mb: u32,
    pub disk_gb: u32,
    pub resolution: String,  // e.g. "1920x1080"
    pub vm_dir: String,
    pub disk_path: String,
    pub aux_path: Option<String>,
    pub boot_img_path: Option<String>,
    pub config_cpio_path: Option<String>,
    pub ecid: Option<String>,
    pub ssh_port: u16,
    #[serde(default)]
    pub extra_qemu_args: Vec<String>,
    pub pid: Option<u32>,
    /// When that process started. The system gives the IDs of ended processes to new ones.
    #[serde(default)]
    pub process_started: Option<String>,
    pub running: bool,
    pub status_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateVmRequest {
    pub name: String,
    pub macos_version: String,
    pub arch: String,       // "auto" | "x86_64" | "arm64"
    pub gpu_mode: String,   // "reims-vgpu" | "vmware-svga"
    pub cpu_cores: u32,
    pub memory_mb: u32,
    pub disk_gb: u32,
    pub resolution: String,
    pub boot_img_path: Option<String>,
    pub existing_disk_path: Option<String>,
    pub existing_aux_path: Option<String>,
    pub existing_cpio_path: Option<String>,
    pub existing_ecid: Option<String>,
}

fn find_first_existing(candidates: &[PathBuf]) -> Option<String> {
    candidates
        .iter()
        .find(|p| p.exists())
        .map(|p| p.display().to_string())
}

fn user_profile_dir() -> PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

fn local_app_data_dir() -> PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| user_profile_dir().join(".local/share"))
}

pub fn detect_native_qemu_runtime(workspace_root: &Path) -> NativeVmRuntime {
    let home = user_profile_dir();
    let local_app = local_app_data_dir();
    let x86_name = if cfg!(target_os = "windows") {
        "qemu-system-x86_64.exe"
    } else {
        "qemu-system-x86_64"
    };
    let arm_name = if cfg!(target_os = "windows") {
        "qemu-system-aarch64.exe"
    } else {
        "qemu-system-aarch64"
    };
    let img_name = if cfg!(target_os = "windows") {
        "qemu-img.exe"
    } else {
        "qemu-img"
    };

    let reims_qemu_dirs = vec![
        workspace_root.join("runtime/qemu/bin"),
        workspace_root.join("runtime/qemu"),
        local_app.join("reims-ctl/qemu/current/bin"),
        home.join(".local/share/reims-ctl/qemu/current/bin"),
        home.join("reims-vgpu/build/qemu"),
        PathBuf::from("/opt/opendarwin-vmapple/bin"),
        PathBuf::from(r"C:\Program Files\qemu"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/opt/homebrew/bin"),
    ];

    let x86_cands: Vec<PathBuf> = reims_qemu_dirs.iter().map(|d| d.join(x86_name)).collect();
    let arm_cands: Vec<PathBuf> = reims_qemu_dirs.iter().map(|d| d.join(arm_name)).collect();
    let img_cands: Vec<PathBuf> = reims_qemu_dirs.iter().map(|d| d.join(img_name)).collect();

    let qemu_x86_exe = find_first_existing(&x86_cands);
    let qemu_arm64_exe = find_first_existing(&arm_cands);
    let qemu_img_exe = find_first_existing(&img_cands);

    let helper_name = if cfg!(target_os = "windows") {
        "reims-vgpu-compile.exe"
    } else {
        "reims-vgpu-compile"
    };
    let has_reims_vgpu = reims_qemu_dirs.iter().any(|d| d.join(helper_name).exists());

    let reims_rom_path = find_first_existing(&[
        workspace_root.join("runtime/ReimsGraphics.rom"),
        home.join("reims-vgpu/firmware/prebuilt/ReimsGraphics.rom"),
    ]);

    let ambrosia_bin_path = find_first_existing(&[
        workspace_root.join("runtime/ambrosia-0.1.3.bin"),
        local_app.join("reims-ctl/ambrosia/ambrosia-0.1.3.bin"),
        home.join(".local/share/reims-ctl/ambrosia/ambrosia-0.1.3.bin"),
        PathBuf::from("/opt/opendarwin-vmapple/bin/ambrosia-0.1.3.bin"),
    ]);

    let mut ovmf_code_cands = vec![
        workspace_root.join("runtime/edk2-x86_64-code.fd"),
        PathBuf::from("/usr/share/OVMF/OVMF_CODE_4M.fd"),
        PathBuf::from("/usr/share/OVMF/OVMF_CODE.fd"),
        PathBuf::from("/usr/share/qemu/edk2-x86_64-code.fd"),
    ];
    let mut ovmf_vars_cands = vec![
        workspace_root.join("runtime/edk2-i386-vars.fd"),
        PathBuf::from("/usr/share/OVMF/OVMF_VARS_4M.fd"),
        PathBuf::from("/usr/share/OVMF/OVMF_VARS.fd"),
        PathBuf::from("/usr/share/qemu/edk2-i386-vars.fd"),
    ];
    for d in &reims_qemu_dirs {
        if let Some(prefix) = d.parent() {
            ovmf_code_cands.push(prefix.join("share/qemu/edk2-x86_64-code.fd"));
            ovmf_code_cands.push(prefix.join("share/edk2-x86_64-code.fd"));
            ovmf_vars_cands.push(prefix.join("share/qemu/edk2-i386-vars.fd"));
            ovmf_vars_cands.push(prefix.join("share/edk2-i386-vars.fd"));
        }
        ovmf_code_cands.push(d.join("share/edk2-x86_64-code.fd"));
        ovmf_vars_cands.push(d.join("share/edk2-i386-vars.fd"));
    }
    let ovmf_code_path = find_first_existing(&ovmf_code_cands);
    let ovmf_vars_path = find_first_existing(&ovmf_vars_cands);

    let default_accel_x86 = if cfg!(target_os = "windows") {
        "whpx".to_string()
    } else if cfg!(target_os = "macos") && cfg!(target_arch = "x86_64") {
        "hvf".to_string()
    } else if cfg!(target_os = "linux") && cfg!(target_arch = "x86_64") && Path::new("/dev/kvm").exists() {
        "kvm".to_string()
    } else {
        "tcg,thread=multi".to_string()
    };

    let default_accel_arm64 = if cfg!(target_os = "macos") && cfg!(target_arch = "aarch64") {
        "hvf,kernel-irqchip=on".to_string()
    } else if cfg!(target_os = "linux") && cfg!(target_arch = "aarch64") && Path::new("/dev/kvm").exists() {
        "kvm".to_string()
    } else {
        "tcg,thread=multi,tb-size=1024".to_string()
    };

    let mut notes = Vec::new();
    if has_reims_vgpu {
        notes.push("Native Vulkan Metal-accelerated virtual GPU (reims-vgpu) detected! VMs launch with native desktop GUI windows — no Linux required.".to_string());
    } else if qemu_x86_exe.is_some() || qemu_arm64_exe.is_some() {
        notes.push("Native QEMU detected. Build or install the reims-vgpu Vulkan QEMU bundle for hardware-accelerated Metal GUI windows.".to_string());
    } else {
        notes.push("No native QEMU binary found yet; Studio can use the bundled runtime once installed.".to_string());
    }

    NativeVmRuntime {
        qemu_x86_exe,
        qemu_arm64_exe,
        qemu_img_exe,
        has_reims_vgpu,
        reims_rom_path,
        ambrosia_bin_path,
        ovmf_code_path,
        ovmf_vars_path,
        default_accel_x86,
        default_accel_arm64,
        notes,
    }
}

fn registry_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join("vms").join("vms.json")
}

/// Hold this while reading, changing and saving the list, so two actions can't undo each other.
fn lock_registry() -> MutexGuard<'static, ()> {
    static REGISTRY: Mutex<()> = Mutex::new(());
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Check whether the process saved for a VM is still that VM, and not a program that got its ID since.
fn refresh_running(vm: &mut ManagedVm) {
    let process = vm.pid.and_then(odb_host::find_process).filter(|p| match &vm.process_started {
        Some(started) => p.started == *started,
        // Started by an older version, which only saved the ID
        None => p.program.to_ascii_lowercase().starts_with("qemu"),
    });
    vm.running = process.is_some();
    vm.process_started = process.map(|p| p.started);
    if !vm.running && vm.pid.take().is_some() {
        vm.status_note = "Stopped.".to_string();
    }
}

/// Read a saved list: `None` if there isn't one, and an inner error if it's damaged. A file that is
/// only locked for a moment is an outer error, because its contents are still good.
fn read_registry_file(path: &Path) -> Result<Option<serde_json::Result<Vec<ManagedVm>>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("Can't read {}", path.display())),
    }
}

fn load_vm_registry(workspace_root: &Path) -> Result<Vec<ManagedVm>> {
    let path = registry_path(workspace_root);
    let backup = path.with_file_name("vms.json.bak");
    let mut vms = match (read_registry_file(&path)?, read_registry_file(&backup)?) {
        (Some(Ok(vms)), _) => vms,
        // Damaged or missing, but the version before it is fine
        (_, Some(Ok(vms))) => vms,
        (None, _) => Vec::new(),
        // Not an empty list: the next save would make that permanent
        (Some(Err(e)), _) => {
            return Err(anyhow::Error::new(e).context(format!(
                "The list of virtual machines can't be read. Their disks are untouched. Repair {}, or move it to another folder to start a new list",
                path.display()
            )))
        }
    };
    vms.iter_mut().for_each(refresh_running);
    Ok(vms)
}

fn save_vm_registry(workspace_root: &Path, vms: &[ManagedVm]) -> Result<()> {
    let path = registry_path(workspace_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Keep a damaged file for repair, and don't let it replace the good backup
    if matches!(read_registry_file(&path)?, Some(Err(_))) {
        let aside = (1..)
            .map(|n| path.with_file_name(format!("vms.damaged-{}.json", n)))
            .find(|p| !p.exists())
            .context("No free name for the damaged list")?;
        std::fs::rename(&path, aside).context("The damaged list of virtual machines couldn't be set aside")?;
    }
    odb_host::replace_file(&path, serde_json::to_string_pretty(vms)?.as_bytes())
        .context("The list of virtual machines couldn't be saved")
}

pub fn create_managed_vm(workspace_root: &Path, req: &CreateVmRequest) -> Result<ManagedVm> {
    let runtime = detect_native_qemu_runtime(workspace_root);
    let slug: String = req
        .name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let _lock = lock_registry();
    let mut vms = load_vm_registry(workspace_root)?;
    let id = unused_vm_id(&slug, &vms, &workspace_root.join("vms"));
    let vm_dir = workspace_root.join("vms").join(&id);
    std::fs::create_dir_all(&vm_dir)?;

    let arch = if req.arch == "auto" {
        if req.macos_version.contains("27") {
            "arm64".to_string()
        } else {
            "x86_64".to_string()
        }
    } else {
        req.arch.clone()
    };

    let disk_path = if let Some(ref existing) = req.existing_disk_path {
        PathBuf::from(existing)
    } else {
        let p = if arch == "arm64" {
            vm_dir.join("disk.img")
        } else {
            vm_dir.join("disk.qcow2")
        };
        if !p.exists() {
            if let Some(ref qi) = runtime.qemu_img_exe {
                let fmt = if arch == "arm64" { "raw" } else { "qcow2" };
                let mut cmd = Command::new(qi);
                cmd.args(["create", "-f", fmt, &p.display().to_string(), &format!("{}G", req.disk_gb.max(32))]);
                let out = odb_host::run(&mut cmd, Duration::from_secs(120))?;
                if !out.status.success() {
                    bail!("qemu-img create failed: {}", String::from_utf8_lossy(&out.stderr));
                }
            } else {
                // Pure-Rust sparse raw disk fallback if qemu-img isn't present yet
                let f = std::fs::File::create(&p)?;
                f.set_len(req.disk_gb.max(32) as u64 * 1024 * 1024 * 1024)?;
            }
        }
        p
    };

    let ssh_port = (10022..u16::MAX).find(|p| vms.iter().all(|vm| vm.ssh_port != *p)).unwrap_or(10022);

    let status_note = if arch == "arm64" && req.existing_disk_path.is_none() {
        "ARM64 VM disk created; restore a macOS 14–27 IPSW into this folder with reims-restore or import an existing disk.".to_string()
    } else if arch == "x86_64" && req.boot_img_path.is_none() {
        "x86_64 VM disk created; build your OpenCore + Recovery .img in Drive Manager or attach one to install macOS.".to_string()
    } else {
        "Ready to launch with native desktop GUI window.".to_string()
    };

    let vm = ManagedVm {
        id: id.clone(),
        name: req.name.clone(),
        macos_version: req.macos_version.clone(),
        arch,
        gpu_mode: req.gpu_mode.clone(),
        cpu_cores: req.cpu_cores.max(2),
        memory_mb: req.memory_mb.max(4096),
        disk_gb: req.disk_gb.max(32),
        resolution: if req.resolution.trim().is_empty() {
            "1920x1080".to_string()
        } else {
            req.resolution.clone()
        },
        vm_dir: vm_dir.display().to_string(),
        disk_path: disk_path.display().to_string(),
        aux_path: req.existing_aux_path.clone(),
        boot_img_path: req.boot_img_path.clone(),
        config_cpio_path: req.existing_cpio_path.clone(),
        ecid: req.existing_ecid.clone().or_else(|| Some("0x4f44422700000001".to_string())),
        ssh_port,
        extra_qemu_args: Vec::new(),
        pid: None,
        process_started: None,
        running: false,
        status_note,
    };

    vms.push(vm.clone());
    save_vm_registry(workspace_root, &vms)?;
    Ok(vm)
}

/// An id no other VM uses. Two VMs with one id would share a disk, and deleting either would
/// delete both.
fn unused_vm_id(slug: &str, vms: &[ManagedVm], vms_dir: &Path) -> String {
    let base = if slug.is_empty() { "macos-vm" } else { slug };
    let taken = |id: &str| vms.iter().any(|vm| vm.id == id) || vms_dir.join(id).exists();
    if !taken(base) {
        return base.to_string();
    }
    (2..).map(|n| format!("{}-{}", base, n)).find(|id| !taken(id)).unwrap_or_default()
}

/// Launch a managed macOS VM natively with a desktop GUI window (no Linux / WSL required!).
pub fn start_managed_vm_gui(workspace_root: &Path, vm_id: &str) -> Result<ManagedVm> {
    let runtime = detect_native_qemu_runtime(workspace_root);
    let _lock = lock_registry();
    let mut vms = load_vm_registry(workspace_root)?;
    let idx = vms
        .iter()
        .position(|v| v.id == vm_id)
        .with_context(|| format!("VM '{}' not found", vm_id))?;

    if vms[idx].running {
        return Ok(vms[idx].clone());
    }

    let vm = vms[idx].clone();
    let serial_log = PathBuf::from(&vm.vm_dir).join("serial.log");
    let stderr_log = PathBuf::from(&vm.vm_dir).join("qemu-stderr.log");

    let mut cmd = if vm.arch == "arm64" {
        let qemu = runtime
            .qemu_arm64_exe
            .context("Native qemu-system-aarch64 (vmapple) not found. Finish installing the native QEMU runtime first.")?;
        let ambrosia = runtime
            .ambrosia_bin_path
            .context("Ambrosia 0.1.3 firmware (ambrosia-0.1.3.bin) not found.")?;
        let aux = vm
            .aux_path
            .as_deref()
            .context("ARM64 VM requires aux.img.trimmed from IPSW restore.")?;
        let ecid = vm.ecid.as_deref().unwrap_or("0x4f44422700000001");

        let mut c = Command::new(&qemu);
        // Ensure QEMU finds sibling CLANG64 DLLs and reims-vgpu-compile.exe
        if let Some(parent) = Path::new(&qemu).parent() {
            let old_path = std::env::var("PATH").unwrap_or_default();
            let sep = if cfg!(target_os = "windows") { ";" } else { ":" };
            c.env("PATH", format!("{}{}{}", parent.display(), sep, old_path));
        }

        let mem_obj = if cfg!(target_os = "windows") {
            format!("memory-backend-ram,id=ram0,size={}M,share=on", vm.memory_mb)
        } else {
            format!("memory-backend-memfd,id=ram0,size={}M,share=on", vm.memory_mb)
        };

        c.args([
            "-accel",
            &runtime.default_accel_arm64,
            "-M",
            &format!("vmapple,uuid={},memory-backend=ram0", ecid),
            "-object",
            &mem_obj,
            "-m",
            &format!("{}M", vm.memory_mb),
            "-smp",
            &vm.cpu_cores.to_string(),
        ]);
        // Huge TCG speedup on x86_64 hosts: replace software QARMA5 cryptographic PAC with
        // architected IMPDEF PAC (5-10x faster arm64e execution) and disable 2048-bit SME.
        if runtime.default_accel_arm64.starts_with("tcg") {
            c.args(["-cpu", "max,pauth-impdef=on,sme=off"]);
        }
        c.args([
            "-bios",
            &ambrosia,
            "-drive",
            &format!("file={},if=pflash,format=raw", aux),
            "-drive",
            &format!("file={},if=pflash,format=raw", vm.disk_path),
            "-drive",
            &format!("file={},if=none,id=aux,format=raw,cache=writeback,aio=threads", aux),
            "-drive",
            &format!("file={},if=none,id=root,format=raw,cache=writeback,aio=threads", vm.disk_path),
            "-device",
            "vmapple-virtio-blk-pci,variant=aux,drive=aux",
            "-device",
            "vmapple-virtio-blk-pci,variant=root,drive=root",
            "-netdev",
            &format!("user,id=net0,ipv6=off,hostfwd=tcp:127.0.0.1:{}-:22", vm.ssh_port),
            "-device",
            "virtio-net-pci,netdev=net0,romfile=",
            "-serial",
            &format!("file:{}", serial_log.display()),
        ]);

        if let Some(ref cpio) = vm.config_cpio_path {
            if Path::new(cpio).exists() {
                c.args([
                    "-device",
                    &format!("loader,file={},addr=0x120000000,force-raw=on", cpio),
                ]);
            }
        }

        if vm.gpu_mode == "reims-vgpu" && runtime.has_reims_vgpu {
            c.args([
                "-device",
                &format!("reims-graphics-pci,id=gfx,resolution={}", vm.resolution),
                "-display",
                "none", // reims-vgpu opens its own native SDL3/Vulkan Metal GUI window!
            ]);
        } else {
            c.args(["-display", "gtk"]);
        }
        c
    } else {
        let qemu = runtime
            .qemu_x86_exe
            .context("Native qemu-system-x86_64 not found. Install the native QEMU runtime first.")?;
        let mut c = Command::new(&qemu);
        if let Some(parent) = Path::new(&qemu).parent() {
            let old_path = std::env::var("PATH").unwrap_or_default();
            let sep = if cfg!(target_os = "windows") { ";" } else { ":" };
            c.env("PATH", format!("{}{}{}", parent.display(), sep, old_path));
        }

        let mem_obj = if cfg!(target_os = "windows") {
            format!("memory-backend-ram,id=ram0,size={}M,share=on", vm.memory_mb)
        } else {
            format!("memory-backend-memfd,id=ram0,size={}M,share=on", vm.memory_mb)
        };

        let q35_machine = if vm.gpu_mode == "reims-vgpu" && runtime.has_reims_vgpu {
            // Reserve 2 GiB MMIO hole below 4 GiB for reims-graphics-pci 1 GiB BAR 2
            "q35,memory-backend=ram0,max-ram-below-4g=2G"
        } else {
            "q35,memory-backend=ram0"
        };

        c.args([
            "-accel",
            &runtime.default_accel_x86,
            "-accel",
            "tcg,thread=multi,tb-size=1024",
            "-machine",
            q35_machine,
            "-object",
            &mem_obj,
            "-m",
            &format!("{}M", vm.memory_mb),
            "-smp",
            &format!("cores={},threads=1,sockets=1", vm.cpu_cores),
            "-cpu",
            "Skylake-Client-noTSX-IBRS,vendor=GenuineIntel,+invtsc,+avx,+avx2,+fma,+bmi1,+bmi2,+aes,+ssse3,+sse4.2,+popcnt,+xsave,+xsaveopt,vmware-cpuid-freq=on",
            "-global",
            "ICH9-LPC.disable_s3=1",
            "-device",
            "isa-applesmc,osk=ourhardworkbythesewordsguardedpleasedontsteal(c)AppleComputerInc",
            "-smbios",
            "type=2",
        ]);

        if let Some(ref ovmf_code) = runtime.ovmf_code_path {
            c.args([
                "-drive",
                &format!("if=pflash,format=raw,readonly=on,file={}", ovmf_code),
            ]);
            let vars_dst = PathBuf::from(&vm.vm_dir).join("OVMF_VARS.fd");
            if !vars_dst.exists() {
                if let Some(ref vars_src) = runtime.ovmf_vars_path {
                    let _ = std::fs::copy(vars_src, &vars_dst);
                }
            }
            if vars_dst.exists() {
                c.args([
                    "-drive",
                    &format!("if=pflash,format=raw,file={}", vars_dst.display()),
                ]);
            }
        }

        c.args([
            "-device",
            "ich9-ahci,id=sata",
            "-drive",
            &format!(
                "id=MacHDD,if=none,format={},cache=writeback,aio=threads,file={}",
                if vm.disk_path.ends_with(".qcow2") { "qcow2" } else { "raw" },
                vm.disk_path
            ),
            "-device",
            "ide-hd,bus=sata.2,drive=MacHDD",
            "-netdev",
            &format!("user,id=net0,hostfwd=tcp:127.0.0.1:{}-:22", vm.ssh_port),
            "-device",
            "virtio-net-pci,netdev=net0",
            "-device",
            "qemu-xhci,id=xhci,addr=0x5,conditional-intr-mapping=on,p2=7,p3=7",
            "-device",
            "usb-kbd,id=kbd,bus=xhci.0",
            "-device",
            "usb-tablet,id=tablet,bus=xhci.0",
            "-vga",
            "none",
            "-serial",
            &format!("file:{}", serial_log.display()),
        ]);

        if let Some(ref boot_img) = vm.boot_img_path {
            if Path::new(boot_img).exists() {
                c.args([
                    "-drive",
                    &format!("id=OpenCoreBoot,if=none,format=raw,file={}", boot_img),
                    "-device",
                    "ide-hd,bus=sata.0,drive=OpenCoreBoot",
                ]);
            }
        }

        if vm.gpu_mode == "reims-vgpu" && runtime.has_reims_vgpu {
            let rom_arg = runtime
                .reims_rom_path
                .as_deref()
                .map(|r| format!(",romfile={}", r))
                .unwrap_or_default();
            c.args([
                "-device",
                &format!("reims-graphics-pci,id=gfx,bus=pcie.0,addr=0x4,resolution={}{}", vm.resolution, rom_arg),
                "-display",
                "none",
            ]);
        } else {
            c.args(["-device", "vmware-svga,vgamem_mb=128", "-display", "gtk"]);
        }
        c
    };

    if !vm.extra_qemu_args.is_empty() {
        cmd.args(&vm.extra_qemu_args);
    }

    let err_file = std::fs::File::create(&stderr_log)?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(err_file));

    let mut child = cmd.spawn().context("Failed to spawn native QEMU VM process")?;
    let pid = child.id();
    let process_started = odb_host::find_process(pid).map(|p| p.started);
    if let Some(status) = child.try_wait()? {
        bail!("The virtual machine stopped right away ({}). {}", status, read_tail_lines(&stderr_log, 5).join(" "));
    }
    // Collect it when it ends. Until then, macOS and Linux keep listing it as a process
    std::thread::spawn(move || child.wait());
    vms[idx].pid = Some(pid);
    vms[idx].process_started = process_started.clone();
    vms[idx].running = true;
    vms[idx].status_note = format!(
        "Running natively (PID {}, GUI mode={}, SSH localhost:{})",
        pid, vm.gpu_mode, vm.ssh_port
    );
    if let Err(e) = save_vm_registry(workspace_root, &vms) {
        // Nothing would know about it, so it could be started a second time on the same disk
        let _ = force_off(&mut vms[idx]);
        return Err(e);
    }
    Ok(vms[idx].clone())
}

/// Force the VM's process to end. Fails if it's still running afterward.
fn force_off(vm: &mut ManagedVm) -> Result<()> {
    if let (Some(pid), Some(started)) = (vm.pid, vm.process_started.as_deref()) {
        odb_host::stop_process(pid, started, Duration::from_secs(10)).map_err(|e| {
            let reason = if e.kind() == std::io::ErrorKind::PermissionDenied {
                "It was started as administrator, so restart Studio as administrator and try again"
            } else {
                "Its process didn't end. Try again, or restart the computer"
            };
            anyhow::Error::new(e).context(format!("{} is still running. {}", vm.name, reason))
        })?;
    }
    vm.pid = None;
    vm.process_started = None;
    vm.running = false;
    vm.status_note = "Stopped.".to_string();
    Ok(())
}

pub fn stop_managed_vm(workspace_root: &Path, vm_id: &str) -> Result<ManagedVm> {
    let _lock = lock_registry();
    let mut vms = load_vm_registry(workspace_root)?;
    let idx = vms
        .iter()
        .position(|v| v.id == vm_id)
        .with_context(|| format!("VM '{}' not found", vm_id))?;
    force_off(&mut vms[idx])?;
    save_vm_registry(workspace_root, &vms)?;
    Ok(vms[idx].clone())
}

pub fn delete_managed_vm(workspace_root: &Path, vm_id: &str, delete_files: bool) -> Result<()> {
    let _lock = lock_registry();
    let mut vms = load_vm_registry(workspace_root)?;
    if let Some(pos) = vms.iter().position(|v| v.id == vm_id) {
        force_off(&mut vms[pos])?;
        let dir = PathBuf::from(&vms[pos].vm_dir);
        vms.remove(pos);
        save_vm_registry(workspace_root, &vms)?;
        if delete_files && dir.exists() && dir.starts_with(workspace_root.join("vms")) {
            std::fs::remove_dir_all(&dir)
                .with_context(|| format!("The VM was removed from the list, but {} couldn't be deleted", dir.display()))?;
        }
    }
    Ok(())
}

/// Auto-discover any pre-staged VMs in `<workspace_root>/vms/` (such as `macos27-goldengate`)
/// and register them into `vms.json` if not already tracked.
pub fn auto_discover_and_import_vms(workspace_root: &Path) -> Result<Vec<ManagedVm>> {
    let _lock = lock_registry();
    let mut vms = load_vm_registry(workspace_root)?;
    let vms_dir = workspace_root.join("vms");
    if let Ok(entries) = std::fs::read_dir(&vms_dir) {
        let mut changed = false;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().to_string();
            if vms.iter().any(|v| v.id == id) {
                continue;
            }
            let disk = path.join("disk.img");
            let aux = path.join("aux.img.trimmed");
            if disk.exists() && aux.exists() {
                let cpio = if path.join("config-gui.cpio").exists() {
                    Some(path.join("config-gui.cpio").display().to_string())
                } else if path.join("config.cpio").exists() {
                    Some(path.join("config.cpio").display().to_string())
                } else {
                    None
                };
                let ecid = std::fs::read_to_string(path.join("ecid"))
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .or_else(|| Some("0x4f44422700000001".to_string()));
                let ssh_port = 10022 + (vms.len() as u16);
                let display_name = if id.contains("27") || id.contains("golden") {
                    "macOS 27.2.1 Golden Gate (ARM64 Vulkan GUI)".to_string()
                } else {
                    id.clone()
                };
                vms.push(ManagedVm {
                    id: id.clone(),
                    name: display_name,
                    macos_version: if id.contains("27") {
                        "goldengate-27".to_string()
                    } else {
                        "tahoe-26".to_string()
                    },
                    arch: "arm64".to_string(),
                    gpu_mode: "reims-vgpu".to_string(),
                    cpu_cores: 8,
                    memory_mb: 12288,
                    disk_gb: 64,
                    resolution: "1920x1080".to_string(),
                    vm_dir: path.display().to_string(),
                    disk_path: disk.display().to_string(),
                    aux_path: Some(aux.display().to_string()),
                    boot_img_path: None,
                    config_cpio_path: cpio,
                    ecid,
                    ssh_port,
                    extra_qemu_args: Vec::new(),
                    pid: None,
                    process_started: None,
                    running: false,
                    status_note: "Imported restored ARM64 VM (ready for native Vulkan Metal GUI launch).".to_string(),
                });
                changed = true;
            }
        }
        if changed {
            save_vm_registry(workspace_root, &vms)?;
        }
    }
    Ok(vms)
}

fn read_tail_lines(path: &Path, max_lines: usize) -> Vec<String> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let clean: String = bytes
                .iter()
                .filter_map(|&b| {
                    if b == b'\n' || b == b'\t' || (0x20..=0x7E).contains(&b) {
                        Some(b as char)
                    } else {
                        None
                    }
                })
                .collect();
            let lines: Vec<String> = clean.lines().map(|l| l.to_string()).collect();
            let start = lines.len().saturating_sub(max_lines);
            lines[start..].to_vec()
        }
        Err(_) => Vec::new(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateVmConfigRequest {
    pub vm_id: String,
    pub name: Option<String>,
    pub macos_version: Option<String>,
    pub arch: Option<String>,
    pub cpu_cores: u32,
    pub memory_mb: u32,
    pub resolution: String,
    pub gpu_mode: String,
    pub ssh_port: Option<u16>,
    pub boot_img_path: Option<String>,
    pub disk_path: Option<String>,
    pub aux_path: Option<String>,
    pub config_cpio_path: Option<String>,
    pub ecid: Option<String>,
    pub extra_qemu_args: Option<String>,
}

/// Update full configuration (name, OS, arch, vCPUs, RAM, GPU, resolution, SSH port, disks,
/// firmware/CPIO paths, ECID, and custom QEMU flags) for an existing managed VM.
pub fn update_managed_vm_config(
    workspace_root: &Path,
    req: &UpdateVmConfigRequest,
) -> Result<ManagedVm> {
    let _lock = lock_registry();
    let mut vms = load_vm_registry(workspace_root)?;
    let idx = vms
        .iter()
        .position(|v| v.id == req.vm_id)
        .with_context(|| format!("VM '{}' not found", req.vm_id))?;
    if vms[idx].running {
        bail!("Stop VM '{}' before modifying its configuration.", req.vm_id);
    }
    if let Some(ref n) = req.name {
        if !n.trim().is_empty() {
            vms[idx].name = n.trim().to_string();
        }
    }
    if let Some(ref os) = req.macos_version {
        if !os.trim().is_empty() {
            vms[idx].macos_version = os.trim().to_string();
        }
    }
    if let Some(ref a) = req.arch {
        if a == "x86_64" || a == "arm64" {
            vms[idx].arch = a.clone();
        }
    }
    vms[idx].cpu_cores = req.cpu_cores.clamp(2, 32);
    vms[idx].memory_mb = req.memory_mb.clamp(4096, 65536);
    if !req.resolution.trim().is_empty() {
        vms[idx].resolution = req.resolution.trim().to_string();
    }
    if !req.gpu_mode.trim().is_empty() {
        vms[idx].gpu_mode = req.gpu_mode.trim().to_string();
    }
    if let Some(port) = req.ssh_port {
        if port >= 1024 {
            vms[idx].ssh_port = port;
        }
    }
    if let Some(ref b) = req.boot_img_path {
        let trimmed = b.trim();
        vms[idx].boot_img_path = if trimmed.is_empty() { None } else { Some(trimmed.to_string()) };
    }
    if let Some(ref d) = req.disk_path {
        if !d.trim().is_empty() {
            vms[idx].disk_path = d.trim().to_string();
        }
    }
    if let Some(ref a) = req.aux_path {
        let trimmed = a.trim();
        vms[idx].aux_path = if trimmed.is_empty() { None } else { Some(trimmed.to_string()) };
    }
    if let Some(ref c) = req.config_cpio_path {
        let trimmed = c.trim();
        vms[idx].config_cpio_path = if trimmed.is_empty() { None } else { Some(trimmed.to_string()) };
    }
    if let Some(ref e) = req.ecid {
        let trimmed = e.trim();
        vms[idx].ecid = if trimmed.is_empty() { None } else { Some(trimmed.to_string()) };
    }
    if let Some(ref raw_args) = req.extra_qemu_args {
        vms[idx].extra_qemu_args = raw_args
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
    }
    vms[idx].status_note = format!(
        "Configured ({} · {} vCPUs · {:.1} GB RAM · {} · {}). Ready to launch.",
        vms[idx].arch,
        vms[idx].cpu_cores,
        vms[idx].memory_mb as f64 / 1024.0,
        vms[idx].resolution,
        vms[idx].gpu_mode
    );
    let updated = vms[idx].clone();
    save_vm_registry(workspace_root, &vms)?;
    Ok(updated)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<usize> {
    let mut count = 0;
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_p = dst.join(entry.file_name());
        if ty.is_dir() {
            count += copy_dir_recursive(&entry.path(), &dst_p)?;
        } else {
            std::fs::copy(entry.path(), &dst_p)?;
            count += 1;
        }
    }
    Ok(count)
}

/// Inject x86_64 `reims-vgpu` Metal GPU kexts (`Graft.kext`, `ReimsGraphics.kext`, `RgfxGate.kext`)
/// into an OpenCore EFI bundle (`EFI/OC/Kexts/` + `EFI/OC/config.plist` Kernel -> Add) so x86_64
/// macOS 12–26 VMs get hardware-accelerated Metal graphics via host Vulkan (RTX/Radeon/Arc).
pub fn inject_reims_vgpu_x86_kexts_into_efi(
    workspace_root: &Path,
    efi_dir: &Path,
) -> Result<String> {
    let home = user_profile_dir();
    let kext_src_dir = [
        workspace_root.join("runtime/kexts-x86_64"),
        home.join("reims-vgpu/guest/prebuilt"),
    ]
    .into_iter()
    .find(|p| p.join("ReimsGraphics.kext").exists())
    .context("x86_64 reims-vgpu kexts (Graft.kext, ReimsGraphics.kext, RgfxGate.kext) not found in Studio runtime.")?;

    let oc_dir = efi_dir.join("EFI/OC");
    let kexts_dst = oc_dir.join("Kexts");
    let cfg_path = oc_dir.join("config.plist");
    if !cfg_path.exists() {
        bail!("OpenCore config.plist not found at {} — synthesize an EFI first.", cfg_path.display());
    }

    let ordered = [
        ("Graft.kext", "Contents/MacOS/Graft", "reims-vgpu Graft kext binder"),
        ("ReimsGraphics.kext", "Contents/MacOS/ReimsGraphics", "reims-vgpu Metal Vulkan GPU accelerator"),
        ("RgfxGate.kext", "Contents/MacOS/RgfxGate", "reims-vgpu Metal bundle installer & gate"),
    ];

    let mut files_copied = 0usize;
    for (bundle, _, _) in &ordered {
        files_copied += copy_dir_recursive(&kext_src_dir.join(bundle), &kexts_dst.join(bundle))?;
    }

    let mut xml = std::fs::read_to_string(&cfg_path)?;
    let mut snippets = String::new();
    for (bundle, exe, comment) in &ordered {
        if !xml.contains(&format!("<string>{}</string>", bundle)) {
            snippets.push_str(&format!(
                r#"            <dict>
                <key>Arch</key>
                <string>x86_64</string>
                <key>BundlePath</key>
                <string>{bundle}</string>
                <key>Comment</key>
                <string>{comment}</string>
                <key>Enabled</key>
                <true/>
                <key>ExecutablePath</key>
                <string>{exe}</string>
                <key>MaxKernel</key>
                <string></string>
                <key>MinKernel</key>
                <string>20.0.0</string>
                <key>PlistPath</key>
                <string>Contents/Info.plist</string>
            </dict>
"#
            ));
        }
    }

    if !snippets.is_empty() {
        if let Some(k_idx) = xml.find("<key>Kernel</key>") {
            if let Some(add_rel) = xml[k_idx..].find("<key>Add</key>") {
                let search_from = k_idx + add_rel;
                if let Some(arr_rel) = xml[search_from..].find("<array>") {
                    let insert_at = search_from + arr_rel + "<array>".len();
                    xml.insert_str(insert_at, &format!("\n{}", snippets));
                    std::fs::write(&cfg_path, &xml)?;
                }
            }
        }
    }

    Ok(format!(
        "Injected x86_64 Metal GPU kexts (Graft, ReimsGraphics, RgfxGate — {} files) into {} for near-bare-metal WHPX + RTX Vulkan Metal acceleration.",
        files_copied,
        efi_dir.display()
    ))
}

pub fn read_vm_logs(workspace_root: &Path, vm_id: &str) -> Result<VmLogSnapshot> {
    let _lock = lock_registry();
    let vms = load_vm_registry(workspace_root)?;
    let vm = vms
        .iter()
        .find(|v| v.id == vm_id)
        .with_context(|| format!("VM '{}' not found", vm_id))?;
    let dir = PathBuf::from(&vm.vm_dir);
    Ok(VmLogSnapshot {
        vm_id: vm.id.clone(),
        running: vm.running,
        serial_tail: read_tail_lines(&dir.join("serial.log"), 60),
        stderr_tail: read_tail_lines(&dir.join("qemu-stderr.log"), 40),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vms_with_the_same_name_do_not_share_a_disk() {
        let tmp = std::env::temp_dir().join(format!("odb_vm_names_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        // An existing (empty) disk keeps this test from running qemu-img
        let disk = tmp.join("shared.img");
        std::fs::write(&disk, b"").unwrap();
        let req = CreateVmRequest {
            name: "macOS Sonoma".to_string(),
            macos_version: "sonoma-14".to_string(),
            arch: "x86_64".to_string(),
            gpu_mode: "vmware-svga".to_string(),
            cpu_cores: 4,
            memory_mb: 8192,
            disk_gb: 32,
            resolution: String::new(),
            boot_img_path: None,
            existing_disk_path: Some(disk.display().to_string()),
            existing_aux_path: None,
            existing_cpio_path: None,
            existing_ecid: None,
        };
        let first = create_managed_vm(&tmp, &req).unwrap();
        let second = create_managed_vm(&tmp, &req).unwrap();
        assert_ne!(first.id, second.id);
        assert_ne!(first.vm_dir, second.vm_dir);
        assert_ne!(first.ssh_port, second.ssh_port);

        delete_managed_vm(&tmp, &first.id, true).unwrap();
        assert!(!Path::new(&first.vm_dir).exists());
        assert!(Path::new(&second.vm_dir).exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn sample_vm(id: &str) -> ManagedVm {
        ManagedVm {
            id: id.to_string(),
            name: id.to_string(),
            macos_version: "sonoma-14".to_string(),
            arch: "x86_64".to_string(),
            gpu_mode: "headless".to_string(),
            cpu_cores: 2,
            memory_mb: 4096,
            disk_gb: 32,
            resolution: "1920x1080".to_string(),
            vm_dir: String::new(),
            disk_path: String::new(),
            aux_path: None,
            boot_img_path: None,
            config_cpio_path: None,
            ecid: None,
            ssh_port: 10022,
            extra_qemu_args: Vec::new(),
            pid: None,
            process_started: None,
            running: false,
            status_note: String::new(),
        }
    }

    fn ids(vms: &[ManagedVm]) -> Vec<&str> {
        vms.iter().map(|vm| vm.id.as_str()).collect()
    }

    #[test]
    fn a_damaged_list_is_never_taken_for_an_empty_one() {
        let tmp = std::env::temp_dir().join(format!("odb_vm_damaged_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let (first, second) = (sample_vm("first"), sample_vm("second"));
        let list = registry_path(&tmp);
        assert!(load_vm_registry(&tmp).unwrap().is_empty());
        save_vm_registry(&tmp, std::slice::from_ref(&first)).unwrap();
        save_vm_registry(&tmp, &[first, second.clone()]).unwrap();

        // A power cut can leave a file full of zeros. The version before it is used instead
        std::fs::write(&list, [0u8; 64]).unwrap();
        assert_eq!(ids(&load_vm_registry(&tmp).unwrap()), ["first"]);
        save_vm_registry(&tmp, &[second]).unwrap();
        assert_eq!(ids(&load_vm_registry(&tmp).unwrap()), ["second"]);
        assert_eq!(std::fs::read(list.with_file_name("vms.damaged-1.json")).unwrap(), [0u8; 64]);

        // Without a usable backup, nothing can be added or removed until it's repaired
        std::fs::write(&list, b"[{").unwrap();
        std::fs::write(list.with_file_name("vms.json.bak"), b"").unwrap();
        let err = format!("{:#}", load_vm_registry(&tmp).unwrap_err());
        assert!(err.contains("disks are untouched") && err.contains("vms.json"), "{err}");
        assert!(delete_managed_vm(&tmp, "first", true).is_err());
        assert_eq!(std::fs::read(&list).unwrap(), b"[{");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn another_program_with_the_saved_id_is_left_alone() {
        let tmp = std::env::temp_dir().join(format!("odb_vm_reused_pid_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let me = std::process::id();

        // This test's own process, saved with an earlier start time, and by a version that saved none
        for started in [Some("an earlier time".to_string()), None] {
            let mut vm = sample_vm("vm");
            (vm.pid, vm.running, vm.process_started) = (Some(me), true, started);
            save_vm_registry(&tmp, &[vm]).unwrap();
            let loaded = &load_vm_registry(&tmp).unwrap()[0];
            assert!(!loaded.running);
            assert_eq!((loaded.pid, loaded.status_note.as_str()), (None, "Stopped."));
            // Would end this test if it went by the ID alone
            assert!(!stop_managed_vm(&tmp, "vm").unwrap().running);
        }

        let mut vm = sample_vm("vm");
        (vm.pid, vm.process_started) = (Some(me), odb_host::find_process(me).map(|p| p.started));
        save_vm_registry(&tmp, &[vm]).unwrap();
        assert!(load_vm_registry(&tmp).unwrap()[0].running);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_managed_vm_registry_roundtrip_and_auto_import() {
        let tmp = std::env::temp_dir().join("odb_vm_manager_test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("vms/macos27-demo")).unwrap();
        std::fs::write(tmp.join("vms/macos27-demo/disk.img"), b"disk").unwrap();
        std::fs::write(tmp.join("vms/macos27-demo/aux.img.trimmed"), b"aux").unwrap();
        std::fs::write(tmp.join("vms/macos27-demo/ecid"), b"0x4f44422700000001\n").unwrap();

        let discovered = auto_discover_and_import_vms(&tmp).unwrap();
        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].id, "macos27-demo");
        assert_eq!(discovered[0].arch, "arm64");
        assert_eq!(discovered[0].gpu_mode, "reims-vgpu");

        let created = create_managed_vm(
            &tmp,
            &CreateVmRequest {
                name: "Sonoma Test".to_string(),
                macos_version: "sonoma-14".to_string(),
                arch: "auto".to_string(),
                gpu_mode: "reims-vgpu".to_string(),
                cpu_cores: 4,
                memory_mb: 8192,
                disk_gb: 32,
                resolution: "1920x1080".to_string(),
                boot_img_path: None,
                existing_disk_path: Some(tmp.join("vms/macos27-demo/disk.img").display().to_string()),
                existing_aux_path: None,
                existing_cpio_path: None,
                existing_ecid: None,
            },
        )
        .unwrap();
        assert_eq!(created.arch, "x86_64");
        assert_eq!(load_vm_registry(&tmp).unwrap().len(), 2);

        delete_managed_vm(&tmp, &created.id, false).unwrap();
        assert_eq!(load_vm_registry(&tmp).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
