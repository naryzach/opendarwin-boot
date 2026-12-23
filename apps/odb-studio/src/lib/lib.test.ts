import assert from "node:assert/strict";
import { test } from "node:test";
import { driveSegments, eraseChoices, originalDrive, restoreChoices } from "./drives.ts";
import { fmtBytes, fmtDuration, joinPath, secondsLeft } from "./format.ts";
import { RELEASES, macosName, releaseForVersion, vmName } from "./releases.ts";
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
  assert.deepEqual(eraseChoices(all, false).usable, [usb]);
  assert.deepEqual(eraseChoices(all, false).unidentified, [unidentified]);
  assert.deepEqual(eraseChoices(all, true).usable, [internalMac, usb]);
  assert.deepEqual(restoreChoices(all, () => true).usable, [internalMac, internalData, usb]);
  assert.deepEqual(restoreChoices(all, (d) => d.has_macos_partitions).usable, [internalMac]);
});

test("drives that look the same are never offered", () => {
  const first = drive({ fingerprint: "twin", device_path: "\\\\.\\PhysicalDrive2" });
  const second = drive({ fingerprint: "twin", device_path: "\\\\.\\PhysicalDrive3" });
  const other = drive({ fingerprint: "other" });
  assert.deepEqual(eraseChoices([first, second, other], false), { usable: [other], lookalikes: [first, second], unidentified: [] });
  assert.deepEqual(restoreChoices([first, second], () => true).usable, []);
  // A twin counts even when it couldn't be chosen itself
  const hidden = drive({ fingerprint: "twin", safe_to_flash: false });
  assert.deepEqual(eraseChoices([first, hidden], false).usable, []);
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
  assert.equal(vmName("tahoe-26"), "macOS Tahoe");
  assert.equal(vmName("catalina-10.15"), "macOS Catalina");
  assert.equal(vmName("goldengate-27"), "macOS Golden Gate");
  assert.ok(!RELEASES.some((r) => r.value === "goldengate-27"), "macOS 27 can't start on a PC");
});

test("the time left is estimated only once there's enough to go on", () => {
  assert.equal(secondsLeft(100, 1000, 2), null, "too early");
  assert.equal(secondsLeft(0, 1000, 60), null, "nothing done");
  assert.equal(secondsLeft(500, 0, 60), null, "unknown size");
  assert.equal(secondsLeft(250, 1000, 10), 30);
  assert.equal(secondsLeft(1000, 1000, 10), 0);
  assert.equal(fmtDuration(42), "42 s");
  assert.equal(fmtDuration(59.7), "1 min");
  assert.equal(fmtDuration(150), "3 min");
  assert.equal(fmtDuration(3600), "1 h");
  assert.equal(fmtDuration(4500), "1 h 15 min");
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
