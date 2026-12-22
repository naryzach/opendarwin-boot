import { useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Field, Lines } from "../components/ui";
import { fmtBytes, plural } from "../lib/format";
import { useStudio } from "../lib/studio";
import type { AmbrosiaSummary, KernelDelta, KextPreflight, MachOInfo, VmExport } from "../lib/types";
import { ReleaseSelect } from "./Home";

/** One research tool: a form, a button and its last result. */
function Tool<T>(props: {
  id: string;
  title: string;
  about: string;
  action: string;
  start: () => Promise<T>;
  disabled?: boolean;
  children?: ReactNode;
  result: (value: T) => ReactNode;
}) {
  const { run, busy } = useStudio();
  const [value, setValue] = useState<T | null>(null);
  const working = !!busy(`lab-${props.id}`);
  return (
    <section className="panel">
      <h2>{props.title}</h2>
      <p className="muted">{props.about}</p>
      <form
        className="form"
        onSubmit={(e) => {
          e.preventDefault();
          void run(`lab-${props.id}`, props.title, props.start).then((v) => v !== undefined && setValue(v));
        }}
      >
        {props.children}
        <button className="btn" disabled={working || props.disabled}>
          {working ? "Working…" : props.action}
        </button>
      </form>
      {value !== null && <div className="tool-result">{props.result(value)}</div>}
    </section>
  );
}

export function Lab() {
  const { release } = useStudio();
  const [machoPath, setMachoPath] = useState("");
  const [kextPath, setKextPath] = useState("");
  const [backend, setBackend] = useState("proxmox-qemu");

  return (
    <>
      <p className="muted lab-intro">
        Research tools for the driver and kernel work. None of them change a drive, and you don't need them to install macOS.
      </p>

      <Tool
        id="macho"
        title="Inspect a Mach-O file"
        about="Shows the headers of a binary, kext or kernel collection."
        action="Inspect"
        disabled={!machoPath.trim()}
        start={() => invoke<MachOInfo>("cmd_inspect_macho", { path: machoPath.trim() })}
        result={(r) => (
          <Lines
            items={[
              `${r.file_type} for ${r.cpu_type}, ${plural(r.ncmds, "load command")}`,
              r.has_code_signature ? "Signed" : "Not signed",
              r.has_chained_fixups ? "Uses chained fixups" : "No chained fixups",
              ...(r.fileset_entries.length ? [`Contains ${plural(r.fileset_entries.length, "kext")}`] : []),
            ]}
          />
        )}
      >
        <Field label="File" wide>
          {(id) => <input id={id} value={machoPath} onChange={(e) => setMachoPath(e.target.value)} />}
        </Field>
      </Tool>

      <Tool
        id="script"
        title="Export a launch script"
        about="Writes a script that starts a macOS virtual machine on another host."
        action="Export script"
        start={() =>
          invoke<VmExport>("cmd_export_vm_bundle", {
            vmName: "opendarwin-macos",
            backend,
            targetMacos: backend === "qemu-arm64-macos27" ? "goldengate-27" : release,
            cpuCores: 8,
            memoryMb: 12288,
            diskGb: 64,
            gpuBdf: null,
          })
        }
        result={(r) => (
          <>
            <p>
              Saved <code>{r.launch_script}</code>
            </p>
            <Lines items={r.next_steps} />
          </>
        )}
      >
        <Field label="For">
          {(id) => (
            <select id={id} value={backend} onChange={(e) => setBackend(e.target.value)}>
              <option value="proxmox-qemu">Proxmox with graphics card passthrough</option>
              <option value="wsl2-kvm-x86">Linux or WSL2 with KVM</option>
              <option value="qemu-arm64-macos27">ARM macOS 27</option>
            </select>
          )}
        </Field>
        {backend !== "qemu-arm64-macos27" && <Field label="macOS release">{(id) => <ReleaseSelect id={id} />}</Field>}
      </Tool>

      <Tool
        id="ambrosia"
        title="Inspect the Ambrosia firmware"
        about="Decodes the ARM boot firmware used by macOS 27 virtual machines."
        action="Inspect"
        start={() => invoke<AmbrosiaSummary>("cmd_inspect_ambrosia", { path: null })}
        result={(r) => (
          <>
            <p>
              {r.detected_version ?? "Unknown version"}, {fmtBytes(r.size_bytes)}
            </p>
            <Lines items={[...r.subsystems_detected, ...r.x86_migration_notes]} />
            <pre tabIndex={0}>{r.entry_instructions.join("\n")}</pre>
          </>
        )}
      />

      <Tool
        id="ipsw"
        title="Read the macOS 27 kernel"
        about="Downloads only the kernel part of Apple's macOS 27 image, about 24 MB."
        action="Download and read"
        start={() => invoke<{ x86_porting_summary: string[] }>("cmd_analyze_macos27", { ipswUrl: null })}
        result={(r) => <Lines items={r.x86_porting_summary} />}
      />

      <Tool
        id="diff"
        title="Compare macOS 26 and 27 kernels"
        about="Lists the kernel functions that were added or removed. Both kernels are the ARM versions, so this doesn't show that macOS 27 can run on Intel."
        action="Compare"
        start={() => invoke<KernelDelta>("cmd_x86_diff_kc", { baselinePath: null, targetPath: null })}
        result={(r) => (
          <>
            <p>
              {r.common_kernel_symbols.toLocaleString()} in both, {r.added_kernel_symbol_count.toLocaleString()} added,{" "}
              {r.removed_kernel_symbol_count.toLocaleString()} removed
            </p>
            <Lines items={r.porting_readiness_notes} />
            <Lines items={r.added_by_category.map((c) => `${c.category} (${c.count}): ${c.sample_symbols.slice(0, 5).join(", ")}`)} />
          </>
        )}
      />

      <Tool
        id="preflight"
        title="Check a graphics kext against the kernel"
        about="Reports which kernel functions the kext needs and whether they exist."
        action="Check"
        start={() => invoke<KextPreflight>("cmd_x86_preflight_kext", { kextPath: kextPath.trim() || null, kernelcachePath: null })}
        result={(r) => (
          <>
            <p>
              {r.bundle_name} ({r.selected_slice}): {r.resolved_against_kernel.toLocaleString()} of{" "}
              {r.imported_symbol_count.toLocaleString()} needed functions found
            </p>
            <Lines items={r.ambrosia_x86_notes} />
            <pre tabIndex={0}>{r.opencore_kernel_add_plist}</pre>
          </>
        )}
      >
        <Field label="Kext" wide hint="Leave empty to use ReimsGraphics.kext.">
          {(id) => <input id={id} value={kextPath} onChange={(e) => setKextPath(e.target.value)} />}
        </Field>
      </Tool>

      <Tool
        id="kit"
        title="Generate the macOS 27 Intel research kit"
        about="Writes shim source files for experiments. They don't make macOS 27 run on Intel."
        action="Generate"
        start={() => invoke<{ output_dir: string; generated_files: string[] }>("cmd_x86_generate_kit", { outputDir: null })}
        result={(r) => (
          <p>
            Wrote {plural(r.generated_files.length, "file")} to <code>{r.output_dir}</code>
          </p>
        )}
      />
    </>
  );
}
