import { useEffect, useRef, useState } from "react";
import pkg from "../package.json";
import { CrashScreen } from "./components/CrashScreen";
import { Icon, Modal, Notices, type IconName } from "./components/ui";
import { fmtBytes } from "./lib/format";
import { StudioProvider, useStudio, type Page } from "./lib/studio";
import { BootDrive } from "./pages/BootDrive";
import { Drives } from "./pages/Drives";
import { Home } from "./pages/Home";
import { Lab } from "./pages/Lab";
import { Machines } from "./pages/Machines";

const PAGES: Record<Page, { label: string; icon: IconName; Component: () => JSX.Element }> = {
  home: { label: "This PC", icon: "home", Component: Home },
  boot: { label: "Boot drive", icon: "boot", Component: BootDrive },
  drives: { label: "Mac drives", icon: "drive", Component: Drives },
  vms: { label: "Virtual machines", icon: "vm", Component: Machines },
  lab: { label: "Research tools", icon: "lab", Component: Lab },
};

export default function App() {
  return (
    <CrashScreen>
      <StudioProvider>
        <Shell />
      </StudioProvider>
    </CrashScreen>
  );
}

function Shell() {
  const { page, setPage, workspace, relaunchAsAdmin } = useStudio();
  const [showLog, setShowLog] = useState(false);
  const main = useRef<HTMLElement>(null);
  const { label, Component } = PAGES[page];

  useEffect(() => {
    if (main.current) main.current.scrollTop = 0;
  }, [page]);

  return (
    <div className="shell">
      <aside className="sidebar">
        <div className="brand">
          OpenDarwinBoot <span>Studio {pkg.version}</span>
        </div>
        <nav aria-label="Pages">
          {(Object.keys(PAGES) as Page[]).map((id) => (
            <button key={id} aria-current={page === id ? "page" : undefined} onClick={() => setPage(id)}>
              <Icon name={PAGES[id].icon} />
              {PAGES[id].label}
            </button>
          ))}
        </nav>
        <div className="sidebar-foot">
          {workspace && !workspace.is_elevated && (
            <button className="link" onClick={relaunchAsAdmin}>
              Restart as administrator
            </button>
          )}
          <button className="link" onClick={() => setShowLog(true)}>
            Activity log
          </button>
        </div>
      </aside>
      <main ref={main}>
        <JobBar />
        <div className="page">
          <h1>{label}</h1>
          <Notices />
          <Component />
        </div>
      </main>
      {showLog && <LogDialog onClose={() => setShowLog(false)} />}
    </div>
  );
}

const PHASES = { writing: "Writing", verifying: "Checking", downloading: "Downloading" } as const;

/** Whatever is running now, visible from every page. */
function JobBar() {
  const { jobs, progress, status } = useStudio();
  // Quick reads would only make this flicker
  const label = Object.entries(jobs).find(([key]) => !["scan", "drives", "read-file"].includes(key) && !key.startsWith("open-"))?.[1];
  if (!label) return null;
  const percent = progress && progress.total > 0 ? Math.floor((progress.done / progress.total) * 100) : null;
  return (
    <div className="job-bar">
      <div className="job-text" role="status">
        <span className="spinner" />
        <strong>{label}</strong>
        {!progress && status && <span>{status}</span>}
        {progress && (
          <span>
            {PHASES[progress.phase]}, {fmtBytes(progress.done)}
            {percent !== null && ` of ${fmtBytes(progress.total)}`}
          </span>
        )}
      </div>
      {percent !== null && (
        <progress max={100} value={percent} aria-label={label}>
          {percent}%
        </progress>
      )}
    </div>
  );
}

function LogDialog({ onClose }: { onClose: () => void }) {
  const { log, clearLog } = useStudio();
  return (
    <Modal
      title="Activity log"
      onClose={onClose}
      size="wide"
      footer={
        <>
          <button className="btn" onClick={clearLog} disabled={log.length === 0}>
            Clear
          </button>
          <button className="btn" onClick={() => void navigator.clipboard.writeText(log.join("\n"))} disabled={log.length === 0}>
            Copy all
          </button>
        </>
      }
    >
      <pre tabIndex={0}>{log.join("\n") || "Nothing yet"}</pre>
    </Modal>
  );
}
