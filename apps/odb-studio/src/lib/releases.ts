export interface Release {
  value: string;
  /** Version prefix reported by an installed copy of macOS. */
  version: string;
  label: string;
  /** Apple offers a recovery download for it. */
  recovery: boolean;
}

export const RELEASES: Release[] = [
  { value: "tahoe-26", version: "26", label: "macOS 26 Tahoe", recovery: true },
  { value: "sequoia-15", version: "15", label: "macOS 15 Sequoia", recovery: true },
  { value: "sonoma-14", version: "14", label: "macOS 14 Sonoma", recovery: true },
  { value: "ventura-13.6", version: "13", label: "macOS 13 Ventura", recovery: true },
  { value: "monterey-12.7", version: "12", label: "macOS 12 Monterey", recovery: true },
  { value: "bigsur-11", version: "11", label: "macOS 11 Big Sur", recovery: true },
  { value: "catalina-10.15", version: "10.15", label: "macOS 10.15 Catalina", recovery: true },
];

/** Runs only on Apple silicon, so it's offered for virtual machines and never for boot drives. */
export const GOLDEN_GATE: Release = {
  value: "goldengate-27",
  version: "27",
  label: "macOS 27 Golden Gate (ARM)",
  recovery: false,
};

export const VM_RELEASES: Release[] = [GOLDEN_GATE, ...RELEASES];

export function releaseLabel(value: string): string {
  return VM_RELEASES.find((r) => r.value === value)?.label ?? value;
}

/** Name suggested for a new virtual machine, for example "macOS Tahoe". */
export function vmName(value: string): string {
  return releaseLabel(value).replace(/^macOS [\d.]+ /, "macOS ").replace(" (ARM)", "");
}

/** Match a version such as "13.7.8" to the release it belongs to. */
export function releaseForVersion(version?: string | null): Release | undefined {
  if (!version) return undefined;
  return VM_RELEASES.find((r) => version === r.version || version.startsWith(`${r.version}.`));
}

export function macosName(version?: string | null, build?: string | null): string | null {
  if (!version) return null;
  const name = releaseForVersion(version)?.label.replace(/^macOS [\d.]+ ?/, "").replace(" (ARM)", "");
  return `macOS ${version}${name ? ` ${name}` : ""}${build ? ` (${build})` : ""}`;
}
