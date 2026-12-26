import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Banner, ConfirmDialog, Empty, Field, Icon, Modal, RefreshButton, Tag, type ConfirmRequest } from "../components/ui";
import { errorText, fmtBytes } from "../lib/format";
import { VM_RELEASES, releaseLabel, vmName } from "../lib/releases";
import { useStudio } from "../lib/studio";
import type { ManagedVm, VmLogs, VmRuntime } from "../lib/types";

const GPU_LABEL: Record<string, string> = {
  "reims-vgpu": "Accelerated graphics",
  "vmware-svga": "Basic graphics",
  headless: "No display",
};

const POLL_MS = 10_000;

export function Machines() {
  const { page, run, busy, notify } = useStudio();
  const [runtime, setRuntime] = useState<VmRuntime | null>(null);
  const [vms, setVms] = useState<ManagedVm[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<ManagedVm | "new" | null>(null);
  const [logs, setLogs] = useState<{ vm: ManagedVm; data: VmLogs } | null>(null);
  const [confirm, setConfirm] = useState<ConfirmRequest | null>(null);

  const [refreshing, setRefreshing] = useState(false);
  const pending = useRef(0);
  const latest = useRef(0);

  const refresh = useCallback(async () => {
    const id = ++latest.current;
    pending.current++;
    try {
      const list = await invoke<ManagedVm[]>("cmd_list_managed_vms");
      // A slow answer must not undo a newer one
      if (id !== latest.current) return;
      setVms(list);
      setError(null);
    } catch (e) {
      if (id === latest.current) setError(errorText(e));
    } finally {
      pending.current--;
    }
  }, []);

  /** Also look for QEMU again. That only changes when something is installed, so polling leaves it out. */
  const refreshAll = useCallback(async () => {
    setRefreshing(true);
    const look = invoke<VmRuntime>("cmd_detect_native_vm_runtime")
      .then(setRuntime)
      .catch((e) => setError(errorText(e)));
    await Promise.all([look, refresh()]);
    setRefreshing(false);
  }, [refresh]);

  useEffect(() => {
    if (page !== "vms") return;
    void refreshAll();
    // A VM can be closed from its own window
    const timer = setInterval(() => {
      if (!document.hidden && pending.current === 0) void refresh();
    }, POLL_MS);
    return () => clearInterval(timer);
  }, [page, refresh, refreshAll]);

  async function act(vm: ManagedVm, label: string, command: string) {
    await run(`vm-${vm.id}`, `${label} ${vm.name}`, () => invoke(command, { vmId: vm.id }));
    void refresh();
  }

  async function showLogs(vm: ManagedVm) {
    const data = await run(`vm-${vm.id}`, `Reading the log of ${vm.name}`, () =>
      invoke<VmLogs>("cmd_read_vm_logs", { vmId: vm.id }),
    );
    if (data) setLogs({ vm, data });
  }

  function askStop(vm: ManagedVm) {
    setConfirm({
      title: `Force ${vm.name} off?`,
      tone: "danger",
      confirmLabel: "Force off",
      body: (
        <p>
          This is like pulling the power cord: unsaved work is lost, and the virtual disk can be damaged. If macOS still
          responds, shut it down from its Apple menu instead.
        </p>
      ),
      onConfirm: () => void act(vm, "Turning off", "cmd_stop_managed_vm"),
    });
  }

  function askDelete(vm: ManagedVm) {
    setConfirm({
      title: `Delete ${vm.name}?`,
      tone: "danger",
      phrase: "DELETE",
      confirmLabel: "Delete VM and its disk",
      body: (
        <>
          <p>Its virtual disk and everything on it will be deleted. This can't be undone.</p>
          <p className="muted">
            <code>{vm.vm_dir}</code>
          </p>
        </>
      ),
      onConfirm: () =>
        void run(`vm-${vm.id}`, `Deleting ${vm.name}`, async () => {
          await invoke("cmd_delete_managed_vm", { vmId: vm.id, deleteFiles: true });
          notify({ tone: "ok", title: `${vm.name} is deleted` });
        }).then(refresh),
    });
  }

  const noQemu = runtime && !runtime.qemu_x86_exe && !runtime.qemu_arm64_exe;

  return (
    <>
      {error && (
        <Banner tone="error" title="Virtual machines couldn't be listed">
          <p>{error}</p>
        </Banner>
      )}
      {noQemu && (
        <Banner tone="warn" title="QEMU isn't installed">
          <p>Studio uses QEMU to run virtual machines. Install it, then refresh.</p>
        </Banner>
      )}

      <section className="panel">
        <div className="panel-head">
          <h2>Your virtual machines</h2>
          <div className="inline">
            <RefreshButton onClick={() => void refreshAll()} busy={refreshing} />
            <button className="btn primary small" onClick={() => setEditing("new")}>
              New virtual machine
            </button>
          </div>
        </div>
        {vms?.length === 0 && (
          <Empty title="No virtual machines yet">
            Build an image on the Boot drive page first. New virtual machines start from it.
          </Empty>
        )}
        {!vms && !error && <Empty title="Loading…" />}
        <ul className="rows">
          {vms?.map((vm) => {
            const doing = busy(`vm-${vm.id}`);
            return (
              <li key={vm.id}>
                <div className="vm-title">
                  <strong>{vm.name}</strong>
                  <Tag tone={vm.running ? "ok" : undefined}>{vm.running ? "Running" : "Off"}</Tag>
                </div>
                <p className="muted small">
                  {releaseLabel(vm.macos_version)}, {vm.arch}, {vm.cpu_cores} cores, {fmtBytes(vm.memory_mb * 1024 ** 2)} memory,{" "}
                  {vm.disk_gb} GB disk, {GPU_LABEL[vm.gpu_mode] ?? vm.gpu_mode}
                </p>
                <p className="muted small">
                  {vm.running ? (
                    <>
                      SSH: <code>ssh -p {vm.ssh_port} localhost</code>
                    </>
                  ) : (
                    vm.status_note
                  )}
                </p>
                <div className="row-actions">
                  {vm.running ? (
                    <button className="btn small" disabled={!!doing} onClick={() => askStop(vm)}>
                      Force off
                    </button>
                  ) : (
                    <button className="btn small primary" disabled={!!doing} onClick={() => void act(vm, "Starting", "cmd_start_managed_vm")}>
                      Start
                    </button>
                  )}
                  <button className="btn small" disabled={!!doing || vm.running} onClick={() => setEditing(vm)}>
                    Settings
                  </button>
                  <button className="btn small" disabled={!!doing} onClick={() => void showLogs(vm)}>
                    Show log
                  </button>
                  <button className="btn small quiet-danger" disabled={!!doing || vm.running} onClick={() => askDelete(vm)}>
                    Delete
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      </section>

      {runtime && (
        <section className="panel">
          <h2>What this PC can run</h2>
          <ul className="abilities">
            <Ability ok={!!runtime.qemu_x86_exe}>Intel macOS, using {runtime.default_accel_x86}</Ability>
            <Ability ok={!!runtime.qemu_arm64_exe && !!runtime.ambrosia_bin_path}>
              ARM macOS, using {runtime.default_accel_arm64}
              {runtime.default_accel_arm64 === "tcg" && " (emulated, so slow)"}
            </Ability>
            <Ability ok={runtime.has_reims_vgpu}>Accelerated graphics (reims-vgpu)</Ability>
            <Ability ok={!!runtime.ovmf_code_path}>UEFI firmware (OVMF)</Ability>
          </ul>
          {runtime.notes.map((n) => (
            <p key={n} className="muted small">
              {n}
            </p>
          ))}
        </section>
      )}

      {editing && (
        <VmDialog
          vm={editing === "new" ? null : editing}
          others={vms?.filter((v) => editing === "new" || v.id !== editing.id) ?? []}
          hasGpu={runtime?.has_reims_vgpu ?? false}
          onClose={() => setEditing(null)}
          onSaved={refresh}
        />
      )}
      {logs && (
        <Modal title={`Log of ${logs.vm.name}`} onClose={() => setLogs(null)} size="wide">
          <h3>QEMU errors</h3>
          <pre tabIndex={0}>{logs.data.stderr_tail.join("\n") || "None"}</pre>
          <h3>Guest console</h3>
          <pre tabIndex={0}>{logs.data.serial_tail.join("\n") || "Nothing yet"}</pre>
        </Modal>
      )}
      {confirm && <ConfirmDialog request={confirm} onClose={() => setConfirm(null)} />}
    </>
  );
}

function Ability({ ok, children }: { ok: boolean; children: React.ReactNode }) {
  return (
    <li className={ok ? "ok" : "missing"}>
      <Icon name={ok ? "check" : "close"} size={16} />
      <span>
        {children}
        {!ok && <small> not found</small>}
      </span>
    </li>
  );
}

const RESOLUTIONS = ["1280x800", "1920x1080", "2560x1440", "3840x2160"];

/** One form for both creating and changing a VM, so the two can't drift apart. */
function VmDialog(props: {
  vm: ManagedVm | null;
  others: ManagedVm[];
  hasGpu: boolean;
  onClose: () => void;
  onSaved: () => Promise<void>;
}) {
  const { vm } = props;
  const { run, busy, notify } = useStudio();
  const [form, setForm] = useState({
    name: vm?.name ?? vmName("tahoe-26"),
    macos_version: vm?.macos_version ?? "tahoe-26",
    arch: vm?.arch ?? "auto",
    gpu_mode: vm?.gpu_mode ?? (props.hasGpu ? "reims-vgpu" : "vmware-svga"),
    cpu_cores: String(vm?.cpu_cores ?? Math.max(2, Math.min(8, Math.floor((navigator.hardwareConcurrency || 8) / 2)))),
    memory_gb: String((vm?.memory_mb ?? 8192) / 1024),
    disk_gb: String(vm?.disk_gb ?? 64),
    resolution: vm?.resolution ?? "1920x1080",
    boot_img_path: vm?.boot_img_path ?? "",
    ssh_port: String(vm?.ssh_port ?? 10022),
    disk_path: vm?.disk_path ?? "",
    aux_path: vm?.aux_path ?? "",
    config_cpio_path: vm?.config_cpio_path ?? "",
    ecid: vm?.ecid ?? "",
    extra_qemu_args: (vm?.extra_qemu_args ?? []).join(" "),
  });
  type Key = keyof typeof form;
  const set = (key: Key) => (e: { target: { value: string } }) => setForm((f) => ({ ...f, [key]: e.target.value }));
  const text = (key: Key, label: string, hint?: string, wide = true) => (
    <Field label={label} hint={hint} wide={wide}>
      {(id) => <input id={id} spellCheck={false} value={form[key]} onChange={set(key)} />}
    </Field>
  );
  const number = (key: Key, label: string, min: number, max: number, step: number | "any" = 1) => (
    <Field label={label} hint={`${min} to ${max}`}>
      {(id) => <input id={id} type="number" required min={min} max={max} step={step} value={form[key]} onChange={set(key)} />}
    </Field>
  );
  const portUser = vm && props.others.find((other) => other.ssh_port === Number(form.ssh_port));

  async function save() {
    const shared = {
      name: form.name.trim(),
      macos_version: form.macos_version,
      arch: form.arch,
      gpu_mode: form.gpu_mode,
      cpu_cores: Number(form.cpu_cores),
      memory_mb: Math.round(Number(form.memory_gb) * 1024),
      resolution: form.resolution,
    };
    const saved = await run("vm-save", vm ? "Saving settings" : "Creating the virtual machine", () =>
      vm
        ? invoke<ManagedVm>("cmd_update_vm_config", {
            req: {
              ...shared,
              vm_id: vm.id,
              ssh_port: Number(form.ssh_port),
              boot_img_path: form.boot_img_path,
              disk_path: form.disk_path,
              aux_path: form.aux_path,
              config_cpio_path: form.config_cpio_path,
              ecid: form.ecid,
              extra_qemu_args: form.extra_qemu_args,
            },
          })
        : invoke<ManagedVm>("cmd_create_managed_vm", {
            req: {
              ...shared,
              disk_gb: Number(form.disk_gb),
              boot_img_path: form.boot_img_path.trim() || null,
              existing_disk_path: null,
              existing_aux_path: null,
              existing_cpio_path: null,
              existing_ecid: null,
            },
          }),
    );
    if (!saved) return;
    props.onClose();
    notify({ tone: "ok", title: vm ? "Settings saved" : `${saved.name} is ready`, details: vm ? [] : [saved.status_note] });
    void props.onSaved();
  }

  return (
    <Modal title={vm ? `Settings for ${vm.name}` : "New virtual machine"} onClose={props.onClose} size="wide">
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <div className="form two">
          <Field label="Name">
            {(id) => <input id={id} required value={form.name} onChange={set("name")} />}
          </Field>
          <Field label="macOS release">
            {(id) => (
              <select
                id={id}
                value={form.macos_version}
                onChange={(e) => {
                  const next = e.target.value;
                  // The suggested name follows the release until the user types their own
                  setForm((f) => ({
                    ...f,
                    macos_version: next,
                    name: !vm && f.name === vmName(f.macos_version) ? vmName(next) : f.name,
                  }));
                }}
              >
                {VM_RELEASES.map((r) => (
                  <option key={r.value} value={r.value}>
                    {r.label}
                  </option>
                ))}
              </select>
            )}
          </Field>
          <Field label="Processor type">
            {(id) => (
              <select id={id} value={form.arch} onChange={set("arch")}>
                {!vm && <option value="auto">Automatic for this release</option>}
                <option value="x86_64">Intel (x86_64)</option>
                <option value="arm64">Apple silicon (arm64)</option>
              </select>
            )}
          </Field>
          <Field
            label="Graphics"
            hint={
              form.gpu_mode === "reims-vgpu" && !props.hasGpu
                ? "Accelerated graphics isn't installed, so the basic display is used."
                : undefined
            }
          >
            {(id) => (
              <select id={id} value={form.gpu_mode} onChange={set("gpu_mode")}>
                <option value="reims-vgpu">Accelerated (reims-vgpu)</option>
                <option value="vmware-svga">Basic display</option>
                {!["reims-vgpu", "vmware-svga"].includes(form.gpu_mode) && (
                  <option value={form.gpu_mode}>{GPU_LABEL[form.gpu_mode] ?? form.gpu_mode}</option>
                )}
              </select>
            )}
          </Field>
          {number("cpu_cores", "Processor cores", 2, 32)}
          {number("memory_gb", "Memory (GB)", 4, 64, "any")}
          {!vm && number("disk_gb", "Disk (GB)", 32, 4096)}
          <Field label="Screen size">
            {(id) => (
              <select id={id} value={form.resolution} onChange={set("resolution")}>
                {[...new Set([...RESOLUTIONS, form.resolution])].map((r) => (
                  <option key={r} value={r}>
                    {r.replace("x", " × ")}
                  </option>
                ))}
              </select>
            )}
          </Field>
          {vm && number("ssh_port", "SSH port on this PC", 1024, 65535)}
          {text("boot_img_path", "Boot image", vm ? "Clear this to start from the virtual disk." : "Leave empty to use the last image you built.")}
        </div>
        {vm && (
          <details>
            <summary>File paths and QEMU options</summary>
            <div className="form two">
              {text("disk_path", "Virtual disk")}
              {form.arch === "arm64" && (
                <>
                  {text("aux_path", "Auxiliary disk")}
                  {text("config_cpio_path", "Ambrosia configuration (.cpio)")}
                  {text("ecid", "ECID", undefined, false)}
                </>
              )}
              {text("extra_qemu_args", "Extra QEMU options", "Separated by spaces.")}
            </div>
          </details>
        )}
        {portUser && (
          <p className="error-text" role="alert">
            {portUser.name} already uses SSH port {portUser.ssh_port}. Choose another, or the two can't run together.
          </p>
        )}
        <div className="modal-actions">
          <button type="button" className="btn" onClick={props.onClose}>
            Cancel
          </button>
          <button className="btn primary" disabled={!!busy("vm-save") || !!portUser}>
            {vm ? "Save settings" : "Create"}
          </button>
        </div>
      </form>
    </Modal>
  );
}
