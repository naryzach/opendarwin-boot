import { releaseLabel } from "../lib/releases";
import { useStudio } from "../lib/studio";
import type { BuildPlan, Verdict } from "../lib/types";
import { Banner, Icon, Tag } from "./ui";

const VERDICTS: Record<Verdict, { icon: "check" | "warn" | "stop"; heading: (os: string) => string; text: string }> = {
  ready: {
    icon: "check",
    heading: (os) => `${os} should run on this PC`,
    text: "Every part that matters has a driver.",
  },
  needs_attention: {
    icon: "warn",
    heading: (os) => `${os} should start, with limits`,
    text: "Some hardware won't work, or needs a step from you.",
  },
  blocked: {
    icon: "stop",
    heading: (os) => `${os} won't start on this PC`,
    text: "Studio can't build a working boot drive for this combination.",
  },
};

/** The answer to "will this work?", with every reason behind it. */
export function VerdictPanel({ compact }: { compact?: boolean }) {
  const { plan, scanError, scan, busy, release, setPage } = useStudio();
  if (scanError) {
    return (
      <Banner
        tone="error"
        title="This computer couldn't be checked"
        actions={
          <button className="btn small" onClick={() => void scan()}>
            Try again
          </button>
        }
      >
        <p>{scanError}</p>
      </Banner>
    );
  }
  if (!plan) {
    return (
      <div className="verdict waiting" role="status">
        <span className="spinner" />
        <div>
          <h2>{busy("scan") ? "Checking this computer…" : `Checking ${releaseLabel(release)}…`}</h2>
          <p>This reads your hardware list and changes nothing.</p>
        </div>
      </div>
    );
  }
  const { verdict, blockers, cautions } = plan.readiness;
  const v = VERDICTS[verdict];
  return (
    <div className={`verdict ${verdict}`}>
      <span className="verdict-mark">
        <Icon name={v.icon} size={22} />
      </span>
      <div>
        <h2>{v.heading(releaseLabel(plan.target_macos))}</h2>
        {blockers.length + cautions.length === 0 && <p>{v.text}</p>}
        {blockers.length > 0 && (
          <ul className="reasons">
            {blockers.map((b) => (
              <li key={b}>{b}</li>
            ))}
          </ul>
        )}
        {cautions.length > 0 &&
          (compact ? (
            <p>
              {cautions.length === 1 ? "There is 1 thing" : `There are ${cautions.length} things`} to know first.{" "}
              <button className="link" onClick={() => setPage("home")}>
                See the full check
              </button>
            </p>
          ) : (
            <>
              {blockers.length > 0 && <h3>Also worth knowing</h3>}
              <ul className="reasons">
                {cautions.map((c) => (
                  <li key={c}>{c}</li>
                ))}
              </ul>
            </>
          ))}
      </div>
    </div>
  );
}

/** How the boot drive will be set up, where that asks something of the user. */
export function PlanNotes({ plan }: { plan: BuildPlan }) {
  if (plan.warnings_and_actions.length === 0) return null;
  return (
    <>
      <h3>How macOS will be set up here</h3>
      <ul className="checklist">
        {plan.warnings_and_actions.map((w) => (
          <li key={w}>{w}</li>
        ))}
      </ul>
    </>
  );
}

const STATUS: Record<string, { label: string; tone?: "ok" | "warn" | "error" }> = {
  supported: { label: "Works", tone: "ok" },
  quirk_needed: { label: "Needs a setting", tone: "warn" },
  unsupported_disabled: { label: "Turned off" },
  unsupported: { label: "No driver", tone: "error" },
};

export function HardwareTable({ plan }: { plan: BuildPlan }) {
  return (
    <table className="table hardware">
      <thead>
        <tr>
          <th scope="col">Part</th>
          <th scope="col">Status</th>
          <th scope="col">Driver and notes</th>
        </tr>
      </thead>
      <tbody>
        {plan.hardware_compatibility.map((item, i) => {
          const status = STATUS[item.status] ?? { label: item.status };
          return (
            <tr key={i}>
              <th scope="row">
                {item.category}
                <span>{item.device_name}</span>
                {item.pci_id && <code>{item.pci_id}</code>}
              </th>
              <td>
                <Tag tone={status.tone}>{status.label}</Tag>
              </td>
              <td>
                {item.assigned_driver}
                <span>{item.notes}</span>
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}
