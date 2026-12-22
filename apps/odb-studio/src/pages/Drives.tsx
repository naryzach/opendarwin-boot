import { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { BootSettings } from "../components/BootSettings";
import { DriveBar, DrivePicker, DriveTitle, UnidentifiedNote } from "../components/DriveView";
import { Explorer, type ExplorerTarget } from "../components/Explorer";
import {
  Banner,
  ConfirmDialog,
  Empty,
  Field,
  Modal,
  RefreshButton,
  Tag,
  Toggle,
  type ConfirmRequest,
} from "../components/ui";
import { originalDrive, restoreTargets } from "../lib/drives";
import { errorText, fmtBytes, fmtDate, plural } from "../lib/format";
import { macosName } from "../lib/releases";
import { DRIVE_TASK, useStudio } from "../lib/studio";
import type {
  DiskRestoreSummary,
  DiskSnapshotInfo,
  Drive,
  EspBackupInfo,
  EspInstallSummary,
  MacBackupSummary,
} from "../lib/types";

type Backup =
  | { kind: "disk"; at: number; data: DiskSnapshotInfo }
  | { kind: "boot"; at: number; data: EspBackupInfo }
  | { kind: "files"; at: number; data: MacBackupSummary };

const KIND_LABEL: Record<Backup["kind"], string> = {
  disk: "Whole drive",
  boot: "Bootloader",
  files: "User files",
};

export function Drives() {
  const { drives, drivesError, refreshDrives, busy, isAdmin, relaunchAsAdmin, run, notify, openFolder } = useStudio();
  const [backups, setBackups] = useState<Backup[] | null>(null);
  const [backupsError, setBackupsError] = useState<string | null>(null);
  const [explorer, setExplorer] = useState<ExplorerTarget | null>(null);
  const [settingsFor, setSettingsFor] = useState<Drive | null>(null);
  const [restoring, setRestoring] = useState<Backup | null>(null);
  const [confirm, setConfirm] = useState<ConfirmRequest | null>(null);
  const [imagePath, setImagePath] = useState("");
  const working = !!busy(DRIVE_TASK);

  const refreshBackups = useCallback(async () => {
    try {
      const [disks, boots, files] = await Promise.all([
        invoke<DiskSnapshotInfo[]>("cmd_list_disk_snapshots"),
        invoke<EspBackupInfo[]>("cmd_list_esp_backups"),
        invoke<MacBackupSummary[]>("cmd_list_macos_user_backups"),
      ]);
      const all: Backup[] = [
        ...disks.map((data) => ({ kind: "disk" as const, at: data.created_at_epoch, data })),
        ...boots.map((data) => ({ kind: "boot" as const, at: data.created_at_epoch, data })),
        ...files.map((data) => ({ kind: "files" as const, at: data.created_at_epoch, data })),
      ];
      setBackups(all.sort((a, b) => b.at - a.at));
      setBackupsError(null);
    } catch (e) {
      setBackupsError(errorText(e));
    }
  }, []);

  useEffect(() => {
    void refreshBackups();
    if (!drives && !drivesError) void refreshDrives();
    // Only when the page opens
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function backUpBootloader(drive: Drive) {
    await run(DRIVE_TASK, `Backing up the bootloader on ${drive.model}`, async () => {
      const b = await invoke<EspBackupInfo>("cmd_backup_esp", { devicePath: drive.device_path });
      notify({
        tone: "ok",
        title: "Bootloader backed up",
        details: [`${b.bootloader_kind} from ${b.drive_model}, ${plural(b.file_count, "file")}.`],
      });
    });
    void refreshBackups();
  }

  async function backUp(drive: Drive, mode: "user_data" | "smart_disk") {
    const label = mode === "user_data" ? `Copying user files from ${drive.model}` : `Copying ${drive.model}`;
    await run(DRIVE_TASK, label, async () => {
      const s = await invoke<MacBackupSummary>("cmd_backup_macos", {
        devicePath: drive.device_path,
        mode,
        destDir: null,
      });
      notify({
        tone: s.skipped_count > 0 ? "warn" : "ok",
        title:
          s.skipped_count > 0
            ? `Backup saved, but ${plural(s.skipped_count, "item")} couldn't be copied`
            : "Backup saved",
        details: [
          ...(s.skipped_count > 0 ? ["The full list is in skipped-items.txt inside the backup folder."] : []),
          `${fmtBytes(s.total_bytes)} in ${s.backup_path}`,
          ...s.notes,
        ],
        action: { label: "Open folder", run: () => openFolder("backups") },
      });
    });
    void refreshBackups();
  }

  function askDelete(b: Backup) {
    const [command, args] =
      b.kind === "disk"
        ? (["cmd_delete_disk_snapshot", { snapshotPath: b.data.snapshot_path }] as const)
        : b.kind === "boot"
          ? (["cmd_delete_esp_backup", { backupId: b.data.id }] as const)
          : (["cmd_delete_macos_user_backup", { backupId: b.data.id }] as const);
    setConfirm({
      title: "Delete this backup?",
      tone: "danger",
      confirmLabel: "Delete backup",
      body: (
        <>
          <p>
            {KIND_LABEL[b.kind]} backup of {b.data.drive_model}, saved {fmtDate(b.at)}. This can't be undone.
          </p>
        </>
      ),
      onConfirm: () =>
        void run(DRIVE_TASK, "Deleting the backup", async () => {
          const freed = await invoke<number>(command, args);
          notify({ tone: "ok", title: `Backup deleted, ${fmtBytes(freed)} freed` });
        }).then(refreshBackups),
    });
  }

  return (
    <>
      {!isAdmin && (
        <Banner
          tone="warn"
          title="Reading Mac drives needs administrator rights"
          actions={
            <button className="btn small" onClick={relaunchAsAdmin}>
              Restart as administrator
            </button>
          }
        />
      )}

      <section className="panel">
        <div className="panel-head">
          <h2>Connected drives</h2>
          <RefreshButton onClick={() => void refreshDrives()} busy={!!busy("drives")} />
        </div>
        {drivesError && (
          <Banner tone="error" title="Drives couldn't be listed">
            <p>{drivesError}</p>
          </Banner>
        )}
        {!drives && !drivesError && <Empty title="Looking for drives…" />}
        {drives?.length === 0 && <Empty title="No drives found">Connect a drive, then refresh.</Empty>}
        <ul className="rows">
          {drives?.map((d) => (
            <li key={d.device_path}>
              <DriveTitle drive={d} />
              <DriveBar drive={d} />
              {(d.has_macos_partitions || d.has_efi_partition) && (
                <div className="row-actions">
                  <button className="btn small" onClick={() => setExplorer({ kind: "drive", drive: d })} disabled={working}>
                    Browse files
                  </button>
                  {d.has_efi_partition && !d.is_system_disk && (
                    <button className="btn small" onClick={() => setSettingsFor(d)} disabled={working}>
                      Boot settings
                    </button>
                  )}
                  {d.has_efi_partition && (
                    <button className="btn small" onClick={() => void backUpBootloader(d)} disabled={working}>
                      Back up bootloader
                    </button>
                  )}
                  {d.has_macos_partitions && (
                    <>
                      <button className="btn small" onClick={() => void backUp(d, "user_data")} disabled={working}>
                        Back up user files
                      </button>
                      <button className="btn small" onClick={() => void backUp(d, "smart_disk")} disabled={working}>
                        Back up whole drive
                      </button>
                    </>
                  )}
                </div>
              )}
            </li>
          ))}
        </ul>
      </section>

      <section className="panel">
        <div className="panel-head">
          <h2>Backups</h2>
          <button className="btn small" onClick={() => openFolder("backups")}>
            Open folder
          </button>
        </div>
        {backupsError && (
          <Banner tone="error" title="Backups couldn't be listed">
            <p>{backupsError}</p>
          </Banner>
        )}
        {backups?.length === 0 && (
          <Empty title="No backups yet">
            Back up the bootloader before changing a drive's boot settings. Back up the whole drive before a macOS upgrade.
          </Empty>
        )}
        <ul className="rows">
          {backups?.map((b) => (
            <li key={`${b.kind}-${b.data.id}`} className="backup">
              <div>
                <strong>{KIND_LABEL[b.kind]}</strong> <span>{b.data.drive_model}</span>
                <p className="muted small">
                  {fmtDate(b.at)}, {backupDetails(b)}
                </p>
                {b.kind === "disk" && !b.data.restorable && <Tag tone="error">Incomplete, can't be restored</Tag>}
                {b.kind === "files" && b.data.skipped_count > 0 && (
                  <Tag tone="warn">{plural(b.data.skipped_count, "item")} not copied</Tag>
                )}
              </div>
              <div className="row-actions">
                {b.kind !== "files" && (b.kind === "boot" || b.data.restorable) && (
                  <button className="btn small" onClick={() => setRestoring(b)} disabled={working}>
                    Restore
                  </button>
                )}
                <button className="btn small quiet-danger" onClick={() => askDelete(b)} disabled={working}>
                  Delete
                </button>
              </div>
            </li>
          ))}
        </ul>
      </section>

      <section className="panel">
        <h2>Open a disk image</h2>
        <form
          className="form"
          onSubmit={(e) => {
            e.preventDefault();
            if (imagePath.trim()) setExplorer({ kind: "image", path: imagePath.trim() });
          }}
        >
          <Field label="Path to a raw .img file" wide>
            {(id) => (
              <input id={id} value={imagePath} placeholder="D:\images\macos.img" onChange={(e) => setImagePath(e.target.value)} />
            )}
          </Field>
          <button className="btn" disabled={!imagePath.trim()}>
            Browse files
          </button>
        </form>
      </section>

      {explorer && <Explorer target={explorer} onClose={() => setExplorer(null)} />}
      {settingsFor && (
        <BootSettings
          drive={settingsFor}
          onClose={() => {
            setSettingsFor(null);
            void refreshBackups();
          }}
        />
      )}
      {restoring && restoring.kind !== "files" && (
        <RestoreDialog backup={restoring} onClose={() => setRestoring(null)} onDone={refreshBackups} />
      )}
      {confirm && <ConfirmDialog request={confirm} onClose={() => setConfirm(null)} />}
    </>
  );
}

function backupDetails(b: Backup): string {
  if (b.kind === "disk") {
    const os = macosName(b.data.macos_version, b.data.macos_build) ?? b.data.macos_summary;
    return [os, `${fmtBytes(b.data.snapshot_size_bytes)} for a ${fmtBytes(b.data.disk_size_bytes)} drive`].filter(Boolean).join(", ");
  }
  if (b.kind === "boot") {
    return [b.data.bootloader_kind, b.data.smbios_model, plural(b.data.file_count, "file"), fmtBytes(b.data.total_bytes)]
      .filter(Boolean)
      .join(", ");
  }
  return `${plural(b.data.files_copied, "file")}, ${fmtBytes(b.data.total_bytes)}`;
}

/** Pick the drive to restore to. The drive the backup came from is chosen when it's connected. */
function RestoreDialog(props: {
  backup: Exclude<Backup, { kind: "files" }>;
  onClose: () => void;
  onDone: () => Promise<void>;
}) {
  const { backup } = props;
  const { drives, refreshDrives, run, notify, busy } = useStudio();
  const whole = backup.kind === "disk";
  const targets = useMemo(() => {
    const all = restoreTargets(drives ?? []);
    return backup.kind === "disk"
      ? all.filter((d) => d.size_bytes >= backup.data.disk_size_bytes)
      : all.filter((d) => d.has_efi_partition);
  }, [drives, backup]);
  const original = originalDrive(targets, backup.data.drive_fingerprint);
  const [picked, setPicked] = useState<string | null>(null);
  const [verify, setVerify] = useState(true);
  const [phrase, setPhrase] = useState("");
  const value = picked ?? original?.fingerprint ?? "";
  const drive = targets.find((d) => d.fingerprint === value);
  const ready = !!drive && !busy(DRIVE_TASK) && (!whole || phrase.trim().toUpperCase() === "RESTORE");

  // Drives may have been swapped since the list was made
  useEffect(() => void refreshDrives(), [refreshDrives]);

  async function restore() {
    if (!drive) return;
    props.onClose();
    await run(DRIVE_TASK, `Restoring ${drive.model}`, async () => {
      if (backup.kind === "disk") {
        const s = await invoke<DiskRestoreSummary>("cmd_restore_disk_snapshot", {
          devicePath: drive.device_path,
          expectedFingerprint: drive.fingerprint,
          snapshotPath: backup.data.snapshot_path,
          verify,
        });
        notify({
          tone: s.verified ? "ok" : "warn",
          title: s.verified ? `${drive.model} is restored and checked` : `${drive.model} is restored, but wasn't checked`,
          details: [`Wrote ${fmtBytes(s.bytes_written)} in ${Math.round(s.elapsed_secs / 60)} min.`, ...s.notes],
        });
      } else {
        const s = await invoke<EspInstallSummary>("cmd_restore_esp", {
          devicePath: drive.device_path,
          expectedFingerprint: drive.fingerprint,
          backupDir: backup.data.backup_dir,
        });
        notify({ tone: "ok", title: `Bootloader restored on ${drive.model}`, details: s.notes });
      }
    });
    void refreshDrives();
    void props.onDone();
  }

  return (
    <Modal
      title={whole ? "Restore a whole drive" : "Restore a bootloader"}
      tone={whole ? "danger" : undefined}
      onClose={props.onClose}
      size="wide"
      footer={
        <>
          <button className="btn" onClick={props.onClose}>
            Cancel
          </button>
          <button className={`btn ${whole ? "danger" : "primary"}`} disabled={!ready} onClick={() => void restore()}>
            {whole ? "Erase and restore" : "Restore bootloader"}
          </button>
        </>
      }
    >
      <div className="stack">
        <p>
          {whole
            ? `Replaces everything on the drive you choose with the copy from ${fmtDate(backup.at)}. Files added since then will be lost.`
            : `Replaces the bootloader with the copy from ${fmtDate(backup.at)}. macOS and your files stay as they are.`}
        </p>
        {!drives ? (
          <Empty title="Looking for drives…" />
        ) : targets.length === 0 ? (
          <Empty title="No suitable drive connected">
            {backup.kind === "disk"
              ? `It has to hold at least ${fmtBytes(backup.data.disk_size_bytes)}, and can't be this computer's system drive.`
              : "It needs an EFI partition, and can't be this computer's system drive."}
          </Empty>
        ) : (
          <DrivePicker
            name="restore-target"
            drives={targets}
            value={value}
            onChange={setPicked}
            note={(d) => d.fingerprint === original?.fingerprint && <Tag tone="ok">This backup came from this drive</Tag>}
          />
        )}
        {drives && <UnidentifiedNote drives={drives} />}
        {drive && original?.fingerprint !== drive.fingerprint && (
          <Banner tone="warn" title="This backup came from another drive">
            <p>It was made from {backup.data.drive_model}. Check that you chose the right one.</p>
          </Banner>
        )}
        {whole && (
          <>
            <Toggle
              checked={verify}
              onChange={setVerify}
              label="Read everything back and check it"
              hint="Takes about twice as long."
            />
            <Field label="Type RESTORE to continue">
              {(id) => <input id={id} autoComplete="off" value={phrase} onChange={(e) => setPhrase(e.target.value)} />}
            </Field>
          </>
        )}
      </div>
    </Modal>
  );
}
