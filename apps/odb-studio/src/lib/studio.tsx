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
  action?: { label: string; run: () => void };
}

export interface Progress {
  phase: "writing" | "verifying" | "downloading";
  done: number;
  total: number;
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
  jobs: Record<string, string>;
  progress: Progress | null;
  /** Latest message from the backend, while something is running. */
  status: string;
  buildStep: string | null;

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

export function StudioProvider({ children }: { children: ReactNode }) {
  const [page, setPage] = useState<Page>("home");
  const [workspace, setWorkspace] = useState<WorkspaceInfo | null>(null);
  const [profile, setProfile] = useState<HardwareProfile | null>(null);
  const [plan, setPlan] = useState<BuildPlan | null>(null);
  const [scanError, setScanError] = useState<string | null>(null);
  const [release, setRelease] = useState("tahoe-26");
  const [drives, setDrives] = useState<Drive[] | null>(null);
  const [drivesError, setDrivesError] = useState<string | null>(null);
  const [jobs, setJobs] = useState<Record<string, string>>({});
  const [progress, setProgress] = useState<Progress | null>(null);
  const [status, setStatus] = useState("");
  const [buildStep, setBuildStep] = useState<string | null>(null);
  const [notices, setNotices] = useState<Notice[]>([]);
  const [log, setLog] = useState<string[]>([]);
  const nextId = useRef(1);
  const running = useRef(new Set<string>());

  const addLog = useCallback((message: string) => {
    setLog((prev) => [`${new Date().toLocaleTimeString()}  ${message}`, ...prev].slice(0, 300));
  }, []);

  const notify = useCallback(
    (notice: Omit<Notice, "id">) => {
      const id = nextId.current++;
      addLog([notice.title, ...(notice.details ?? [])].join(" / "));
      setNotices((prev) => [{ ...notice, id }, ...prev].slice(0, 5));
    },
    [addLog],
  );
  const dismiss = useCallback((id: number) => setNotices((prev) => prev.filter((n) => n.id !== id)), []);

  const run = useCallback(
    async <T,>(key: string, label: string, task: () => Promise<T>): Promise<T | undefined> => {
      if (running.current.has(key)) return undefined;
      running.current.add(key);
      setJobs((prev) => ({ ...prev, [key]: label }));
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
  const busy = useCallback((key: string) => jobs[key], [jobs]);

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
    });
  }, [run]);

  const scan = useCallback(async () => {
    await run("scan", "Checking this computer", async () => {
      try {
        setProfile(await invoke<HardwareProfile>("cmd_probe_host"));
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
    void run("relaunch", "Restarting as administrator", () => invoke("cmd_relaunch_as_admin"));
  }, [run]);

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
      listen<Progress>("flash-progress", (e) => setProgress(e.payload)),
      listen<{ done: number; total: number }>("download-progress", (e) =>
        setProgress({ phase: "downloading", ...e.payload }),
      ),
      listen("close-blocked", () =>
        notify({
          tone: "warn",
          title: "A drive is still being written to",
          details: ["Closing now would leave it unusable. The window can close once writing finishes."],
        }),
      ),
    ];
    return () => listeners.forEach((l) => void l.then((stop) => stop()));
  }, [addLog, notify, refreshWorkspace, scan]);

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
      notices,
      notify,
      dismiss,
      openFolder,
      log,
      clearLog: () => setLog([]),
    }),
    [
      page, workspace, refreshWorkspace, relaunchAsAdmin, profile, plan, scanError, scan, release, turnOffFastStartup,
      drives, drivesError, refreshDrives, run, busy, jobs, progress, status, buildStep, notices, notify, dismiss,
      openFolder, log,
    ],
  );

  return <StudioContext.Provider value={value}>{children}</StudioContext.Provider>;
}
