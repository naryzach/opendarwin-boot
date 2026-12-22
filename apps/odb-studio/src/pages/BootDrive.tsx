import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { DriveBar, DrivePicker, DriveTitle, UnidentifiedNote } from "../components/DriveView";
import { PlanNotes, VerdictPanel } from "../components/Plan";
import { Banner, ConfirmDialog, Empty, Field, Icon, Lines, RefreshButton, Toggle, type ConfirmRequest } from "../components/ui";
import { eraseTargets } from "../lib/drives";
import { fmtBytes } from "../lib/format";
import { releaseLabel } from "../lib/releases";
import { DRIVE_TASK, useStudio } from "../lib/studio";
import type { InstallerSummary, SynthSummary } from "../lib/types";
import { ReleaseSelect } from "./Home";

type Output = "usb" | "file" | "efi";

const OUTPUTS: { value: Output; title: string; text: string }[] = [
  { value: "usb", title: "USB drive", text: "Erases it and checks the result" },
  { value: "file", title: "Image file", text: "Write it later, or use it in a VM" },
  { value: "efi", title: "EFI folder only", text: "Just the bootloader files" },
];

type Result = { kind: "installer"; summary: InstallerSummary } | { kind: "efi"; summary: SynthSummary };

export function BootDrive() {
  const studio = useStudio();
  const { release, plan, drives, drivesError, refreshDrives, isAdmin, relaunchAsAdmin, run, busy } = studio;
  const [output, setOutput] = useState<Output>("usb");
  const [recovery, setRecovery] = useState(true);
  const [vmKexts, setVmKexts] = useState(false);
  const [showInternal, setShowInternal] = useState(false);
  const [target, setTarget] = useState("");
  const [format, setFormat] = useState<"img" | "iso">("img");
  const [filePath, setFilePath] = useState("");
  const [confirm, setConfirm] = useState<ConfirmRequest | null>(null);
  const [result, setResult] = useState<Result | null>(null);

  const working = !!busy(DRIVE_TASK);
  const targets = useMemo(() => eraseTargets(drives ?? [], showInternal), [drives, showInternal]);
  const drive = targets.find((d) => d.fingerprint === target);
  const os = releaseLabel(release);
  const blockers = plan?.readiness.blockers ?? [];

  useEffect(() => {
    if (output === "usb" && !drives && !drivesError) void refreshDrives();
  }, [output, drives, drivesError, refreshDrives]);

  useEffect(() => {
    let current = true;
    invoke<string>("cmd_default_export_path", { targetMacos: release, format })
      .then((p) => current && setFilePath(p))
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [release, format]);

  async function buildInstaller() {
    setResult(null);
    const label = drive && output === "usb" ? `Writing the boot drive to ${drive.model}` : "Building the image";
    const summary = await run(DRIVE_TASK, label, () =>
      invoke<InstallerSummary>("cmd_build_complete_installer", {
        targetMacos: release,
        includeRecovery: recovery,
        includeVmGpuKexts: vmKexts,
        outputImagePath: output === "file" ? filePath.trim() : null,
        flashDevicePath: output === "usb" ? drive?.device_path : null,
        expectedFingerprint: output === "usb" ? drive?.fingerprint : null,
        allowMacosDrive: output === "usb" && !!drive && !drive.safe_to_flash,
      }),
    );
    if (summary) setResult({ kind: "installer", summary });
    if (output === "usb") {
      setTarget("");
      void refreshDrives();
    }
    void studio.refreshWorkspace();
  }

  async function buildEfi() {
    setResult(null);
    const summary = await run(DRIVE_TASK, "Building the EFI folder", async () => {
      const s = await invoke<SynthSummary>("cmd_synthesize_efi", {
        targetMacos: release,
        outputDir: null,
        bundleOpencore: true,
        cacheDir: null,
      });
      if (vmKexts) await invoke("cmd_inject_vm_gpu_kexts", { efiDir: null });
      return s;
    });
    if (summary) setResult({ kind: "efi", summary });
    void studio.refreshWorkspace();
  }

  const blockedNote = blockers.length > 0 && (
    <Banner tone="error" title={`${os} won't start on this PC`}>
      <Lines items={blockers} />
    </Banner>
  );

  function start() {
    if (output === "usb" && drive) {
      setConfirm({
        title: `Erase ${drive.model.trim()}?`,
        tone: "danger",
        phrase: "ERASE",
        confirmLabel: "Erase and write",
        onConfirm: () => void buildInstaller(),
        body: (
          <>
            <p>Everything on this drive will be lost. This can't be undone.</p>
            <div className="drive-option">
              <div>
                <DriveTitle drive={drive} />
                <DriveBar drive={drive} />
              </div>
            </div>
            {!drive.safe_to_flash && (
              <Banner tone="warn" title="This isn't a USB drive">
                <p>It holds a macOS installation, which will be erased too.</p>
              </Banner>
            )}
            {blockedNote}
          </>
        ),
      });
    } else if (blockers.length > 0) {
      setConfirm({
        title: "Build it anyway?",
        confirmLabel: "Build anyway",
        onConfirm: () => void (output === "efi" ? buildEfi() : buildInstaller()),
        body: blockedNote,
      });
    } else {
      void (output === "efi" ? buildEfi() : buildInstaller());
    }
  }

  const canStart = !working && !!plan && (output === "usb" ? !!drive && isAdmin : output === "file" ? !!filePath.trim() : true);
  const action =
    output === "usb" ? (drive ? `Erase ${drive.model.trim()} and write` : "Erase and write") : output === "file" ? "Build image file" : "Build EFI folder";

  return (
    <>
      <section className="panel">
        <div className="panel-head">
          <h2>macOS release</h2>
          <ReleaseSelect />
        </div>
        <VerdictPanel compact />
      </section>

      <section className="panel">
        <h2>What to include</h2>
        <fieldset className="stack" disabled={working}>
          {output !== "efi" && (
            <Toggle
              checked={recovery}
              onChange={setRecovery}
              label="macOS installer"
              hint="Downloads about 700 MB from Apple and checks it. The rest of macOS downloads during installation."
            />
          )}
          <Toggle
            checked={vmKexts}
            onChange={setVmKexts}
            label="Virtual machine graphics drivers"
            hint="Only for an image you'll start in a virtual machine. Leave this off for a real PC."
          />
        </fieldset>
      </section>

      <section className="panel">
        <div className="panel-head">
          <h2>Where to put it</h2>
          {output === "usb" && <RefreshButton onClick={() => void refreshDrives()} busy={!!busy("drives")} />}
        </div>
        <div className="choices" role="radiogroup" aria-label="Where to put it">
          {OUTPUTS.map((o) => (
            <label key={o.value} className={output === o.value ? "chosen" : ""}>
              <input type="radio" name="output" checked={output === o.value} disabled={working} onChange={() => setOutput(o.value)} />
              <strong>{o.title}</strong>
              <span>{o.text}</span>
            </label>
          ))}
        </div>

        {output === "usb" && (
          <fieldset className="stack" disabled={working}>
            {!isAdmin && (
              <Banner
                tone="warn"
                title="Writing to a drive needs administrator rights"
                actions={
                  <button className="btn small" onClick={relaunchAsAdmin}>
                    Restart as administrator
                  </button>
                }
              />
            )}
            {drivesError && (
              <Banner tone="error" title="Drives couldn't be listed">
                <p>{drivesError}</p>
              </Banner>
            )}
            {drives && targets.length === 0 && (
              <Empty title="No USB drive found">Plug one in, then refresh.</Empty>
            )}
            {!drives && !drivesError && <Empty title="Looking for drives…" />}
            <DrivePicker drives={targets} value={target} onChange={setTarget} name="erase-target" />
            {drives && <UnidentifiedNote drives={drives} />}
            <Toggle
              checked={showInternal}
              onChange={(on) => {
                setShowInternal(on);
                setTarget("");
              }}
              label="Also show Mac drives that aren't USB"
              hint="For example, an internal SSD you want to start over on."
            />
          </fieldset>
        )}

        {output === "file" && (
          <fieldset className="form" disabled={working}>
            <Field label="File type">
              {(id) => (
                <select id={id} value={format} onChange={(e) => setFormat(e.target.value as "img" | "iso")}>
                  <option value="img">.img</option>
                  <option value="iso">.iso (same contents)</option>
                </select>
              )}
            </Field>
            <Field label="Save as" wide hint="In Rufus, choose DD mode when writing this file to a USB drive.">
              {(id) => <input id={id} value={filePath} onChange={(e) => setFilePath(e.target.value)} />}
            </Field>
          </fieldset>
        )}

        {output === "efi" && (
          <p className="muted">
            Saved to <code>{studio.workspace?.efi_dir ?? "the workspace folder"}</code>. No drive is touched.
          </p>
        )}

        <div className="panel-foot">
          <button className={`btn ${output === "usb" ? "danger" : "primary"}`} disabled={!canStart} onClick={start}>
            {working ? "Working…" : action}
          </button>
        </div>
      </section>

      {working && <BuildProgress withRecovery={recovery} withFlash={output === "usb"} efiOnly={output === "efi"} />}
      {result && <BuildResult result={result} />}
      {confirm && <ConfirmDialog request={confirm} onClose={() => setConfirm(null)} />}
    </>
  );
}

/** Bring something that has just appeared into view. */
function useReveal<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  useEffect(() => {
    ref.current?.scrollIntoView({ block: "nearest" });
  }, []);
  return ref;
}

function BuildProgress(props: { withRecovery: boolean; withFlash: boolean; efiOnly: boolean }) {
  const { buildStep, busy, status } = useStudio();
  const ref = useReveal<HTMLElement>();
  if (props.efiOnly || !buildStep) {
    return (
      <section className="panel" role="status" ref={ref}>
        <h2>{busy(DRIVE_TASK)}</h2>
        <p className="muted">{status}</p>
      </section>
    );
  }
  const steps = [
    { id: "plan", label: "Check this PC" },
    { id: "efi", label: "Build OpenCore" },
    ...(props.withRecovery ? [{ id: "recovery", label: "Download the macOS installer" }] : []),
    { id: "image", label: "Build the image" },
    ...(props.withFlash ? [{ id: "flash", label: "Write and check the drive" }] : []),
  ];
  const at = steps.findIndex((s) => s.id === buildStep);
  return (
    <section className="panel">
      <h2>{busy(DRIVE_TASK)}</h2>
      <ol className="steps">
        {steps.map((s, i) => (
          <li key={s.id} className={i < at ? "done" : i === at ? "now" : ""} aria-current={i === at ? "step" : undefined}>
            <span className="step-mark">{i < at ? <Icon name="check" size={14} /> : i + 1}</span>
            {s.label}
          </li>
        ))}
      </ol>
      {props.withFlash && <p className="muted">Keep the drive plugged in and this window open.</p>}
    </section>
  );
}

function BuildResult({ result }: { result: Result }) {
  const { plan, openFolder } = useStudio();
  const ref = useReveal<HTMLElement>();
  const efi = result.kind === "efi" ? result.summary : null;
  const installer = result.kind === "installer" ? result.summary : null;
  const problems = [
    ...(efi?.ocvalidate_passed === false ? [`OpenCore's own check found problems: ${efi.ocvalidate_output ?? ""}`] : []),
    ...(efi?.missing.map((m) => `Left out ${m.name}: ${m.reason}`) ?? []),
    ...(efi?.warnings ?? []),
    ...(installer?.warnings ?? []),
  ];
  const title = efi
    ? "The EFI folder is ready"
    : installer?.flashed_device
      ? "The boot drive is ready"
      : "The image is ready";
  return (
    <section className="panel" ref={ref}>
      <Banner
        tone={problems.length > 0 ? "warn" : "ok"}
        title={problems.length > 0 ? `${title}, but check these first` : title}
        actions={
          !installer?.flashed_device && (
            <button className="btn small" onClick={() => openFolder(efi ? "efi" : "workspace")}>
              {efi ? "Open folder" : "Open workspace"}
            </button>
          )
        }
      >
        <Lines items={problems} />
        {installer?.verified_flash && <p>Everything written was read back and matched.</p>}
        {installer && !installer.flashed_device && (
          <p>
            <code>{installer.image_path}</code> ({fmtBytes(installer.image_size_bytes)})
          </p>
        )}
      </Banner>
      {plan && plan.bios_checklist.length > 0 && (
        <>
          <h3>Before you start from it, set these in the BIOS</h3>
          <ul className="checklist">
            {plan.bios_checklist.map((b) => (
              <li key={b}>{b}</li>
            ))}
          </ul>
        </>
      )}
      <PlanNotes />
    </section>
  );
}
