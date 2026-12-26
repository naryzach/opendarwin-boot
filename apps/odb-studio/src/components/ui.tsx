import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { useStudio } from "../lib/studio";

const ICONS = {
  home: "M3 10.5 12 3l9 7.5M5.5 9v11h13V9M10 20v-6h4v6",
  boot: "M8 3h8v6H8zM6 9h12v9a3 3 0 0 1-3 3H9a3 3 0 0 1-3-3zM10.5 5.5v1M13.5 5.5v1",
  drive: "M5 4h14l2 10v6H3v-6zM3 14h18M7 17.2h.01M10.5 17.2h.01",
  vm: "M3 4h18v12H3zM8 20h8M12 16v4",
  lab: "M9 3h6M10 3v6L4.5 18.5A1.7 1.7 0 0 0 6 21h12a1.7 1.7 0 0 0 1.5-2.5L14 9V3M7.5 15h9",
  folder: "M3 6h6l2 2.5h10V19H3z",
  file: "M6 3h8l4 4v14H6zM14 3v4h4",
  link: "M10 14a4 4 0 0 0 6 .4l3-3a4 4 0 0 0-5.7-5.7l-1.3 1.3M14 10a4 4 0 0 0-6-.4l-3 3a4 4 0 0 0 5.7 5.7l1.3-1.3",
  lock: "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3",
  check: "M5 12.5 10 17.5 19 7",
  warn: "M12 4 2.5 20h19zM12 10v4.5M12 17.3h.01",
  stop: "M8.2 3h7.6L21 8.2v7.6L15.8 21H8.2L3 15.8V8.2zM9 9l6 6M15 9l-6 6",
  close: "M6 6l12 12M18 6 6 18",
  refresh: "M20 5v5h-5M4 19v-5h5M19 10a7.5 7.5 0 0 0-13.5-2M5 14a7.5 7.5 0 0 0 13.5 2",
  up: "M12 19V5M6 11l6-6 6 6",
} as const;

export type IconName = keyof typeof ICONS;

export function Icon({ name, size = 18 }: { name: IconName; size?: number }) {
  return (
    <svg className="icon" width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
      <path d={ICONS[name]} />
    </svg>
  );
}

/** A dialog the rest of the window is blocked by. Escape closes it; clicking outside doesn't. */
export function Modal(props: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  size?: "wide" | "full";
  tone?: "danger";
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const { notices } = useStudio();
  const [seen] = useState(() => Math.max(0, ...notices.map((n) => n.id)));
  useEffect(() => {
    const dialog = ref.current;
    const opener = document.activeElement;
    dialog?.showModal();
    dialog?.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    return () => {
      dialog?.close();
      if (opener instanceof HTMLElement) opener.focus();
    };
  }, []);
  return (
    <dialog
      ref={ref}
      className={`modal ${props.size ?? ""} ${props.tone ?? ""}`}
      aria-labelledby={titleId}
      onCancel={(e) => {
        e.preventDefault();
        props.onClose();
      }}
    >
      <header className="modal-head">
        <h2 id={titleId}>{props.title}</h2>
        <button className="icon-btn" onClick={props.onClose} aria-label="Close">
          <Icon name="close" />
        </button>
      </header>
      <div className="modal-body">
        <Notices after={seen} inDialog />
        {props.children}
      </div>
      {props.footer && <footer className="modal-foot">{props.footer}</footer>}
    </dialog>
  );
}

export interface ConfirmRequest {
  title: string;
  body: ReactNode;
  confirmLabel: string;
  cancelLabel?: string;
  tone?: "danger";
  /** Word to type before the button works. Used when data would be lost for good. */
  phrase?: string;
  onConfirm: () => void;
}

export function ConfirmDialog({ request, onClose }: { request: ConfirmRequest; onClose: () => void }) {
  const [typed, setTyped] = useState("");
  const ready = !request.phrase || typed.trim().toUpperCase() === request.phrase;
  const inputId = useId();
  return (
    <Modal title={request.title} onClose={onClose} tone={request.tone}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (!ready) return;
          onClose();
          request.onConfirm();
        }}
      >
        <div className="stack">{request.body}</div>
        {request.phrase && (
          <div className="field confirm-phrase">
            <label htmlFor={inputId}>
              Type <strong>{request.phrase}</strong> to continue
            </label>
            <input id={inputId} data-autofocus autoComplete="off" value={typed} onChange={(e) => setTyped(e.target.value)} />
          </div>
        )}
        <div className="modal-actions">
          <button type="button" className="btn" data-autofocus={request.phrase ? undefined : true} onClick={onClose}>
            {request.cancelLabel ?? "Cancel"}
          </button>
          <button type="submit" className={`btn ${request.tone === "danger" ? "danger" : "primary"}`} disabled={!ready}>
            {request.confirmLabel}
          </button>
        </div>
      </form>
    </Modal>
  );
}

const TONE_ICON = { error: "stop", warn: "warn", ok: "check" } as const;

export function Banner(props: {
  tone: "error" | "warn" | "ok";
  title: string;
  children?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className={`banner ${props.tone}`} role={props.tone === "error" ? "alert" : "status"}>
      <Icon name={TONE_ICON[props.tone]} />
      <div className="banner-text">
        <strong>{props.title}</strong>
        {props.children}
      </div>
      {props.actions && <div className="banner-actions">{props.actions}</div>}
    </div>
  );
}

/**
 * Results and errors, kept until dismissed so a long message can be read and copied.
 * A dialog covers the page's own list, so it shows the ones that arrived `after` it opened.
 */
export function Notices({ after = 0, inDialog }: { after?: number; inDialog?: boolean }) {
  const { notices, dismiss } = useStudio();
  return (
    <>
      {notices.filter((n) => n.id > after).map((n) => (
        <Banner
          key={n.id}
          tone={n.tone}
          title={n.title}
          actions={
            <>
              {n.action && !(inDialog && n.action.changesPage) && (
                <button
                  className="btn small"
                  onClick={() => {
                    n.action?.run();
                    if (n.action?.changesPage) dismiss(n.id);
                  }}
                >
                  {n.action.label}
                </button>
              )}
              <button className="icon-btn" onClick={() => dismiss(n.id)} aria-label="Dismiss">
                <Icon name="close" size={16} />
              </button>
            </>
          }
        >
          <Lines items={n.details} />
        </Banner>
      ))}
    </>
  );
}

/** One line as a paragraph, several as a list. */
export function Lines({ items }: { items?: string[] }) {
  if (!items || items.length === 0) return null;
  if (items.length === 1) return <p>{items[0]}</p>;
  return (
    <ul>
      {items.map((item, i) => (
        <li key={i}>{item}</li>
      ))}
    </ul>
  );
}

export function Field(props: { label: string; hint?: ReactNode; children: (id: string) => ReactNode; wide?: boolean }) {
  const id = useId();
  return (
    <div className={`field ${props.wide ? "wide" : ""}`}>
      <label htmlFor={id}>{props.label}</label>
      {props.children(id)}
      {props.hint && <small>{props.hint}</small>}
    </div>
  );
}

export function Toggle(props: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  hint?: ReactNode;
  disabled?: boolean;
}) {
  return (
    <label className={`toggle ${props.disabled ? "disabled" : ""}`}>
      <input
        type="checkbox"
        checked={props.checked}
        disabled={props.disabled}
        onChange={(e) => props.onChange(e.target.checked)}
      />
      <span>
        {props.label}
        {props.hint && <small>{props.hint}</small>}
      </span>
    </label>
  );
}

export function Tag({ tone, children }: { tone?: "ok" | "warn" | "error"; children: ReactNode }) {
  return <span className={`tag ${tone ?? ""}`}>{children}</span>;
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <strong>{title}</strong>
      {children && <div>{children}</div>}
    </div>
  );
}

export function RefreshButton({ onClick, busy, label = "Refresh" }: { onClick: () => void; busy?: boolean; label?: string }) {
  return (
    <button className="btn small" onClick={onClick} disabled={busy}>
      <Icon name="refresh" size={15} />
      {busy ? "Refreshing…" : label}
    </button>
  );
}
