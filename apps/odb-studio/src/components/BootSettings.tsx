import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorText, plural } from "../lib/format";
import { RELEASES, macosName, releaseForVersion, releaseLabel } from "../lib/releases";
import { DRIVE_TASK, useStudio } from "../lib/studio";
import type { Drive, DriveBrowseResult, EspBootConfig, EspInstallSummary } from "../lib/types";
import { DriveTitle } from "./DriveView";
import { Banner, ConfirmDialog, Empty, Field, Modal, Tag, Toggle, type ConfirmRequest } from "./ui";

const FIELDS = [
  { key: "boot_args", arg: "bootArgs", label: "Boot arguments", hint: "Clear this to start with none." },
  { key: "smbios_model", arg: "smbiosModel", label: "Mac model", hint: "For example iMac20,1. Changing it can sign you out of iCloud." },
  { key: "secure_boot_model", arg: "secureBootModel", label: "Secure boot model", hint: "Disabled, Default, or a model code." },
  { key: "csr_active_config_b64", arg: "csrActiveConfigB64", label: "System Integrity Protection", hint: "Base64. AAAAAA== turns it fully on." },
] as const;

type Values = Record<(typeof FIELDS)[number]["key"], string>;

function valuesOf(config: EspBootConfig): Values {
  return {
    boot_args: config.boot_args ?? "",
    smbios_model: config.smbios_model ?? "",
    secure_boot_model: config.secure_boot_model ?? "",
    csr_active_config_b64: config.csr_active_config_b64 ?? "",
  };
}

export function BootSettings({ drive, onClose }: { drive: Drive; onClose: () => void }) {
  const { run, busy, notify, profile } = useStudio();
  const [config, setConfig] = useState<EspBootConfig | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [values, setValues] = useState<Values | null>(null);
  const [installed, setInstalled] = useState<string | null>(null);
  const [target, setTarget] = useState("");
  const [fastStartup, setFastStartup] = useState(true);
  const [confirm, setConfirm] = useState<ConfirmRequest | null>(null);
  const working = !!busy(DRIVE_TASK);

  const load = useCallback(async () => {
    setError(null);
    try {
      const c = await invoke<EspBootConfig>("cmd_inspect_esp", { devicePath: drive.device_path });
      setConfig(c);
      setValues(valuesOf(c));
    } catch (e) {
      setError(errorText(e));
    }
  }, [drive.device_path]);

  useEffect(() => {
    let current = true;
    void load();
    // The installed release is the only safe default for a rebuild. Without it, the user chooses.
    const mac = drive.partitions.find((p) => p.is_macos);
    if (mac) {
      invoke<DriveBrowseResult>("cmd_browse_drive", {
        devicePath: drive.device_path,
        partitionNumber: mac.partition_number,
        volumeIndex: null,
        path: "/",
      })
        .then((r) => {
          const version = r.apfs_container?.volumes.find((v) => v.detected_macos_version)?.detected_macos_version;
          if (!current || !version) return;
          setInstalled(version);
          const release = releaseForVersion(version);
          if (release && RELEASES.includes(release)) setTarget((t) => t || release.value);
        })
        .catch(() => undefined);
    }
    return () => {
      current = false;
    };
  }, [drive, load]);

  const original = config && valuesOf(config);
  const changed = values && original ? FIELDS.filter((f) => values[f.key].trim() !== original[f.key]) : [];
  const emptied = changed.find((f) => f.key !== "boot_args" && !values?.[f.key].trim());

  function close() {
    if (changed.length === 0) return onClose();
    setConfirm({
      title: "Close without saving?",
      confirmLabel: "Discard changes",
      body: <p>You changed {changed.map((f) => f.label).join(", ")}, and that isn't on the drive yet.</p>,
      onConfirm: onClose,
    });
  }

  function askSave() {
    if (!values) return;
    setConfirm({
      title: "Save these boot settings?",
      confirmLabel: "Save settings",
      body: (
        <>
          <p>The current config.plist is copied first, next to the original.</p>
          <dl className="facts">
            {changed.map((f) => (
              <div key={f.key}>
                <dt>{f.label}</dt>
                <dd>
                  <code>{values[f.key].trim() || "(none)"}</code>
                </dd>
              </div>
            ))}
          </dl>
        </>
      ),
      onConfirm: () =>
        void run(DRIVE_TASK, "Saving boot settings", async () => {
          const args = Object.fromEntries(FIELDS.map((f) => [f.arg, changed.includes(f) ? values[f.key].trim() : null]));
          const r = await invoke<{ backup_path: string; notes: string[] }>("cmd_edit_boot_config", {
            devicePath: drive.device_path,
            expectedFingerprint: drive.fingerprint,
            ...args,
          });
          notify({ tone: "ok", title: "Boot settings saved", details: [`Previous settings: ${r.backup_path}`, ...r.notes] });
          await load();
        }),
    });
  }

  function askRebuild() {
    setConfirm({
      title: `Rebuild the bootloader for ${releaseLabel(target)}?`,
      confirmLabel: "Rebuild bootloader",
      body: (
        <>
          <p>
            Studio backs up the current one, then installs a new OpenCore made for <strong>this computer's hardware</strong>.
            Changes you made to the old one aren't carried over. Its serial number is kept if the Mac model stays the same.
          </p>
          <p>If the drive is going into a different PC, cancel and run Studio on that PC instead.</p>
        </>
      ),
      onConfirm: () =>
        void run(DRIVE_TASK, "Rebuilding the bootloader", async () => {
          const r = await invoke<EspInstallSummary>("cmd_repair_drive_efi", {
            devicePath: drive.device_path,
            expectedFingerprint: drive.fingerprint,
            targetMacos: target,
            disableFastStartup: fastStartup && !!profile?.windows_fast_startup_enabled,
          });
          notify({ tone: "ok", title: "New bootloader installed", details: r.notes });
          await load();
        }),
    });
  }

  return (
    <Modal title="Boot settings" onClose={close} size="wide">
      <DriveTitle drive={drive} />

      {drive.fingerprint === "" && (
        <Banner tone="warn" title="This drive can't be changed">
          <p>The system didn't report enough detail to identify it safely. Try another port, then refresh the drive list.</p>
        </Banner>
      )}
      {error && (
        <Banner
          tone="error"
          title="The EFI partition couldn't be read"
          actions={
            <button className="btn small" onClick={() => void load()}>
              Try again
            </button>
          }
        >
          <p>{error}</p>
        </Banner>
      )}
      {!config && !error && <Empty title="Reading the EFI partition…" />}

      {config && values && (
        <section className="modal-section">
          <h3>
            OpenCore{" "}
            <Tag tone={config.has_opencore ? "ok" : "warn"}>{config.has_opencore ? "Installed" : "Not found"}</Tag>
          </h3>
          {config.has_opencore ? (
            <>
              <p className="muted small">
                {plural(config.kexts.length, "kext")}, {plural(config.ssdts.length, "ACPI table")},{" "}
                {plural(config.drivers.length, "UEFI driver")}
              </p>
              <fieldset className="form two" disabled={working || drive.fingerprint === ""}>
                {FIELDS.map((f) => (
                  <Field key={f.key} label={f.label} hint={f.hint}>
                    {(id) => (
                      <input
                        id={id}
                        spellCheck={false}
                        value={values[f.key]}
                        onChange={(e) => setValues({ ...values, [f.key]: e.target.value })}
                      />
                    )}
                  </Field>
                ))}
              </fieldset>
              {emptied && <p className="error-text">{emptied.label} can't be empty.</p>}
              <div className="row-actions">
                <button className="btn primary" disabled={working || changed.length === 0 || !!emptied} onClick={askSave}>
                  Save settings
                </button>
                {changed.length > 0 && (
                  <button className="btn" onClick={() => setValues(original)}>
                    Undo changes
                  </button>
                )}
              </div>
            </>
          ) : (
            <p className="muted">{config.access_note}</p>
          )}
        </section>
      )}

      <section className="modal-section">
        <h3>Rebuild the bootloader</h3>
        <p className="muted">
          Use this when the drive no longer starts, or before upgrading macOS. It's built for the PC you're using now.
          {installed && ` This drive has ${macosName(installed)}.`}
        </p>
        <fieldset className="form" disabled={working || drive.fingerprint === ""}>
          <Field label="For">
            {(id) => (
              <select id={id} value={target} onChange={(e) => setTarget(e.target.value)}>
                <option value="">Choose a release</option>
                {RELEASES.map((r) => (
                  <option key={r.value} value={r.value}>
                    {r.label}
                  </option>
                ))}
              </select>
            )}
          </Field>
          <button className="btn" disabled={!target} onClick={askRebuild}>
            {working ? "Working…" : "Rebuild bootloader"}
          </button>
        </fieldset>
        {profile?.windows_fast_startup_enabled && (
          <Toggle
            checked={fastStartup}
            onChange={setFastStartup}
            label="Also turn off Windows Fast Startup on this PC"
            hint="It can leave Intel Wi-Fi unusable in macOS."
          />
        )}
      </section>
      {confirm && <ConfirmDialog request={confirm} onClose={() => setConfirm(null)} />}
    </Modal>
  );
}
