#!/usr/bin/env python3
"""
track.py — Flexible Hierarchical Master Plan & Timeline Tracker for opendarwin-boot

Manages:
  - 4 Long-Term Strategic Pillars (L1 - L4)
  - 16 Medium-Term Subplans / Milestones (M1.1 - M4.4)
  - Short-Term Engineering Goals (S1.1.1 - S4.4.1) with kickoff steps, hurdles & mitigations
  - 15-Point Hardware Bring-Up Matrix (TU116 / GTX 1660 Ti)
  - Dynamic timeline scheduling, task additions, and engineering logs

Usage:
  python scripts/track.py status
  python scripts/track.py tasks [--pillar L1] [--milestone M2.1] [--verbose]
  python scripts/track.py done S1.1.1 --state in_progress --note "Rust odb-probe crate initialized"
  python scripts/track.py schedule M2.1 --weeks "Weeks 3-18" --target-date 2027-03-23 --reason "Aligned with Monterey VM bringup"
  python scripts/track.py schedule S2.1.1 --shift-days 7 --reason "Added VBIOS shadow RAMIN fallback"
  python scripts/track.py add-task --id S1.1.4 --milestone M1.1 --title "Add Thunderbolt controller probe" --weeks "Week 4" --kickoff "Query SetupAPI USB4 class"
  python scripts/track.py hurdle S2.1.2 --issue "Falcon WPR2 alignment" --mitigation "Diff BAR0 trace against Linux nvidia-open"
  python scripts/track.py hw BAR0 --linux pass --macos pass --note "PMC_BOOT_0=0x168000a1"
  python scripts/track.py render
"""

from __future__ import annotations

import argparse
import datetime
import json
import sys
from pathlib import Path
from typing import Any

ROOT_DIR = Path(__file__).resolve().parent.parent
TASKS_FILE = ROOT_DIR / "tasks.json"
PROGRESS_FILE = ROOT_DIR / "PROGRESS.md"


def load_data() -> dict[str, Any]:
    return json.loads(TASKS_FILE.read_text(encoding="utf-8"))


def save_data(data: dict[str, Any], log_title: str | None = None, log_item: str | None = None) -> None:
    today = datetime.date.today().isoformat()
    data["last_updated"] = today
    if log_title and log_item:
        logs = data.setdefault("logs", [])
        if logs and logs[-1].get("date") == today and logs[-1].get("title") == log_title:
            logs[-1]["items"].append(log_item)
        else:
            logs.append({"date": today, "title": log_title, "items": [log_item]})
    TASKS_FILE.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    render_progress_md(data)


def _bar(pct: int) -> str:
    filled = max(0, min(10, pct // 10))
    return "█" * filled + "░" * (10 - filled)


def render_progress_md(data: dict[str, Any]) -> None:
    lines = [
        "# Project Progress, Flexible Timeline & Bring-Up Tracker (`opendarwin-boot`)",
        "",
        f"> **Last Updated:** {data['last_updated']}",
        f"> **Current Active Focus:** **{data['active_milestone']}**",
        f"> **Master Plan Reference:** [`docs/MASTER_PLAN.md`](./docs/MASTER_PLAN.md)",
        f"> **Repository URL:** `https://git.naryzach.com/user/opendarwin-boot`",
        "",
        "---",
        "",
        "## 1. Long-Term Strategic Pillars (`L1`–`L4`)",
        "",
        "| Pillar | Strategic Goal | Subplans | Short-Term Goals Done | Progress |",
        "| :--- | :--- | :---: | :---: | :---: |",
    ]

    pillars = data.get("pillars", [])
    milestones = data.get("milestones", [])
    tasks = data.get("tasks", [])

    for p in pillars:
        pid = p["id"]
        p_ms = [m for m in milestones if m.get("pillar") == pid]
        p_tasks = [t for t in tasks if t.get("pillar") == pid]
        done = sum(1 for t in p_tasks if t["status"] == "done")
        cnt = len(p_tasks)
        pct = int((done / cnt) * 100) if cnt else 0
        lines.append(
            f"| **{pid}** | **{p['title']}**<br>_{p['summary']}_ | `{len(p_ms)}` | `{done} / {cnt}` | `{_bar(pct)} {pct}%` |"
        )

    lines.extend([
        "",
        "---",
        "",
        "## 2. Medium-Term Subplans & Flexible Timeline Dashboard (`M1.1`–`M4.4`)",
        "",
        "| ID | Pillar | Medium-Term Subplan | Target Window | Target Date | Tasks | Progress | Status |",
        "| :--- | :---: | :--- | :---: | :---: | :---: | :---: | :--- |",
    ])

    total_tasks = len(tasks)
    total_done = sum(1 for t in tasks if t["status"] == "done")
    total_wip = sum(1 for t in tasks if t["status"] == "in_progress")

    for ms in milestones:
        mid = ms["id"]
        m_tasks = [t for t in tasks if t["milestone"] == mid]
        done = sum(1 for t in m_tasks if t["status"] == "done")
        wip = sum(1 for t in m_tasks if t["status"] == "in_progress")
        cnt = len(m_tasks)
        pct = int((done / cnt) * 100) if cnt else 0
        if done == cnt and cnt > 0:
            state = "✅ Complete"
        elif done > 0 or wip > 0 or ms.get("status") == "in_progress":
            state = "🟡 In Progress"
        elif ms.get("status") == "blocked":
            state = "🔴 Blocked"
        else:
            state = "⚪ Planned"
        tdate = ms.get("target_date", "TBD")
        lines.append(
            f"| **{mid}** | `{ms.get('pillar', '-')}` | {ms['title']} | {ms['weeks']} | `{tdate}` | `{done}/{cnt}` | `{_bar(pct)} {pct}%` | {state} |"
        )

    overall_pct = int((total_done / total_tasks) * 100) if total_tasks else 0
    lines.extend([
        "",
        f"**Overall Short-Term Goal Completion:** `{total_done} / {total_tasks}` done (`{overall_pct}%`), `{total_wip}` actively in progress",
        "",
        "---",
        "",
        "## 3. Detailed Short-Term Engineering Goals, Kickoffs & Hurdles",
        "",
    ])

    for p in pillars:
        pid = p["id"]
        lines.append(f"### {pid}: {p['title']}")
        lines.append("")
        for ms in [m for m in milestones if m.get("pillar") == pid]:
            mid = ms["id"]
            lines.append(f"#### {mid} — {ms['title']} ({ms['weeks']} | Target: `{ms.get('target_date', 'TBD')}`)")
            lines.append(f"*Exit Gate:* {ms['gate']}")
            lines.append("")
            for t in [x for x in tasks if x["milestone"] == mid]:
                chk = "x" if t["status"] == "done" else ("-" if t["status"] == "in_progress" else " ")
                badge = "✅" if t["status"] == "done" else ("🟡" if t["status"] == "in_progress" else ("🔴" if t["status"] == "blocked" else "⬜"))
                t_win = f" `[{t.get('weeks', '')} -> {t.get('target_date', 'TBD')}]`" if t.get("weeks") or t.get("target_date") else ""
                note = f" — *{t['note']}*" if t.get("note") else ""
                lines.append(f"- [{chk}] {badge} **`{t['id']}`** {t['title']}{t_win}{note}")
                if t.get("kickoff"):
                    lines.append(f"  - **Kickoff:** {t['kickoff']}")
                for h in t.get("hurdles", []):
                    lines.append(f"  - **Hurdle:** *{h['issue']}* → **Mitigation:** {h['mitigation']}")
            lines.append("")

    lines.extend([
        "---",
        "",
        "## 4. Hardware Bring-Up Verification Matrix (`TU116` / GTX 1660 Ti)",
        "",
        "| Key | Subsystem | Register / Class / Firmware | Linux VFIO | macOS XNU (`NVDATuring`) | Notes / Verification |",
        "| :--- | :--- | :--- | :---: | :---: | :--- |",
    ])

    hw_badge = {"pending": "⬜ Pending", "wip": "🟡 WIP", "pass": "✅ Pass", "fail": "❌ Fail"}
    for hw in data.get("hardware_matrix", []):
        l_state = hw_badge.get(hw["linux"], hw["linux"])
        m_state = hw_badge.get(hw["macos"], hw["macos"])
        lines.append(
            f"| `{hw['key']}` | **{hw['subsystem']}** | `{hw['target']}` | {l_state} | {m_state} | {hw['notes']} |"
        )

    lines.extend([
        "",
        "---",
        "",
        "## 5. Flexible CLI Progress & Timeline Commands",
        "",
        "```bash",
        "# Show live pillar, subplan & timeline summary:",
        "python scripts/track.py status",
        "",
        "# Inspect short-term goals with kickoff steps and hurdles:",
        "python scripts/track.py tasks --pillar L1 --verbose",
        "",
        "# Mark a short-term goal done / in_progress / blocked:",
        "python scripts/track.py done S1.1.1 --state in_progress --note \"Initialized crates/odb-probe\"",
        "",
        "# Dynamically adjust or shift a subplan or task timeline:",
        "python scripts/track.py schedule S2.1.2 --shift-days 7 --reason \"Added differential MMIO trace step\"",
        "",
        "# Add a newly realized short-term goal on the fly:",
        "python scripts/track.py add-task --id S1.1.4 --milestone M1.1 --title \"USB4/Thunderbolt topology probe\" --weeks \"Week 4\"",
        "",
        "# Log a newly discovered hurdle and mitigation strategy:",
        "python scripts/track.py hurdle S2.1.2 --issue \"WPR2 alignment\" --mitigation \"Match Linux nvidia-open BAR0 trace\"",
        "```",
        "",
        "---",
        "",
        "## 6. Engineering & Schedule Log",
        "",
    ])

    for entry in data.get("logs", []):
        lines.append(f"### {entry['date']} — {entry['title']}")
        for bullet in entry["items"]:
            lines.append(f"- {bullet}")
        lines.append("")

    PROGRESS_FILE.write_text("\n".join(lines), encoding="utf-8")


def cmd_status(_args: argparse.Namespace) -> None:
    data = load_data()
    print(f"\n=== opendarwin-boot Master Plan Status (Updated: {data['last_updated']}) ===\n")
    pillars = data.get("pillars", [])
    milestones = data.get("milestones", [])
    tasks = data.get("tasks", [])

    if pillars:
        print(f"{'Pillar':<6} {'Strategic Track':<58} {'Done':<10} {'Progress'}")
        print("-" * 96)
        for p in pillars:
            pid = p["id"]
            pt = [t for t in tasks if t.get("pillar") == pid]
            done = sum(1 for t in pt if t["status"] == "done")
            wip = sum(1 for t in pt if t["status"] == "in_progress")
            cnt = len(pt)
            pct = int((done / cnt) * 100) if cnt else 0
            print(f"{pid:<6} {p['title'][:56]:<58} {done}/{cnt:<2} ({wip}w) [{_bar(pct)}] {pct:>3}%")
        print()

    print(f"{'ID':<6} {'Pil':<4} {'Medium-Term Subplan':<44} {'Window':<12} {'Target':<11} {'Done':<7} {'Bar'}")
    print("-" * 102)
    total_done = 0
    total_all = 0
    for ms in milestones:
        mid = ms["id"]
        m_tasks = [t for t in tasks if t["milestone"] == mid]
        done = sum(1 for t in m_tasks if t["status"] == "done")
        cnt = len(m_tasks)
        total_done += done
        total_all += cnt
        pct = int((done / cnt) * 100) if cnt else 0
        tdate = ms.get("target_date", "TBD")
        print(
            f"{mid:<6} {ms.get('pillar', '-'):<4} {ms['title'][:42]:<44} {ms['weeks'][:11]:<12} {tdate:<11} {done}/{cnt:<4} [{_bar(pct)}] {pct:>3}%"
        )
    gpct = int((total_done / total_all) * 100) if total_all else 0
    print("-" * 102)
    print(f"Total Short-Term Goals Completed: {total_done} / {total_all} ({gpct}%)\n")


def cmd_tasks(args: argparse.Namespace) -> None:
    data = load_data()
    print()
    for t in data["tasks"]:
        if args.pillar and t.get("pillar", "").lower() != args.pillar.lower():
            continue
        if args.milestone and t["milestone"].lower() != args.milestone.lower():
            continue
        icon = "✅" if t["status"] == "done" else ("🟡" if t["status"] == "in_progress" else ("🔴" if t["status"] == "blocked" else "⬜"))
        sched = f" [{t.get('weeks', '')} | {t.get('target_date', 'TBD')}]" if t.get("weeks") or t.get("target_date") else ""
        note = f" — {t['note']}" if t.get("note") else ""
        print(f"  {icon} [{t['id']}] ({t['milestone']}){sched} {t['title']}{note}")
        if args.verbose:
            if t.get("kickoff"):
                print(f"       Kickoff: {t['kickoff']}")
            for h in t.get("hurdles", []):
                print(f"       Hurdle:  {h['issue']} -> {h['mitigation']}")
    print()


def cmd_done(args: argparse.Namespace) -> None:
    data = load_data()
    for t in data["tasks"]:
        if t["id"].lower() == args.task_id.lower():
            t["status"] = args.state
            if args.note:
                t["note"] = args.note
            save_data(data, "Task Progress Update", f"`{t['id']}` marked `{args.state}`" + (f": {args.note}" if args.note else ""))
            print(f"[✓] Updated {t['id']} -> {args.state} and regenerated PROGRESS.md")
            return
    raise SystemExit(f"Task ID '{args.task_id}' not found.")


def cmd_schedule(args: argparse.Namespace) -> None:
    data = load_data()
    target_obj = None
    for coll in (data.get("milestones", []), data.get("tasks", [])):
        for item in coll:
            if item["id"].lower() == args.item_id.lower():
                target_obj = item
                break
        if target_obj:
            break
    if not target_obj:
        raise SystemExit(f"Milestone or Task ID '{args.item_id}' not found.")

    changes = []
    if args.weeks:
        old_w = target_obj.get("weeks", "TBD")
        target_obj["weeks"] = args.weeks
        changes.append(f"window `{old_w}` -> `{args.weeks}`")
    if args.target_date:
        old_d = target_obj.get("target_date", "TBD")
        target_obj["target_date"] = args.target_date
        changes.append(f"target_date `{old_d}` -> `{args.target_date}`")
    if args.shift_days is not None:
        cur_d = target_obj.get("target_date")
        base = datetime.date.fromisoformat(cur_d) if cur_d and cur_d != "TBD" else datetime.date.today()
        new_d = (base + datetime.timedelta(days=args.shift_days)).isoformat()
        target_obj["target_date"] = new_d
        changes.append(f"shifted by {args.shift_days:+d}d -> `{new_d}`")

    reason_str = f" (Reason: {args.reason})" if args.reason else ""
    summary = f"Rescheduled `{target_obj['id']}`: {', '.join(changes)}{reason_str}"
    save_data(data, "Schedule & Timeline Update", summary)
    print(f"[✓] {summary}")


def cmd_add_task(args: argparse.Namespace) -> None:
    data = load_data()
    if any(t["id"].lower() == args.id.lower() for t in data["tasks"]):
        raise SystemExit(f"Task ID '{args.id}' already exists.")
    ms = next((m for m in data["milestones"] if m["id"].lower() == args.milestone.lower()), None)
    if not ms:
        raise SystemExit(f"Milestone '{args.milestone}' not found.")

    new_task = {
        "id": args.id,
        "milestone": ms["id"],
        "pillar": ms.get("pillar", "L1"),
        "title": args.title,
        "status": args.state,
        "weeks": args.weeks or ms.get("weeks", "TBD"),
        "target_date": args.target_date or ms.get("target_date", "TBD"),
        "depends_on": [x.strip() for x in args.depends_on.split(",") if x.strip()] if args.depends_on else [],
        "kickoff": args.kickoff or "",
        "hurdles": [],
        "note": args.note or "",
    }
    data["tasks"].append(new_task)
    save_data(data, "Plan Expansion", f"Added short-term goal `{new_task['id']}` ({new_task['milestone']}): {new_task['title']}")
    print(f"[✓] Added task {new_task['id']} under {new_task['milestone']} and regenerated PROGRESS.md")


def cmd_hurdle(args: argparse.Namespace) -> None:
    data = load_data()
    for t in data["tasks"]:
        if t["id"].lower() == args.task_id.lower():
            t.setdefault("hurdles", []).append({"issue": args.issue, "mitigation": args.mitigation})
            save_data(data, "Hurdle & Mitigation Logged", f"`{t['id']}` — Hurdle: *{args.issue}* | Mitigation: {args.mitigation}")
            print(f"[✓] Added hurdle & mitigation to {t['id']} and regenerated PROGRESS.md")
            return
    raise SystemExit(f"Task ID '{args.task_id}' not found.")


def cmd_hw(args: argparse.Namespace) -> None:
    data = load_data()
    for hw in data["hardware_matrix"]:
        if hw["key"].lower() == args.key.lower():
            if args.linux:
                hw["linux"] = args.linux
            if args.macos:
                hw["macos"] = args.macos
            if args.note:
                hw["notes"] = args.note
            save_data(data, "Hardware Bring-Up Update", f"Updated `{hw['key']}` (linux={hw['linux']}, macos={hw['macos']})")
            print(f"[✓] Updated hardware row '{hw['key']}' and regenerated PROGRESS.md")
            return
    raise SystemExit(f"Hardware key '{args.key}' not found.")


def main() -> None:
    # Windows consoles default to a code page that can't print the progress bars
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description="opendarwin-boot Hierarchical Plan & Timeline Tracker")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_status = sub.add_parser("status", help="Show pillar & subplan completion summary")
    p_status.set_defaults(func=cmd_status)

    p_render = sub.add_parser("render", help="Regenerate PROGRESS.md from tasks.json")
    p_render.set_defaults(func=lambda _a: (render_progress_md(load_data()), print("[✓] Regenerated PROGRESS.md")))

    p_tasks = sub.add_parser("tasks", help="List short-term goals")
    p_tasks.add_argument("--pillar", "-p", help="Filter by Long-Term Pillar ID (L1..L4)")
    p_tasks.add_argument("--milestone", "-m", help="Filter by Medium-Term Subplan ID (e.g. M1.1, M2.1)")
    p_tasks.add_argument("--verbose", "-v", action="store_true", help="Show kickoff steps and hurdles/mitigations")
    p_tasks.set_defaults(func=cmd_tasks)

    p_done = sub.add_parser("done", help="Mark a task done/in_progress/blocked/todo")
    p_done.add_argument("task_id", help="Task ID (e.g. S1.1.1)")
    p_done.add_argument("--state", default="done", choices=["todo", "in_progress", "blocked", "done"])
    p_done.add_argument("--note", "-n", help="Verification or progress note")
    p_done.set_defaults(func=cmd_done)

    p_sched = sub.add_parser("schedule", help="Update or shift timeline for a subplan or task")
    p_sched.add_argument("item_id", help="Subplan or Task ID (e.g. M2.1 or S2.1.2)")
    p_sched.add_argument("--weeks", "-w", help="New target window label (e.g. 'Weeks 4-8')")
    p_sched.add_argument("--target-date", "-d", help="New ISO target date (YYYY-MM-DD)")
    p_sched.add_argument("--shift-days", type=int, help="Shift existing target_date by +/- N days")
    p_sched.add_argument("--reason", "-r", help="Reason for timeline adjustment")
    p_sched.set_defaults(func=cmd_schedule)

    p_add = sub.add_parser("add-task", help="Add a newly discovered short-term goal")
    p_add.add_argument("--id", required=True, help="New Task ID (e.g. S1.1.4)")
    p_add.add_argument("--milestone", "-m", required=True, help="Parent Medium-Term Subplan ID (e.g. M1.1)")
    p_add.add_argument("--title", "-t", required=True, help="Task title")
    p_add.add_argument("--state", default="todo", choices=["todo", "in_progress", "blocked", "done"])
    p_add.add_argument("--weeks", "-w", help="Target window")
    p_add.add_argument("--target-date", "-d", help="Target ISO date (YYYY-MM-DD)")
    p_add.add_argument("--depends-on", help="Comma-separated dependency IDs")
    p_add.add_argument("--kickoff", "-k", help="Day-1 kickoff step")
    p_add.add_argument("--note", "-n", help="Initial note")
    p_add.set_defaults(func=cmd_add_task)

    p_hurdle = sub.add_parser("hurdle", help="Record an anticipated or encountered hurdle & mitigation")
    p_hurdle.add_argument("task_id", help="Task ID (e.g. S2.1.2)")
    p_hurdle.add_argument("--issue", "-i", required=True, help="Hurdle description")
    p_hurdle.add_argument("--mitigation", "-m", required=True, help="Concrete mitigation action")
    p_hurdle.set_defaults(func=cmd_hurdle)

    p_hw = sub.add_parser("hw", help="Update a hardware verification matrix row")
    p_hw.add_argument("key", help="Subsystem key (e.g. PCIE, BAR0, GSP, NVDISP)")
    p_hw.add_argument("--linux", choices=["pending", "wip", "pass", "fail"])
    p_hw.add_argument("--macos", choices=["pending", "wip", "pass", "fail"])
    p_hw.add_argument("--note", "-n", help="Verification note")
    p_hw.set_defaults(func=cmd_hw)

    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
