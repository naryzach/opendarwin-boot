import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorText, fmtBytes, joinPath, plural } from "../lib/format";
import { useStudio } from "../lib/studio";
import type { DirEntry, Drive, DriveBrowseResult, ExportOutcome, FilePreview } from "../lib/types";
import { Banner, Empty, Icon, Modal } from "./ui";

export type ExplorerTarget = { kind: "drive"; drive: Drive } | { kind: "image"; path: string };

interface Place {
  partition: number;
  volume: number | null;
  path: string;
}

const SHORTCUTS = {
  apfs: ["/", "/Users", "/Applications", "/Library", "/System/Library/Extensions"],
  efi: ["/", "/EFI", "/EFI/OC", "/EFI/OC/Kexts", "/EFI/OC/ACPI"],
};

/** Rows drawn at once. Some macOS folders hold tens of thousands of files, which would freeze the window. */
const ROWS = 500;

export function Explorer({ target, onClose }: { target: ExplorerTarget; onClose: () => void }) {
  const { run, busy, notify, openFolder, isAdmin, relaunchAsAdmin } = useStudio();
  const device = target.kind === "drive" ? target.drive.device_path : target.path;
  const partitions = target.kind === "drive" ? target.drive.partitions.filter((p) => p.is_macos || p.is_efi) : [];
  const [place, setPlace] = useState<Place>({
    partition: (partitions.find((p) => p.is_macos) ?? partitions[0])?.partition_number ?? 2,
    volume: null,
    path: "/",
  });
  const [listing, setListing] = useState<DriveBrowseResult | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const [sort, setSort] = useState<"name" | "size">("name");
  const [file, setFile] = useState<FilePreview | null>(null);
  const [view, setView] = useState<"text" | "hex">("text");
  const [rows, setRows] = useState(ROWS);
  const list = useRef<HTMLDivElement>(null);
  const request = useRef(0);
  const fileRequest = useRef(0);

  const open = useCallback(
    async (next: Place) => {
      const id = ++request.current;
      fileRequest.current++;
      setLoading(true);
      setFile(null);
      setFilter("");
      try {
        const result = await invoke<DriveBrowseResult>("cmd_browse_drive", {
          devicePath: device,
          partitionNumber: next.partition,
          volumeIndex: next.volume,
          path: next.path,
        });
        // A slow folder must not replace one opened after it
        if (id !== request.current) return;
        setListing(result);
        setPlace({ ...next, volume: result.selected_volume_index ?? next.volume });
        setError(null);
      } catch (e) {
        if (id !== request.current) return;
        setListing((prev) => prev && { ...prev, entries: [] });
        setPlace(next);
        setError(errorText(e));
      }
      setLoading(false);
    },
    [device],
  );

  useEffect(() => {
    void open(place);
    return () => {
      request.current++;
      fileRequest.current++;
    };
    // Only when the explorer opens
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    setRows(ROWS);
    if (list.current) list.current.scrollTop = 0;
  }, [listing, filter, sort]);

  const args = { devicePath: device, partitionNumber: place.partition, volumeIndex: place.volume ?? 0 };

  async function preview(entry: DirEntry) {
    const id = ++fileRequest.current;
    const result = await run("read-file", `Opening ${entry.name}`, () =>
      invoke<FilePreview>("cmd_read_drive_file", { ...args, filePath: joinPath(place.path, entry.name) }),
    );
    if (result && id === fileRequest.current) {
      setFile(result);
      setView(result.is_binary ? "hex" : "text");
    }
  }

  async function copy(command: "cmd_export_drive_file" | "cmd_export_drive_folder", path: string) {
    await run("export", "Copying to this PC", async () => {
      const r = await invoke<ExportOutcome>(
        command,
        command === "cmd_export_drive_file" ? { ...args, filePath: path } : { ...args, folderPath: path },
      );
      notify({
        tone: r.skipped_count > 0 ? "warn" : "ok",
        title:
          r.skipped_count > 0
            ? `Copied ${plural(r.files, "file")}, but ${r.skipped_count.toLocaleString()} couldn't be copied`
            : `Copied ${plural(r.files, "file")} (${fmtBytes(r.bytes)})`,
        details: [
          `Saved to ${r.path}`,
          ...r.skipped.slice(0, 5),
          ...(r.skipped_count > 5 ? [`and ${(r.skipped_count - 5).toLocaleString()} more`] : []),
        ],
        action: { label: "Open folder", run: () => openFolder("exports") },
      });
    });
  }

  const entries = useMemo(() => {
    const wanted = filter.trim().toLowerCase();
    return (listing?.entries ?? [])
      .filter((e) => e.name.toLowerCase().includes(wanted))
      .sort(
        (a, b) =>
          Number(b.kind === "dir") - Number(a.kind === "dir") ||
          (sort === "size" ? (b.size_bytes ?? 0) - (a.size_bytes ?? 0) : 0) ||
          a.name.localeCompare(b.name),
      );
  }, [listing, filter, sort]);

  const crumbs = place.path.split("/").filter(Boolean);
  const volumes = listing?.apfs_container?.volumes ?? [];
  const isApfs = listing?.filesystem_kind.startsWith("APFS") ?? partitions.some((p) => p.is_macos);
  const copying = !!busy("export");
  const parent = `/${crumbs.slice(0, -1).join("/")}`;

  return (
    <Modal title={target.kind === "drive" ? target.drive.model : target.path} onClose={onClose} size="full">
      <div className="explorer">
        <nav className="explorer-side" aria-label="Places">
          {partitions.length > 1 && (
            <section>
              <h3>Partitions</h3>
              {partitions.map((p) => (
                <button
                  key={p.partition_number}
                  aria-current={place.partition === p.partition_number}
                  onClick={() => void open({ partition: p.partition_number, volume: null, path: "/" })}
                >
                  {p.is_macos ? "macOS" : "EFI"} <small>{fmtBytes(p.size_bytes)}</small>
                </button>
              ))}
            </section>
          )}
          {volumes.length > 0 && (
            <section>
              <h3>Volumes</h3>
              {volumes.map((v) => (
                <button
                  key={v.index}
                  aria-current={place.volume === v.index}
                  onClick={() => void open({ ...place, volume: v.index, path: "/" })}
                >
                  <span>
                    {v.name} {v.encrypted && <Icon name="lock" size={13} />}
                  </span>
                  <small>
                    {v.encrypted ? "Encrypted, " : ""}
                    {fmtBytes(v.alloc_bytes)}
                    {v.detected_macos_version ? `, macOS ${v.detected_macos_version}` : ""}
                  </small>
                </button>
              ))}
            </section>
          )}
          <section>
            <h3>Go to</h3>
            {SHORTCUTS[isApfs ? "apfs" : "efi"].map((path) => (
              <button key={path} aria-current={place.path === path} onClick={() => void open({ ...place, path })}>
                {path === "/" ? "Top level" : path.split("/").pop()}
              </button>
            ))}
          </section>
        </nav>

        <div className="explorer-main">
          <div className="explorer-bar">
            <nav className="crumbs" aria-label="Folder path">
              <button onClick={() => void open({ ...place, path: "/" })}>Top level</button>
              {crumbs.map((name, i) => (
                <button key={i} onClick={() => void open({ ...place, path: `/${crumbs.slice(0, i + 1).join("/")}` })}>
                  {name}
                </button>
              ))}
            </nav>
            <input
              type="search"
              aria-label="Filter this folder"
              placeholder="Filter"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
            />
            <select aria-label="Sort by" value={sort} onChange={(e) => setSort(e.target.value as "name" | "size")}>
              <option value="name">By name</option>
              <option value="size">By size</option>
            </select>
            <button
              className="btn small"
              disabled={copying || !!error || !listing}
              onClick={() => void copy("cmd_export_drive_folder", place.path)}
            >
              {copying ? "Copying…" : "Copy folder to this PC"}
            </button>
          </div>

          {error && (
            <Banner
              tone="error"
              title="This folder couldn't be opened"
              actions={
                !isAdmin && (
                  <button className="btn small" onClick={relaunchAsAdmin}>
                    Restart as administrator
                  </button>
                )
              }
            >
              <p>{error}</p>
            </Banner>
          )}

          <div ref={list} className={`file-list ${loading ? "loading" : ""}`} aria-busy={loading}>
            {crumbs.length > 0 && (
              <button onClick={() => void open({ ...place, path: parent })}>
                <Icon name="up" size={16} />
                <span>Parent folder</span>
              </button>
            )}
            {entries.slice(0, rows).map((e) => (
              <button
                key={`${e.inode}-${e.name}`}
                aria-current={file?.path === joinPath(place.path, e.name)}
                onClick={() =>
                  e.kind === "dir" ? void open({ ...place, path: joinPath(place.path, e.name) }) : void preview(e)
                }
              >
                <Icon name={e.kind === "dir" ? "folder" : e.kind === "symlink" ? "link" : "file"} size={16} />
                <span>{e.name}</span>
                <small>{e.kind === "dir" ? "" : fmtBytes(e.size_bytes)}</small>
              </button>
            ))}
            {entries.length > rows && (
              <div className="more-rows">
                Showing {rows.toLocaleString()} of {entries.length.toLocaleString()}. Filter to narrow it down, or{" "}
                <button className="link" onClick={() => setRows(rows + ROWS)}>
                  show {Math.min(ROWS, entries.length - rows)} more
                </button>
              </div>
            )}
            {!loading && !error && entries.length === 0 && (
              <Empty title={filter ? "Nothing matches the filter" : "This folder is empty"}>
                {!filter && listing?.note}
              </Empty>
            )}
            {loading && !listing && <Empty title="Opening…" />}
          </div>
        </div>

        {file && (
          <aside className="explorer-file" aria-label="File preview">
            <header>
              <strong>{file.path.split("/").pop()}</strong>
              <button className="icon-btn" onClick={() => setFile(null)} aria-label="Close preview">
                <Icon name="close" size={16} />
              </button>
            </header>
            <p className="muted small">
              {fmtBytes(file.size_bytes)}
              {file.truncated && ", showing the start"}
            </p>
            <div className="row-actions">
              <button className="btn small" aria-pressed={view === "hex"} onClick={() => setView(view === "hex" ? "text" : "hex")}>
                Show as {view === "hex" ? "text" : "hex"}
              </button>
              <button className="btn small" disabled={copying} onClick={() => void copy("cmd_export_drive_file", file.path)}>
                Copy to this PC
              </button>
            </div>
            <pre tabIndex={0}>{view === "hex" ? file.hex_preview : file.text_preview}</pre>
          </aside>
        )}
      </div>
    </Modal>
  );
}
