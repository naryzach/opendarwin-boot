import type { Drive } from "./types.ts";

export interface DriveChoices {
  usable: Drive[];
  /** Same model, size and serial number as another connected drive, so a write could hit either one. */
  lookalikes: Drive[];
  /** The system didn't report enough to recognize them again. */
  unidentified: Drive[];
}

/** Keep only drives that can be told apart. The check before a write compares fingerprints, so it can't separate twins. */
function choices(candidates: Drive[], connected: Drive[]): DriveChoices {
  const twin = (d: Drive) => connected.some((other) => other !== d && other.fingerprint === d.fingerprint);
  const named = candidates.filter((d) => d.fingerprint !== "");
  return {
    usable: named.filter((d) => !twin(d)),
    lookalikes: named.filter(twin),
    unidentified: candidates.filter((d) => d.fingerprint === ""),
  };
}

/** Drives that may be erased: USB drives, plus non-USB Mac drives when the user asks to see them. */
export function eraseChoices(drives: Drive[], includeInternalMac: boolean): DriveChoices {
  const allowed = drives.filter(
    (d) => !d.is_system_disk && (d.safe_to_flash || (includeInternalMac && d.has_macos_partitions)),
  );
  return choices(allowed, drives);
}

/** Drives a backup could be written to. */
export function restoreChoices(drives: Drive[], fits: (drive: Drive) => boolean): DriveChoices {
  return choices(drives.filter((d) => !d.is_system_disk && fits(d)), drives);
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
