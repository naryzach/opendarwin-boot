/** Shapes returned by the Rust backend. Field names match the serde output exactly. */

export interface WorkspaceInfo {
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

export interface HardwareProfile {
  hostname: string;
  os_host: string;
  arch: string;
  cpu: { name: string; vendor: string; cores: number; logical_processors: number }[];
  board: { manufacturer: string; product: string; bios_version: string };
  gpus: { name: string; vendor_id: string; device_id: string }[];
  windows_fast_startup_enabled?: boolean | null;
}

export interface HardwareDriverItem {
  category: string;
  device_name: string;
  pci_id: string;
  status: string;
  assigned_driver: string;
  notes: string;
}

export type Verdict = "ready" | "needs_attention" | "blocked";

export interface BuildPlan {
  target_macos: string;
  recommended_smbios: string;
  boot_args: string;
  required_ssdt_patches: string[];
  required_kexts: string[];
  hardware_compatibility: HardwareDriverItem[];
  bios_checklist: string[];
  /** Things to know or do that don't change the verdict. */
  warnings_and_actions: string[];
  readiness: { verdict: Verdict; blockers: string[]; cautions: string[] };
}

export interface MissingPart {
  name: string;
  reason: string;
}

export interface SynthSummary {
  efi_root: string;
  ocvalidate_passed?: boolean | null;
  ocvalidate_output?: string | null;
  bundled_kexts: string[];
  missing: MissingPart[];
  warnings: string[];
}

export interface PartitionInfo {
  partition_number: number;
  size_bytes: number;
  filesystem_kind: string;
  drive_letter?: string | null;
  is_macos: boolean;
  is_efi: boolean;
}

export interface Drive {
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
  serial_number?: string | null;
  /** Identifies this exact drive. Empty when the system couldn't supply enough detail. */
  fingerprint: string;
}

export interface EspInstallSummary {
  device_path: string;
  backup_folder?: string | null;
  files_copied: number;
  preserved_loaders: string[];
  notes: string[];
}

export interface EspBackupInfo {
  id: string;
  created_at_epoch: number;
  device_path: string;
  drive_model: string;
  bootloader_kind: string;
  file_count: number;
  total_bytes: number;
  backup_dir: string;
  smbios_model?: string | null;
  kext_count?: number | null;
  drive_fingerprint?: string | null;
}

export interface MacBackupSummary {
  id: string;
  created_at_epoch: number;
  device_path: string;
  drive_model: string;
  mode: string;
  backup_path: string;
  files_copied: number;
  total_bytes: number;
  skipped_count: number;
  notes: string[];
}

export interface DiskSnapshotInfo {
  id: string;
  created_at_epoch: number;
  device_path: string;
  drive_model: string;
  format: string;
  disk_size_bytes: number;
  snapshot_size_bytes: number;
  macos_summary?: string | null;
  macos_version?: string | null;
  macos_build?: string | null;
  bootloader_kind?: string | null;
  snapshot_path: string;
  notes: string[];
  drive_fingerprint?: string | null;
  restorable: boolean;
}

export interface DiskRestoreSummary {
  device_path: string;
  bytes_written: number;
  elapsed_secs: number;
  verified: boolean;
  notes: string[];
}

export interface ApfsVolume {
  index: number;
  name: string;
  role: string;
  alloc_bytes: number;
  encrypted: boolean;
  detected_macos_version?: string | null;
}

export interface DirEntry {
  name: string;
  inode: number;
  kind: string;
  size_bytes?: number | null;
}

export interface DriveBrowseResult {
  filesystem_kind: string;
  path: string;
  entries: DirEntry[];
  apfs_container?: { volumes: ApfsVolume[] } | null;
  selected_volume_index?: number | null;
  note: string;
}

export interface FilePreview {
  path: string;
  size_bytes: number;
  text_preview: string;
  hex_preview: string;
  is_binary: boolean;
  truncated: boolean;
}

export interface ExportOutcome {
  path: string;
  files: number;
  bytes: number;
  skipped: string[];
  skipped_count: number;
}

export interface EspBootConfig {
  has_opencore: boolean;
  smbios_model?: string | null;
  boot_args?: string | null;
  csr_active_config_b64?: string | null;
  secure_boot_model?: string | null;
  kexts: string[];
  ssdts: string[];
  drivers: string[];
  access_note: string;
}

export interface InstallerSummary {
  target_macos: string;
  smbios: string;
  efi_dir: string;
  included_recovery: boolean;
  image_path: string;
  image_size_bytes: number;
  flashed_device?: string | null;
  verified_flash?: boolean | null;
  warnings: string[];
}

export interface VmRuntime {
  qemu_x86_exe?: string | null;
  qemu_arm64_exe?: string | null;
  qemu_img_exe?: string | null;
  has_reims_vgpu: boolean;
  ambrosia_bin_path?: string | null;
  ovmf_code_path?: string | null;
  default_accel_x86: string;
  default_accel_arm64: string;
  notes: string[];
}

export interface ManagedVm {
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
  extra_qemu_args: string[];
  pid?: number | null;
  running: boolean;
  status_note: string;
}

export interface VmLogs {
  vm_id: string;
  running: boolean;
  serial_tail: string[];
  stderr_tail: string[];
}

export interface AmbrosiaSummary {
  size_bytes: number;
  detected_version?: string | null;
  entry_instructions: string[];
  subsystems_detected: string[];
  x86_migration_notes: string[];
}

export interface KernelDelta {
  common_kernel_symbols: number;
  added_kernel_symbol_count: number;
  removed_kernel_symbol_count: number;
  added_by_category: { category: string; count: number; sample_symbols: string[] }[];
  porting_readiness_notes: string[];
}

export interface KextPreflight {
  bundle_name: string;
  selected_slice: string;
  imported_symbol_count: number;
  resolved_against_kernel: number;
  opencore_kernel_add_plist: string;
  ambrosia_x86_notes: string[];
}

export interface MachOInfo {
  file_type: string;
  cpu_type: string;
  ncmds: number;
  has_code_signature: boolean;
  has_chained_fixups: boolean;
  fileset_entries: unknown[];
}

export interface VmExport {
  output_dir: string;
  launch_script: string;
  next_steps: string[];
}
