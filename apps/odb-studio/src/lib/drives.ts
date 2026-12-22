import type { Drive } from "./types.ts";

/** Drives that may be erased: USB drives, plus non-USB Mac drives when the user asks to see them. */
export function eraseTargets(drives: Drive[], includeInternalMac: boolean): Drive[] {
  return drives.filter(
    (d) => !d.is_system_disk && d.fingerprint !== "" && (d.safe_to_flash || (includeInternalMac && d.has_macos_partitions)),
  );
}

/** Drives a backup could be written to. */
export function restoreTargets(drives: Drive[]): Drive[] {
  return drives.filter((d) => !d.is_system_disk && d.fingerprint !== "");
}

/**
 * The drive a backup was made from, if it's connected. Matches the drive itself and never the
 * device path, because Windows hands the same path to whichever drive is plugged in next.
 */
export function originalDrive(drives: Drive[], fingerprint?: string | null): Drive | undefined {
  if (!fingerprint) return undefined;
  const matches = drives.filter((d) => d.fingerprint === fingerprint);
  return matches.length === 1 ? matches[0] : undefined;
}

export type PartitionKind = "efi" | "mac" | "other";

export interface Segment {
  key: string;
  kind: PartitionKind | "free";
  label: string;
  bytes: number;
  /** Width in percent. Every partition gets enough to be visible, so small ones are exaggerated. */
  width: number;
}

const MIN_WIDTH = 3;

/** Lay a drive's partitions out as a bar. */
export function driveSegments(drive: Drive): Segment[] {
  const parts = drive.partitions.map((p) => ({
    key: `p${p.partition_number}`,
    kind: (p.is_efi ? "efi" : p.is_macos ? "mac" : "other") as Segment["kind"],
    label: p.drive_letter ? `${p.drive_letter}: ${shortKind(p.filesystem_kind)}` : shortKind(p.filesystem_kind),
    bytes: p.size_bytes,
  }));
  const used = parts.reduce((sum, p) => sum + p.bytes, 0);
  const free = drive.size_bytes - used;
  if (free > drive.size_bytes * 0.01) {
    parts.push({ key: "free", kind: "free", label: "Unused", bytes: free });
  }
  const total = parts.reduce((sum, p) => sum + p.bytes, 0);
  if (total <= 0) return [];
  const raw = parts.map((p) => Math.max(MIN_WIDTH, (p.bytes / total) * 100));
  const scale = 100 / raw.reduce((a, b) => a + b, 0);
  return parts.map((p, i) => ({ ...p, width: raw[i] * scale }));
}

function shortKind(kind: string): string {
  if (/^EFI/i.test(kind)) return "EFI";
  if (/APFS/i.test(kind)) return "APFS";
  return kind.replace(/\s*\(.*\)$/, "") || "Unknown";
}
