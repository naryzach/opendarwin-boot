import { useEffect, useLayoutEffect, useReducer, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import pkg from "../package.json";
import { CrashScreen } from "./components/CrashScreen";
import { ConfirmDialog, Icon, Lines, Modal, Notices, type IconName } from "./components/ui";
import { fmtBytes, fmtDuration, secondsLeft } from "./lib/format";
import { StudioProvider, isQuick, useStudio, type Job, type Page, type Progress } from "./lib/studio";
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
  const { page, setPage, workspace, relaunchAsAdmin, notices, dismiss, closing } = useStudio();
  const [showLog, setShowLog] = useState(false);
  const main = useRef<HTMLElement>(null);
  // Pages stay loaded once opened, so choices, results and running tasks survive a look at another page
  const opened = useRef(new Set<Page>());
  opened.current.add(page);

  useLayoutEffect(() => {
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
        <div className="status-area">
          <JobBar />
          {notices.length > 0 && (
            <div className="notices">
              <Notices />
              {notices.length > 1 && (
                <button className="link" onClick={() => notices.forEach((n) => dismiss(n.id))}>
                  Dismiss all
                </button>
              )}
            </div>
          )}
        </div>
        {(Object.keys(PAGES) as Page[])
          .filter((id) => opened.current.has(id))
          .map((id) => {
            const { label, Component } = PAGES[id];
            return (
              <div key={id} className="page" hidden={id !== page}>
                <h1>{label}</h1>
                <CrashScreen page>
                  <Component />
                </CrashScreen>
              </div>
            );
          })}
      </main>
      {showLog && <LogDialog onClose={() => setShowLog(false)} />}
      {closing && <CloseDialog tasks={closing} />}
    </div>
  );
}

const PHASES = { writing: "Writing", verifying: "Checking", downloading: "Downloading" } as const;

/** Whatever is running now, visible from every page. */
function JobBar() {
  const { jobs, progress, status } = useStudio();
  const [job, ...others] = Object.entries(jobs).filter(([key]) => !isQuick(key)).map(([, j]) => j);
  if (!job) return null;
  const percent = progress && progress.total > 0 ? Math.floor((progress.done / progress.total) * 100) : null;
  return (
    <div className="job-bar">
      <div className="job-text">
        <span className="spinner" />
        <strong role="status">{job.label}</strong>
        {!progress && status && <span>{status}</span>}
        {progress && (
          <span>
            {PHASES[progress.phase]}, {fmtBytes(progress.done)}
            {percent !== null && ` of ${fmtBytes(progress.total)}`}
          </span>
        )}
        <JobTime job={job} progress={progress} />
        {others.length > 0 && <span>and {others.length} more</span>}
      </div>
      {percent !== null && (
        <progress max={100} value={percent} aria-label={job.label}>
          {percent}%
        </progress>
      )}
    </div>
  );
}

/** Time left when that can be estimated, otherwise time spent, so a long task doesn't look stuck. */
function JobTime({ job, progress }: { job: Job; progress: Progress | null }) {
  const [, tick] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    const timer = setInterval(tick, 1000);
    return () => clearInterval(timer);
  }, []);
  const left =
    progress &&
    secondsLeft(progress.done - progress.from, progress.total - progress.from, (Date.now() - progress.started) / 1000);
  if (left !== null) return <span>{left < 60 ? "less than a minute left" : `about ${fmtDuration(left)} left`}</span>;
  const spent = (Date.now() - job.started) / 1000;
  return spent < 10 ? null : <span>{fmtDuration(spent)} so far</span>;
}

/** Asks before the window closes on unfinished work. Drive writes never get here, because they can't be stopped safely. */
function CloseDialog({ tasks }: { tasks: string[] }) {
  const { jobs, run, keepOpen } = useStudio();
  const finished = Object.keys(jobs).every(isQuick);
  // Without this answer the backend takes the interface for frozen, and lets the next attempt close the window
  useEffect(() => void invoke("cmd_close_question_shown"), [tasks]);
  return (
    <ConfirmDialog
      onClose={keepOpen}
      request={{
        title: finished ? "Close Studio?" : "Close Studio while it's still working?",
        body: finished ? (
          <p>The work has finished, so nothing will be lost.</p>
        ) : (
          <>
            <Lines items={tasks} />
            <p>
              Closing now stops this. A download can continue later, but anything else has to be started again from the
              beginning.
            </p>
          </>
        ),
        confirmLabel: finished ? "Close" : "Close anyway",
        cancelLabel: finished ? "Keep open" : "Keep working",
        tone: finished ? undefined : "danger",
        onConfirm: () => void run("close", "Closing Studio", () => invoke("cmd_close_anyway")),
      }}
    />
  );
}

function LogDialog({ onClose }: { onClose: () => void }) {
  const { log, clearLog, notify } = useStudio();
  const [copied, setCopied] = useState(false);

  async function copy() {
    try {
      await navigator.clipboard.writeText(log.join("\n"));
      setCopied(true);
    } catch {
      notify({ tone: "error", title: "The log couldn't be copied", details: ["Select the text and press Ctrl+C instead."] });
    }
  }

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
          <button className="btn" onClick={() => void copy()} disabled={log.length === 0}>
            {copied ? "Copied" : "Copy all"}
          </button>
        </>
      }
    >
      <pre tabIndex={0}>{log.join("\n") || "Nothing yet"}</pre>
    </Modal>
  );
}
