/**
 * Made-up data for working on the interface in a normal browser (`npm run dev`).
 * Nothing here can reach a real drive, and production builds don't include it.
 *
 * Add `?case=` to the address to see other situations: blocked, empty, standard, errors, twins, blank.
 */
import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { BuildPlan, DiskSnapshotInfo, Drive, EspBackupInfo, MacBackupSummary, ManagedVm } from "../lib/types";

const scenario = new URLSearchParams(location.search).get("case") ?? "";
const GB = 1024 ** 3;
const now = Math.floor(Date.now() / 1000);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

const drives: Drive[] = [
  {
    device_path: "\\\\.\\PhysicalDrive0",
    model: "Example NVMe 980 1TB",
    bus_type: "NVMe",
    partition_style: "GPT",
    size_bytes: 931 * GB,
    is_removable_usb: false,
    is_system_disk: true,
    safe_to_flash: false,
    has_macos_partitions: false,
    has_efi_partition: true,
    serial_number: "EX4MPLE0001",
    fingerprint: "fp-system",
    partitions: [
      { partition_number: 1, size_bytes: 0.1 * GB, filesystem_kind: "EFI System Partition (FAT32)", is_macos: false, is_efi: true },
      { partition_number: 3, size_bytes: 930 * GB, filesystem_kind: "Basic Data (NTFS / FAT32 / exFAT)", drive_letter: "C", is_macos: false, is_efi: false },
    ],
  },
  {
    device_path: "\\\\.\\PhysicalDrive1",
    model: "Example SATA SSD 500GB",
    bus_type: "SATA",
    partition_style: "GPT",
    size_bytes: 465 * GB,
    is_removable_usb: false,
    is_system_disk: false,
    safe_to_flash: false,
    has_macos_partitions: true,
    has_efi_partition: true,
    serial_number: "EX4MPLE0002",
    fingerprint: "fp-mac",
    partitions: [
      { partition_number: 1, size_bytes: 0.2 * GB, filesystem_kind: "EFI System Partition (FAT32)", is_macos: false, is_efi: true },
      { partition_number: 2, size_bytes: 464 * GB, filesystem_kind: "Apple APFS", is_macos: true, is_efi: false },
    ],
  },
  {
    device_path: "\\\\.\\PhysicalDrive2",
    model: "Example USB Stick",
    bus_type: "USB",
    partition_style: "MBR",
    size_bytes: 29.8 * GB,
    is_removable_usb: true,
    is_system_disk: false,
    safe_to_flash: true,
    has_macos_partitions: false,
    has_efi_partition: false,
    serial_number: "EX4MPLE0003",
    fingerprint: "fp-usb",
    partitions: [
      { partition_number: 1, size_bytes: 20 * GB, filesystem_kind: "Basic Data (NTFS / FAT32 / exFAT)", drive_letter: "E", is_macos: false, is_efi: false },
    ],
  },
];

if (scenario === "twins") {
  drives.push({ ...drives[2], device_path: "\\\\.\\PhysicalDrive3" });
}

function plan(target: string): BuildPlan {
  const blocked = scenario === "blocked";
  return {
    target_macos: target,
    recommended_smbios: "iMac20,1",
    boot_args: "-v keepsyms=1",
    required_ssdt_patches: ["SSDT-PLUG-ALDER.aml"],
    required_kexts: ["Lilu.kext", "VirtualSMC.kext"],
    hardware_compatibility: [
      { category: "CPU", device_name: "Intel Core i7-12700", pci_id: "", status: "quirk_needed", assigned_driver: "Presented as Comet Lake", notes: "Newer than any Intel Mac." },
      { category: "GPU", device_name: "Intel UHD Graphics 770", pci_id: "8086:4680", status: "unsupported", assigned_driver: "None", notes: "macOS has no driver for 12th-generation Intel graphics." },
      { category: "GPU", device_name: "NVIDIA GeForce RTX 3060", pci_id: "10de:2504", status: "unsupported", assigned_driver: "None", notes: "Shows a basic picture without acceleration." },
      { category: "Ethernet", device_name: "Intel I219-LM", pci_id: "8086:1a1c", status: "supported", assigned_driver: "IntelMausi.kext", notes: "Works during installation." },
    ],
    bios_checklist: ["Turn Secure Boot off", "Turn CSM off", "Set SATA mode to AHCI"],
    warnings_and_actions: [
      "System Integrity Protection is off so the experimental NVIDIA driver can be installed. If you won't use that driver, turn protection on in Boot settings.",
    ],
    readiness: {
      verdict: blocked ? "blocked" : "needs_attention",
      blockers: blocked ? ["This processor doesn't have AVX2, which macOS 13 and later need."] : [],
      cautions: [
        "No graphics card here has a macOS driver. You'll get a slow, unaccelerated picture.",
        "macOS 26 has no built-in audio driver for this board, so sound won't work.",
      ],
    },
  };
}

const bootBackup: EspBackupInfo = {
  id: "esp-1", created_at_epoch: now - 86400, device_path: "\\\\.\\PhysicalDrive1", drive_model: "Example SATA SSD 500GB",
  bootloader_kind: "OpenCore", file_count: 142, total_bytes: 38 * 1024 ** 2, backup_dir: "C:\\Example\\backups\\esp-1",
  smbios_model: "iMac20,1", kext_count: 11, drive_fingerprint: "fp-mac",
};
const diskBackups: DiskSnapshotInfo[] = [
  {
    id: "disk-1", created_at_epoch: now - 5 * 86400, device_path: "\\\\.\\PhysicalDrive1", drive_model: "Example SATA SSD 500GB",
    format: "odbimg", disk_size_bytes: 465 * GB, snapshot_size_bytes: 41 * GB, macos_version: "13.7.8", macos_build: "22H730",
    snapshot_path: "C:\\Example\\backups\\disk-1.odbimg", notes: [], drive_fingerprint: "fp-mac", restorable: true,
  },
  {
    id: "disk-2", created_at_epoch: now - 9 * 86400, device_path: "\\\\.\\PhysicalDrive3", drive_model: "Example Old Drive",
    format: "odbimg", disk_size_bytes: 200 * GB, snapshot_size_bytes: 12 * GB, macos_version: "12.7.6",
    snapshot_path: "C:\\Example\\backups\\disk-2.odbimg", notes: [], drive_fingerprint: "fp-gone", restorable: false,
  },
];
const fileBackup: MacBackupSummary = {
  id: "files-1", created_at_epoch: now - 3600, device_path: "\\\\.\\PhysicalDrive1", drive_model: "Example SATA SSD 500GB",
  mode: "user_data", backup_path: "C:\\Example\\backups\\files-1", files_copied: 18231, total_bytes: 22 * GB, skipped_count: 14, notes: [],
};
let vms: ManagedVm[] = [
  {
    id: "macos-sonoma", name: "macOS Sonoma", macos_version: "sonoma-14", arch: "x86_64", gpu_mode: "vmware-svga", cpu_cores: 6,
    memory_mb: 8192, disk_gb: 64, resolution: "1920x1080", vm_dir: "C:\\Example\\vms\\macos-sonoma",
    disk_path: "C:\\Example\\vms\\macos-sonoma\\disk.qcow2", ssh_port: 10022, extra_qemu_args: [], running: false,
    status_note: "Ready to launch with native desktop GUI window.",
  },
];

async function flash(size: number) {
  for (const phase of ["writing", "verifying"]) {
    for (let i = 0; i <= 10; i++) {
      await emit("flash-progress", { phase, done: (size * i) / 10, total: size });
      await sleep(150);
    }
  }
}

type Args = Record<string, any>;

const handlers: Record<string, (args: Args) => unknown> = {
  cmd_get_workspace_info: () => ({
    workspace_dir: "C:\\Example", efi_dir: "C:\\Example\\studio_efi", cache_dir: "C:\\Example\\cache",
    recovery_dir: "C:\\Example\\studio_recovery", image_path: "C:\\Example\\studio_opendarwin.img",
    has_efi: true, has_recovery: false, has_image: false, is_elevated: scenario !== "standard",
  }),
  cmd_probe_host: async () => {
    await sleep(500);
    if (scenario === "errors") throw "Couldn't read the hardware list: access denied";
    return {
      hostname: "EXAMPLE-PC", os_host: "windows", arch: "x86_64",
      cpu: scenario === "blank" ? [] : [{ name: "Intel Core i7-12700", vendor: "GenuineIntel", cores: 12, logical_processors: 20 }],
      board: { manufacturer: "Example", product: "Q670 Board", bios_version: "1.2.3" },
      gpus: [{ name: "NVIDIA GeForce RTX 3060", vendor_id: "10de", device_id: "2504" }, { name: "Intel UHD Graphics 770", vendor_id: "8086", device_id: "4680" }],
      windows_fast_startup_enabled: true,
    };
  },
  cmd_solve_plan: async (a) => (await sleep(200), plan(a.targetMacos)),
  cmd_disable_windows_fast_startup: () => "Shut down fully before starting macOS.",
  cmd_close_question_shown: () => null,
  cmd_close_anyway: () => { throw "Not available in the browser preview"; },
  cmd_relaunch_as_admin: () => { throw "Not available in the browser preview"; },
  cmd_open_folder: () => null,
  cmd_default_export_path: (a) => `C:\\Example\\opendarwin-${a.targetMacos}.${a.format}`,
  cmd_list_drives: async () => {
    await sleep(300);
    if (scenario === "errors") throw "Windows didn't return a drive list";
    return scenario === "empty" ? [] : drives;
  },
  cmd_build_complete_installer: async (a) => {
    const step = (id: string, message: string) => emit("build-step", { id, message });
    await step("plan", "Checking"); await sleep(500);
    await step("efi", "Building"); await sleep(700);
    if (a.includeRecovery) {
      await step("recovery", "Downloading");
      for (let i = 0; i <= 10; i++) { await emit("download-progress", { done: i * 70e6, total: 700e6 }); await sleep(120); }
    }
    await step("image", "Building the image"); await sleep(600);
    if (a.flashDevicePath) {
      if (!a.expectedFingerprint) throw "This drive couldn't be identified.";
      await step("flash", "Writing"); await flash(1.2 * GB);
    }
    return {
      target_macos: a.targetMacos, smbios: "iMac20,1", efi_dir: "C:\\Example\\studio_efi", included_recovery: a.includeRecovery,
      image_path: a.outputImagePath ?? "C:\\Example\\studio_opendarwin.img", image_size_bytes: 1.2 * GB,
      flashed_device: a.flashDevicePath, verified_flash: a.flashDevicePath ? true : null,
      warnings: ["Left out NVDATuring.kext: there is no public download for it, so it has to be added by hand"],
    };
  },
  cmd_synthesize_efi: async () => (await sleep(800), {
    efi_root: "C:\\Example\\studio_efi\\EFI", ocvalidate_passed: true, bundled_kexts: ["Lilu.kext"], missing: [], warnings: [],
  }),
  cmd_inject_vm_gpu_kexts: () => null,
  cmd_list_disk_snapshots: () => (scenario === "empty" ? [] : diskBackups),
  cmd_list_esp_backups: () => (scenario === "empty" ? [] : [bootBackup]),
  cmd_list_macos_user_backups: () => (scenario === "empty" ? [] : [fileBackup]),
  cmd_backup_esp: async () => (await sleep(600), bootBackup),
  cmd_backup_macos: async () => {
    for (let i = 1; i <= 6; i++) { await emit("backup-progress", `Copied ${i * 3} GB of 18 GB`); await sleep(400); }
    return fileBackup;
  },
  cmd_restore_disk_snapshot: async (a) => (await sleep(1500), {
    device_path: a.devicePath, bytes_written: 41 * GB, elapsed_secs: 640, verified: a.verify, notes: [],
  }),
  cmd_restore_esp: async (a) => (await sleep(800), { device_path: a.devicePath, files_copied: 142, preserved_loaders: [], notes: ["Kept the Microsoft bootloader."] }),
  cmd_delete_disk_snapshot: () => 41 * GB,
  cmd_delete_esp_backup: () => 38 * 1024 ** 2,
  cmd_delete_macos_user_backup: () => 22 * GB,
  cmd_inspect_esp: async () => {
    await sleep(300);
    if (scenario === "errors") throw "The EFI partition couldn't be mounted: access denied";
    return {
      has_opencore: true, smbios_model: "iMac20,1", boot_args: "-v keepsyms=1", csr_active_config_b64: "7w8AAA==",
      secure_boot_model: "Disabled", kexts: ["Lilu.kext", "VirtualSMC.kext"], ssdts: ["SSDT-AWAC.aml"], drivers: ["OpenRuntime.efi"], access_note: "",
    };
  },
  cmd_edit_boot_config: async () => (await sleep(400), { backup_path: "EFI\\OC\\config.plist.bak", notes: [] }),
  cmd_repair_drive_efi: async (a) => (await sleep(1200), {
    device_path: a.devicePath, files_copied: 150, preserved_loaders: ["Microsoft"], notes: ["The previous bootloader (OpenCore) is saved in Backups."],
  }),
  cmd_browse_drive: async (a) => {
    await sleep(200);
    if (scenario === "errors") throw "This partition couldn't be read: access denied";
    const efi = a.partitionNumber === 1;
    const depth = a.path.split("/").filter(Boolean).length;
    const names = efi ? ["EFI"] : ["Applications", "Library", "System", "Users"];
    return {
      filesystem_kind: efi ? "FAT32" : "APFS (Macintosh HD)", path: a.path, note: "",
      selected_volume_index: efi ? null : (a.volumeIndex ?? 0),
      apfs_container: efi ? null : { volumes: [
        { index: 0, name: "Macintosh HD", role: "System", alloc_bytes: 9 * GB, encrypted: false, detected_macos_version: "13.7.8" },
        { index: 1, name: "Macintosh HD - Data", role: "Data", alloc_bytes: 80 * GB, encrypted: true },
      ] },
      entries: [
        ...(a.path === "/Library" ? Array.from({ length: 1300 }, (_, i) => ({ name: `item-${i + 1}.plist`, inode: 1000 + i, kind: "file", size_bytes: i * 900 })) : []),
        ...(depth < 4 ? names.map((name, i) => ({ name: depth ? `${name} ${depth}` : name, inode: i + 2, kind: "dir" })) : []),
        { name: "notes.txt", inode: 90, kind: "file", size_bytes: 1834 },
        { name: "a-very-long-file-name-that-has-to-be-shortened-somewhere-in-the-list.dat", inode: 91, kind: "file", size_bytes: 88 * 1024 ** 2 },
      ],
    };
  },
  cmd_read_drive_file: async (a) => (await sleep(150), {
    path: a.filePath, size_bytes: 1834, text_preview: "First line\nSecond line\n", hex_preview: "46 69 72 73 74 20 6c 69  First li", is_binary: false, truncated: false,
  }),
  cmd_export_drive_file: async () => (await sleep(300), { path: "C:\\Example\\exports\\notes.txt", files: 1, bytes: 1834, skipped: [], skipped_count: 0 }),
  cmd_export_drive_folder: async () => (await sleep(800), {
    path: "C:\\Example\\exports\\Users", files: 1200, bytes: 3 * GB, skipped: ["/Users/a/file.bin: compressed files can't be copied yet"], skipped_count: 1,
  }),
  cmd_detect_native_vm_runtime: () => ({
    qemu_x86_exe: "C:\\qemu\\qemu-system-x86_64.exe", qemu_arm64_exe: null, has_reims_vgpu: false, ovmf_code_path: "C:\\qemu\\OVMF.fd",
    default_accel_x86: "whpx", default_accel_arm64: "tcg", notes: [],
  }),
  cmd_list_managed_vms: () => (scenario === "empty" ? [] : vms),
  cmd_start_managed_vm: async (a) => { await sleep(500); vms = vms.map((v) => (v.id === a.vmId ? { ...v, running: true, pid: 4321 } : v)); },
  cmd_stop_managed_vm: async (a) => { await sleep(500); vms = vms.map((v) => (v.id === a.vmId ? { ...v, running: false, pid: null } : v)); },
  cmd_delete_managed_vm: (a) => { vms = vms.filter((v) => v.id !== a.vmId); },
  cmd_create_managed_vm: (a) => {
    const vm: ManagedVm = { ...vms[0], ...a.req, id: `vm-${Date.now()}`, running: false, ssh_port: 10023, status_note: "Build an image to install macOS." };
    vms = [...vms, vm];
    return vm;
  },
  cmd_update_vm_config: (a) => {
    vms = vms.map((v) => (v.id === a.req.vm_id ? { ...v, ...a.req, id: v.id, extra_qemu_args: a.req.extra_qemu_args.split(" ").filter(Boolean) } : v));
    return vms.find((v) => v.id === a.req.vm_id);
  },
  cmd_read_vm_logs: (a) => ({ vm_id: a.vmId, running: false, serial_tail: ["Darwin Kernel Version 23.6.0"], stderr_tail: [] }),
  cmd_inspect_macho: () => ({ file_type: "KEXT_BUNDLE", cpu_type: "x86_64", ncmds: 14, has_code_signature: true, has_chained_fixups: false, fileset_entries: [] }),
  cmd_export_vm_bundle: () => ({
    output_dir: "C:\\Example\\vm-export", launch_script: "C:\\Example\\vm-export\\create-vm.sh", next_steps: ["Copy the folder to the server.", "Run create-vm.sh as root."],
  }),
  cmd_inspect_ambrosia: () => ({
    size_bytes: 1.5 * 1024 ** 2, detected_version: "Ambrosia 0.1.3", entry_instructions: ["0x0000: mrs x0, CurrentEL", "0x0004: lsr x0, x0, #2"],
    subsystems_detected: ["Device tree", "Mach-O loader"], x86_migration_notes: ["Example note."],
  }),
  cmd_analyze_macos27: async () => (await sleep(600), { x86_porting_summary: ["Example finding one.", "Example finding two."] }),
  cmd_x86_diff_kc: async () => (await sleep(600), {
    common_kernel_symbols: 6872, added_kernel_symbol_count: 57, removed_kernel_symbol_count: 2,
    added_by_category: [{ category: "mach/vm", count: 2, sample_symbols: ["_mach_vm_protect_external", "_task_get_sanitizer_config"] }],
    porting_readiness_notes: ["Example note."],
  }),
  cmd_x86_preflight_kext: () => ({
    bundle_name: "Example.kext", selected_slice: "x86_64", imported_symbol_count: 525, resolved_against_kernel: 520,
    opencore_kernel_add_plist: "<dict>\n  <key>BundlePath</key>\n  <string>Example.kext</string>\n</dict>", ambrosia_x86_notes: ["5 functions weren't found."],
  }),
  cmd_x86_generate_kit: () => ({ output_dir: "C:\\Example\\xnu-27-x86", generated_files: ["a.c", "b.c", "c.plist"] }),
};

/** Every command the interface sent, for checking what a click would really do. */
const calls: { command: string; args: Args }[] = [];

export function install() {
  mockWindows("main");
  mockIPC(
    async (command, payload) => {
      const args = (payload ?? {}) as Args;
      calls.push({ command, args });
      const handler = handlers[command];
      if (!handler) throw `${command} isn't available in the browser preview`;
      return handler(args);
    },
    { shouldMockEvents: true },
  );
  Object.assign(window, { fakeCalls: calls, fakeEmit: emit });
}
