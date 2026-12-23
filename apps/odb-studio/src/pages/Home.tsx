import { HardwareTable, PlanNotes, VerdictPanel } from "../components/Plan";
import { Banner, Icon, RefreshButton, type IconName } from "../components/ui";
import { plural } from "../lib/format";
import { RELEASES } from "../lib/releases";
import { useStudio, type Page } from "../lib/studio";

const TASKS: { page: Page; icon: IconName; title: string; text: string }[] = [
  { page: "boot", icon: "boot", title: "Make a boot drive", text: "Build OpenCore and the macOS installer for this PC." },
  { page: "drives", icon: "drive", title: "Open a Mac drive", text: "Copy files off it, change its boot settings or back it up." },
  { page: "vms", icon: "vm", title: "Run macOS in a window", text: "Create and start virtual machines on this PC." },
];

export function ReleaseSelect({ id, disabled }: { id?: string; disabled?: boolean }) {
  const { release, setRelease } = useStudio();
  return (
    <select id={id} aria-label="macOS release" value={release} disabled={disabled} onChange={(e) => setRelease(e.target.value)}>
      {RELEASES.map((r) => (
        <option key={r.value} value={r.value}>
          {r.label}
        </option>
      ))}
    </select>
  );
}

export function Home() {
  const { profile, plan, scan, busy, setPage, turnOffFastStartup } = useStudio();
  return (
    <>
      <section className="panel">
        <div className="panel-head">
          <div className="inline">
            <span className="muted">Check this PC for</span>
            <ReleaseSelect />
          </div>
          <RefreshButton onClick={() => void scan()} busy={!!busy("scan")} label="Check again" />
        </div>
        <VerdictPanel />
      </section>

      {profile?.windows_fast_startup_enabled && (
        <Banner
          tone="warn"
          title="Windows Fast Startup is on"
          actions={
            <button className="btn small" onClick={turnOffFastStartup} disabled={!!busy("fast-startup")}>
              Turn off Fast Startup
            </button>
          }
        >
          <p>
            Windows then never fully shuts down, which can leave Intel Wi-Fi unusable in macOS. After turning it off, shut
            down and unplug the PC for ten seconds before starting macOS.
          </p>
        </Banner>
      )}

      <nav className="tasks" aria-label="What to do next">
        {TASKS.map((t) => (
          <button key={t.page} onClick={() => setPage(t.page)}>
            <Icon name={t.icon} size={22} />
            <strong>{t.title}</strong>
            <span>{t.text}</span>
          </button>
        ))}
      </nav>

      {profile && (
        <section className="panel">
          <h2>Hardware</h2>
          <dl className="facts">
            <div>
              <dt>Processor</dt>
              <dd>
                {profile.cpu.map((c) => `${c.name.trim()}, ${plural(c.cores, "core")}`).join("; ") || "Not detected"}
              </dd>
            </div>
            <div>
              <dt>Graphics</dt>
              <dd>{profile.gpus.map((g) => g.name).join(", ") || "Not detected"}</dd>
            </div>
            <div>
              <dt>Motherboard</dt>
              <dd>
                {profile.board.manufacturer} {profile.board.product}
              </dd>
            </div>
            <div>
              <dt>BIOS</dt>
              <dd>{profile.board.bios_version}</dd>
            </div>
            {plan && (
              <div>
                <dt>Presented to macOS as</dt>
                <dd>{plan.recommended_smbios}</dd>
              </div>
            )}
          </dl>
          {plan && <PlanNotes plan={plan} />}
          {plan && plan.hardware_compatibility.length > 0 && <HardwareTable plan={plan} />}
        </section>
      )}
    </>
  );
}
