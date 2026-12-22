import assert from "node:assert/strict";
import { test } from "node:test";
import { driveSegments, eraseTargets, originalDrive, restoreTargets } from "./drives.ts";
import { fmtBytes, joinPath } from "./format.ts";
import { RELEASES, macosName, releaseForVersion } from "./releases.ts";
import type { Drive } from "./types.ts";

const GB = 1024 ** 3;

function drive(over: Partial<Drive>): Drive {
  return {
    device_path: "\\\\.\\PhysicalDrive2",
    model: "Stick",
    bus_type: "USB",
    partition_style: "GPT",
    size_bytes: 32 * GB,
    is_removable_usb: true,
    is_system_disk: false,
    safe_to_flash: true,
    has_macos_partitions: false,
    has_efi_partition: false,
    partitions: [],
    fingerprint: "a",
    ...over,
  };
}

test("only identified, non-system drives can be erased", () => {
  const usb = drive({});
  const system = drive({ is_system_disk: true, fingerprint: "sys" });
  const unidentified = drive({ fingerprint: "" });
  const internalMac = drive({ safe_to_flash: false, has_macos_partitions: true, fingerprint: "mac" });
  const internalData = drive({ safe_to_flash: false, fingerprint: "data" });
  const all = [system, unidentified, internalMac, internalData, usb];
  assert.deepEqual(eraseTargets(all, false), [usb]);
  assert.deepEqual(eraseTargets(all, true), [internalMac, usb]);
  assert.deepEqual(restoreTargets(all), [internalMac, internalData, usb]);
});

test("a backup is matched to its drive and not to its device path", () => {
  const swapped = drive({ fingerprint: "new", device_path: "\\\\.\\PhysicalDrive2" });
  const moved = drive({ fingerprint: "old", device_path: "\\\\.\\PhysicalDrive5" });
  assert.equal(originalDrive([swapped, moved], "old"), moved);
  assert.equal(originalDrive([swapped], "old"), undefined);
  assert.equal(originalDrive([drive({ fingerprint: "" })], ""), undefined);
  assert.equal(originalDrive([swapped], null), undefined);
  assert.equal(originalDrive([moved, { ...moved }], "old"), undefined, "two matches are no match");
});

test("the drive bar fills its width and keeps small partitions visible", () => {
  const part = (n: number, size: number, efi: boolean) => ({
    partition_number: n,
    size_bytes: size,
    filesystem_kind: efi ? "EFI System Partition (FAT32)" : "Apple APFS",
    is_macos: !efi,
    is_efi: efi,
  });
  const segments = driveSegments(drive({ size_bytes: 500 * GB, partitions: [part(1, 0.2 * GB, true), part(2, 300 * GB, false)] }));
  assert.deepEqual(segments.map((s) => s.kind), ["efi", "mac", "free"]);
  assert.ok(Math.abs(segments.reduce((sum, s) => sum + s.width, 0) - 100) < 0.001);
  assert.ok(segments[0].width > 2);
  assert.deepEqual(driveSegments(drive({ size_bytes: 0 })), []);
});

test("installed versions map to the right release", () => {
  assert.equal(releaseForVersion("13.7.8")?.value, "ventura-13.6");
  assert.equal(releaseForVersion("10.15.7")?.value, "catalina-10.15");
  assert.equal(releaseForVersion("26")?.value, "tahoe-26");
  assert.equal(releaseForVersion("10.14.6"), undefined);
  assert.equal(releaseForVersion("1"), undefined);
  assert.equal(releaseForVersion(null), undefined);
  assert.equal(macosName("13.7.8", "22H730"), "macOS 13.7.8 Ventura (22H730)");
  assert.equal(macosName("10.15.7"), "macOS 10.15.7 Catalina");
  assert.ok(!RELEASES.some((r) => r.value === "goldengate-27"), "macOS 27 can't start on a PC");
});

test("sizes and paths are readable", () => {
  assert.equal(fmtBytes(0), "0 B");
  assert.equal(fmtBytes(1536), "1.5 KB");
  assert.equal(fmtBytes(465 * GB), "465 GB");
  assert.equal(fmtBytes(2 * 1024 * GB), "2.0 TB");
  assert.equal(fmtBytes(null), "–");
  assert.equal(joinPath("/", "Users"), "/Users");
  assert.equal(joinPath("/Users", "a"), "/Users/a");
});
