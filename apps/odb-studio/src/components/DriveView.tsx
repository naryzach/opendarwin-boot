import type { ReactNode } from "react";
import { driveSegments, type DriveChoices } from "../lib/drives";
import { fmtBytes, plural } from "../lib/format";
import type { Drive } from "../lib/types";
import { Banner, Tag } from "./ui";

/** A drive's partitions to scale, so it can be recognized before it's erased. */
export function DriveBar({ drive }: { drive: Drive }) {
  const segments = driveSegments(drive);
  if (segments.length === 0) return <p className="muted small">No partitions found</p>;
  return (
    <div className="drive-bar-wrap">
      <div className="drive-bar" aria-hidden="true">
        {segments.map((s) => (
          <span key={s.key} className={s.kind} style={{ width: `${s.width}%` }} />
        ))}
      </div>
      <ul className="drive-legend">
        {segments.map((s) => (
          <li key={s.key}>
            <i className={s.kind} aria-hidden="true" />
            {s.label} <span>{fmtBytes(s.bytes)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

export function DriveTitle({ drive }: { drive: Drive }) {
  return (
    <div className="drive-title">
      <strong>{drive.model.trim() || "Unnamed drive"}</strong>
      <span className="drive-size">{fmtBytes(drive.size_bytes)}</span>
      {drive.is_system_disk && <Tag>This computer's system drive</Tag>}
      <span className="drive-meta">
        {drive.bus_type} <code>{drive.device_path}</code>
        {drive.serial_number && (
          <>
            {" "}
            serial <code>{drive.serial_number.trim()}</code>
          </>
        )}
      </span>
    </div>
  );
}

/** Choose one drive. Nothing is picked for the user unless the caller has a definite match. */
export function DrivePicker(props: {
  drives: Drive[];
  value: string;
  onChange: (fingerprint: string) => void;
  name: string;
  note?: (drive: Drive) => ReactNode;
}) {
  return (
    <div className="drive-picker" role="radiogroup" aria-label="Drive">
      {props.drives.map((d) => (
        <label key={d.fingerprint} className={`drive-option ${props.value === d.fingerprint ? "chosen" : ""}`}>
          <input
            type="radio"
            name={props.name}
            checked={props.value === d.fingerprint}
            onChange={() => props.onChange(d.fingerprint)}
          />
          <div>
            <DriveTitle drive={d} />
            <DriveBar drive={d} />
            {props.note?.(d)}
          </div>
        </label>
      ))}
    </div>
  );
}

/** Drives that were left out of a list because a write couldn't be tied to them safely. */
export function LeftOutNote({ choices: { lookalikes, unidentified } }: { choices: DriveChoices }) {
  const count = unidentified.length;
  return (
    <>
      {lookalikes.length > 0 && (
        <Banner tone="warn" title="Some connected drives can't be told apart">
          <p>
            They report the same model, size and serial number: {[...new Set(lookalikes.map((d) => d.model.trim()))].join(", ")}.
            Unplug all but the one you want, then refresh.
          </p>
        </Banner>
      )}
      {count > 0 && (
        <p className="muted small">
          {plural(count, "drive isn't", "drives aren't")} listed because the system didn't report enough detail to identify{" "}
          {count === 1 ? "it" : "them"}. Try another USB port, then refresh.
        </p>
      )}
    </>
  );
}
