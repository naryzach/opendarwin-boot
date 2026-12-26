import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { errorText } from "./format";
import type { BuildPlan, Drive, HardwareProfile, WorkspaceInfo } from "./types";

export type Page = "home" | "boot" | "drives" | "vms" | "lab";

export interface Notice {
  id: number;
  tone: "error" | "warn" | "ok";
  title: string;
  /** Extra lines, shown as a list. */
  details?: string[];
  /** `changesPage` dismisses the notice once used, and keeps the button out of dialogs, which belong to one page. */
  action?: { label: string; run: () => void; changesPage?: boolean };
}

export interface Job {
  label: string;
  /** When it started, in milliseconds. */
  started: number;
}

export interface Progress {
  phase: "writing" | "verifying" | "downloading";
  done: number;
  total: number;
  /** When this phase started and how far along it was then, for estimating the time left. */
  started: number;
  from: number;
}

export type Folder = "workspace" | "efi" | "backups" | "exports";

interface Studio {
  page: Page;
  setPage: (page: Page) => void;

  workspace: WorkspaceInfo | null;
  refreshWorkspace: () => Promise<void>;
  isAdmin: boolean;
  relaunchAsAdmin: () => void;

  profile: HardwareProfile | null;
  plan: BuildPlan | null;
  /** Why there is no plan, when checking failed. */
  scanError: string | null;
  scan: () => Promise<void>;
  release: string;
  setRelease: (release: string) => void;
  turnOffFastStartup: () => void;

  drives: Drive[] | null;
  drivesError: string | null;
  refreshDrives: () => Promise<void>;

  /** Run a backend task. Failures become a notice, and the result is undefined. */
  run: <T>(key: string, label: string, task: () => Promise<T>) => Promise<T | undefined>;
  /** What a task key is busy with, if anything. */
  busy: (key: string) => string | undefined;
  jobs: Record<string, Job>;
  progress: Progress | null;
  /** Latest message from the backend, while something is running. */
  status: string;
  buildStep: string | null;

  /** What's still running, while the user is asked whether to close the window anyway. */
  closing: string[] | null;
  keepOpen: () => void;

  notices: Notice[];
  notify: (notice: Omit<Notice, "id">) => void;
  dismiss: (id: number) => void;
  openFolder: (folder: Folder) => void;

  log: string[];
  clearLog: () => void;
}

const StudioContext = createContext<Studio | null>(null);

export function useStudio(): Studio {
  const studio = useContext(StudioContext);
  if (!studio) throw new Error("useStudio must be used inside StudioProvider");
  return studio;
}

/** Task key shared by everything that writes to a drive or to the EFI folder. */
export const DRIVE_TASK = "drive";

/** Short reads. They aren't worth announcing, and nothing is lost if they're cut off. */
export function isQuick(key: string): boolean {
  return ["scan", "drives", "read-file", "relaunch", "close"].includes(key) || key.startsWith("open-");
}

/** How old the drive list may be, in milliseconds, before opening a page that shows it fetches a new one. */
const DRIVES_MAX_AGE = 20_000;

export function StudioProvider({ children }: { children: ReactNode }) {
  const [page, setPage] = useState<Page>("home");
  const [workspace, setWorkspace] = useState<WorkspaceInfo | null>(null);
  const [profile, setProfile] = useState<HardwareProfile | null>(null);
  const [plan, setPlan] = useState<BuildPlan | null>(null);
  const [scanError, setScanError] = useState<string | null>(null);
  const [release, setRelease] = useState("tahoe-26");
  const [drives, setDrives] = useState<Drive[] | null>(null);
  const [drivesError, setDrivesError] = useState<string | null>(null);
  const [jobs, setJobs] = useState<Record<string, Job>>({});
  const [progress, setProgress] = useState<Progress | null>(null);
  const [status, setStatus] = useState("");
  const [buildStep, setBuildStep] = useState<string | null>(null);
  const [closing, setClosing] = useState<string[] | null>(null);
  const [notices, setNotices] = useState<Notice[]>([]);
  const [log, setLog] = useState<string[]>([]);
  const nextId = useRef(1);
  const running = useRef(new Set<string>());
  const drivesListedAt = useRef(0);

  const addLog = useCallback((message: string) => {
    setLog((prev) => [`${new Date().toLocaleTimeString()}  ${message}`, ...prev].slice(0, 300));
  }, []);

  const notify = useCallback(
    (notice: Omit<Notice, "id">) => {
      const id = nextId.current++;
      const text = (n: Omit<Notice, "id">) => [n.title, ...(n.details ?? [])].join(" / ");
      addLog(text(notice));
      // A repeat moves to the top instead of piling up
      setNotices((prev) => [{ ...notice, id }, ...prev.filter((n) => text(n) !== text(notice))].slice(0, 5));
    },
    [addLog],
  );
  const dismiss = useCallback((id: number) => setNotices((prev) => prev.filter((n) => n.id !== id)), []);

  const run = useCallback(
    async <T,>(key: string, label: string, task: () => Promise<T>): Promise<T | undefined> => {
      if (running.current.has(key)) return undefined;
      // Messages from earlier reads would look like they belong to this task
      if (running.current.size === 0) setStatus("");
      running.current.add(key);
      setJobs((prev) => ({ ...prev, [key]: { label, started: Date.now() } }));
      try {
        return await task();
      } catch (e) {
        notify({ tone: "error", title: `${label} failed`, details: [errorText(e)] });
        return undefined;
      } finally {
        running.current.delete(key);
        setJobs(({ [key]: _finished, ...rest }) => rest);
        if (key === DRIVE_TASK) {
          setProgress(null);
          setBuildStep(null);
        }
        if (running.current.size === 0) setStatus("");
      }
    },
    [notify],
  );
  const busy = useCallback((key: string) => jobs[key]?.label, [jobs]);

  const refreshWorkspace = useCallback(async () => {
    try {
      setWorkspace(await invoke<WorkspaceInfo>("cmd_get_workspace_info"));
    } catch (e) {
      addLog(`Couldn't read the workspace: ${errorText(e)}`);
    }
  }, [addLog]);

  const refreshDrives = useCallback(async () => {
    await run("drives", "Listing drives", async () => {
      try {
        setDrives(await invoke<Drive[]>("cmd_list_drives"));
        setDrivesError(null);
      } catch (e) {
        // An old list could point at a drive that has since been swapped
        setDrives(null);
        setDrivesError(errorText(e));
      }
      drivesListedAt.current = Date.now();
    });
  }, [run]);

  // Drives come and go while other pages are open
  useEffect(() => {
    if (page !== "boot" && page !== "drives") return;
    if (running.current.has(DRIVE_TASK) || Date.now() - drivesListedAt.current < DRIVES_MAX_AGE) return;
    void refreshDrives();
  }, [page, refreshDrives]);

  const scan = useCallback(async () => {
    await run("scan", "Checking this computer", async () => {
      try {
        const found = await invoke<HardwareProfile>("cmd_probe_host");
        // A plan for a computer without a processor would be wrong
        if (found.cpu.length === 0) {
          throw "The hardware list came back without a processor. Try again. If it keeps happening, security software may be blocking PowerShell.";
        }
        setProfile(found);
        setScanError(null);
      } catch (e) {
        setProfile(null);
        setPlan(null);
        setScanError(errorText(e));
      }
    });
  }, [run]);

  // The plan depends on the computer and the release, so an answer for an old choice is dropped
  useEffect(() => {
    if (!profile) return;
    let current = true;
    setPlan(null);
    invoke<BuildPlan>("cmd_solve_plan", { targetMacos: release, catalogPath: null })
      .then((p) => {
        if (current) {
          setPlan(p);
          setScanError(null);
        }
      })
      .catch((e) => current && setScanError(errorText(e)));
    return () => {
      current = false;
    };
  }, [profile, release]);

  const relaunchAsAdmin = useCallback(() => {
    if ([...running.current].some((key) => !isQuick(key))) {
      notify({
        tone: "warn",
        title: "Studio is still working",
        details: ["Restarting now would cut that off. Try again when it has finished."],
      });
      return;
    }
    void run("relaunch", "Restarting as administrator", () => invoke("cmd_relaunch_as_admin"));
  }, [run, notify]);

  const turnOffFastStartup = useCallback(() => {
    void run("fast-startup", "Turning off Fast Startup", async () => {
      const message = await invoke<string>("cmd_disable_windows_fast_startup");
      setProfile((prev) => prev && { ...prev, windows_fast_startup_enabled: false });
      notify({ tone: "ok", title: "Fast Startup is off", details: [message] });
    });
  }, [run, notify]);

  const openFolder = useCallback(
    (folder: Folder) => void run(`open-${folder}`, "Opening the folder", () => invoke("cmd_open_folder", { folder })),
    [run],
  );

  useEffect(() => {
    void refreshWorkspace();
    void scan();
    const track = (next: Pick<Progress, "phase" | "done" | "total">) =>
      setProgress((prev) =>
        prev && prev.phase === next.phase && next.done >= prev.done
          ? { ...prev, ...next }
          : { ...next, started: Date.now(), from: next.done },
      );
    const listeners: Promise<UnlistenFn>[] = [
      listen<string>("odb-status", (e) => {
        setStatus(e.payload);
        addLog(e.payload);
      }),
      listen<string>("backup-progress", (e) => setStatus(e.payload)),
      listen<{ id: string; message: string }>("build-step", (e) => {
        setBuildStep(e.payload.id);
        setProgress(null);
      }),
      listen<Pick<Progress, "phase" | "done" | "total">>("flash-progress", ({ payload: { phase, done, total } }) =>
        track({ phase, done, total }),
      ),
      listen<{ done: number; total: number }>("download-progress", (e) => track({ phase: "downloading", ...e.payload })),
      listen("close-blocked", () =>
        notify({
          tone: "warn",
          title: "A drive is still being written to",
          details: ["Closing now would leave it unusable. The window can close once writing finishes."],
        }),
      ),
      listen<string[]>("close-asked", (e) => setClosing(e.payload)),
    ];
    return () => listeners.forEach((l) => void l.then((stop) => stop()));
  }, [addLog, notify, refreshWorkspace, scan]);

  // Faults outside a page's own drawing code would otherwise leave no trace
  useEffect(() => {
    const onError = (e: ErrorEvent) => addLog(`Interface error: ${e.message}`);
    const onRejection = (e: PromiseRejectionEvent) => addLog(`Interface error: ${errorText(e.reason)}`);
    window.addEventListener("error", onError);
    window.addEventListener("unhandledrejection", onRejection);
    return () => {
      window.removeEventListener("error", onError);
      window.removeEventListener("unhandledrejection", onRejection);
    };
  }, [addLog]);

  const value = useMemo<Studio>(
    () => ({
      page,
      setPage,
      workspace,
      refreshWorkspace,
      // Until this is known, don't show a warning that may be wrong
      isAdmin: workspace?.is_elevated ?? true,
      relaunchAsAdmin,
      profile,
      plan,
      scanError,
      scan,
      release,
      setRelease,
      turnOffFastStartup,
      drives,
      drivesError,
      refreshDrives,
      run,
      busy,
      jobs,
      progress,
      status,
      buildStep,
      closing,
      keepOpen: () => setClosing(null),
      notices,
      notify,
      dismiss,
      openFolder,
      log,
      clearLog: () => setLog([]),
    }),
    [
      page, workspace, refreshWorkspace, relaunchAsAdmin, profile, plan, scanError, scan, release, turnOffFastStartup,
      drives, drivesError, refreshDrives, run, busy, jobs, progress, status, buildStep, closing, notices, notify, dismiss,
      openFolder, log,
    ],
  );

  return <StudioContext.Provider value={value}>{children}</StudioContext.Provider>;
}
