#!/usr/bin/env python3
"""
track.py — Git-Native & Forgejo Progress Tracker for opendarwin-boot

Tracks all Milestones (M0-M11), Engineering Tasks, and the
15-point TU116 Hardware Bring-Up Matrix in `tasks.json`, and automatically
regenerates `PROGRESS.md` when tasks or hardware items are updated.

Usage:
  python3 scripts/track.py status
  python3 scripts/track.py tasks [--milestone M0]
  python3 scripts/track.py done M0.1 --note "Dynamic VFIO toggle verified on pve"
  python3 scripts/track.py hw BAR0 --linux pass --macos pass --note "PMC_BOOT_0=0x168000a1"
"""

import argparse
import datetime
import json
from pathlib import Path

ROOT_DIR = Path(__file__).resolve().parent.parent
TASKS_FILE = ROOT_DIR / "tasks.json"
PROGRESS_FILE = ROOT_DIR / "PROGRESS.md"


def load_data() -> dict:
    return json.loads(TASKS_FILE.read_text(encoding="utf-8"))


def save_data(data: dict):
    data["last_updated"] = datetime.date.today().isoformat()
    TASKS_FILE.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    render_progress_md(data)


def render_progress_md(data: dict):
    lines = [
        "# Project Progress & Bring-Up Tracker (`opendarwin-boot`)",
        "",
        f"> **Last Updated:** {data['last_updated']}",
        f"> **Current Active Milestone:** **{data['active_milestone']}**",
        f"> **Repository URL:** `https://github.com/naryzach/opendarwin-boot` (`https://github.com/naryzach/opendarwin-boot`)",
        "",
        "---",
        "",
        "## 1. Milestone Progress Dashboard",
        "",
        "| ID | Milestone | Target Weeks | Tasks Done | Progress | Status |",
        "| :--- | :--- | :---: | :---: | :---: | :--- |",
    ]

    total_tasks = 0
    total_done = 0
    for ms in data["milestones"]:
        mid = ms["id"]
        tasks = [t for t in data["tasks"] if t["milestone"] == mid]
        done = sum(1 for t in tasks if t["status"] == "done")
        count = len(tasks)
        total_tasks += count
        total_done += done
        pct = int((done / count) * 100) if count else 0
        bar = "█" * (pct // 10) + "░" * (10 - (pct // 10))
        if done == count and count > 0:
            state = "✅ Complete"
        elif done > 0 or ms["status"] == "in_progress":
            state = "🟡 In Progress"
        else:
            state = "⚪ Planned"
        lines.append(
            f"| **{mid}** | {ms['title']} | {ms['weeks']} | `{done} / {count}` | `{bar} {pct}%` | {state} |"
        )

    overall_pct = int((total_done / total_tasks) * 100) if total_tasks else 0
    lines.extend([
        "",
        f"**Overall Completion:** `{total_done} / {total_tasks}` tasks (`{overall_pct}%`)",
        "",
        "---",
        "",
        "## 2. Detailed Milestone Task Checklist",
        "",
    ])

    for ms in data["milestones"]:
        mid = ms["id"]
        lines.append(f"### {mid}: {ms['title']} ({ms['weeks']})")
        lines.append(f"*Exit Gate:* {ms['gate']}")
        lines.append("")
        for t in [x for x in data["tasks"] if x["milestone"] == mid]:
            chk = "x" if t["status"] == "done" else " "
            note = f" — *{t['note']}*" if t.get("note") else ""
            lines.append(f"- [{chk}] **`{t['id']}`** {t['title']}{note}")
        lines.append("")

    lines.extend([
        "---",
        "",
        "## 3. Hardware Bring-Up Verification Matrix (`TU116` / GTX 1660 Ti)",
        "",
        "| Key | Subsystem | Register / Class / Firmware | Linux VFIO | macOS XNU (`NVDATuring`) | Notes / Verification |",
        "| :--- | :--- | :--- | :---: | :---: | :--- |",
    ])

    badge = {"pending": "⬜ Pending", "wip": "🟡 WIP", "pass": "✅ Pass", "fail": "❌ Fail"}
    for hw in data["hardware_matrix"]:
        l_state = badge.get(hw["linux"], hw["linux"])
        m_state = badge.get(hw["macos"], hw["macos"])
        lines.append(
            f"| `{hw['key']}` | **{hw['subsystem']}** | `{hw['target']}` | {l_state} | {m_state} | {hw['notes']} |"
        )

    lines.extend([
        "",
        "---",
        "",
        "## 4. CLI Progress Tracking Commands",
        "",
        "Update tasks and hardware bring-up status from any workstation using `scripts/track.py` (automatically updates `tasks.json` and regenerates `PROGRESS.md`):",
        "",
        "```bash",
        "# Show live milestone & task summary:",
        "python3 scripts/track.py status",
        "",
        "# List all tasks (or filter by milestone M0..M6):",
        "python3 scripts/track.py tasks --milestone M0",
        "",
        "# Mark a task as completed with a verification note:",
        "python3 scripts/track.py done M0.1 --note \"Bound 10de:2182 and 10de:1aeb to vfio-pci on pve\"",
        "",
        "# Update a hardware matrix row:",
        "python3 scripts/track.py hw BAR0 --linux pass --macos pass --note \"PMC_BOOT_0 = 0x168000a1 verified\"",
        "```",
        "",
        "---",
        "",
        "## 5. Engineering Log",
        "",
    ])

    for entry in data.get("logs", []):
        lines.append(f"### {entry['date']} — {entry['title']}")
        for bullet in entry["items"]:
            lines.append(f"- {bullet}")
        lines.append("")

    PROGRESS_FILE.write_text("\n".join(lines), encoding="utf-8")


def cmd_status(_args):
    data = load_data()
    print(f"\n=== opendarwin-boot Milestone Status (Updated: {data['last_updated']}) ===\n")
    print(f"{'ID':<4} {'Milestone':<52} {'Weeks':<11} {'Progress':<12} {'Bar'}")
    print("-" * 96)
    total_done = 0
    total_all = 0
    for ms in data["milestones"]:
        mid = ms["id"]
        tasks = [t for t in data["tasks"] if t["milestone"] == mid]
        done = sum(1 for t in tasks if t["status"] == "done")
        cnt = len(tasks)
        total_done += done
        total_all += cnt
        pct = int((done / cnt) * 100) if cnt else 0
        bar = "█" * (pct // 10) + "░" * (10 - (pct // 10))
        print(f"{mid:<4} {ms['title'][:50]:<52} {ms['weeks']:<11} {done}/{cnt:<2} ({pct:>3}%)  [{bar}]")
    gpct = int((total_done / total_all) * 100) if total_all else 0
    print("-" * 96)
    print(f"Total Tasks Completed: {total_done} / {total_all} ({gpct}%)\n")


def cmd_tasks(args):
    data = load_data()
    print()
    for t in data["tasks"]:
        if args.milestone and t["milestone"].lower() != args.milestone.lower():
            continue
        icon = "✅" if t["status"] == "done" else ("🟡" if t["status"] == "in_progress" else "⬜")
        note = f" ({t['note']})" if t.get("note") else ""
        print(f"  {icon} [{t['id']}] {t['title']}{note}")
    print()


def cmd_done(args):
    data = load_data()
    for t in data["tasks"]:
        if t["id"].lower() == args.task_id.lower():
            t["status"] = args.state
            if args.note:
                t["note"] = args.note
            save_data(data)
            print(f"[✓] Updated {t['id']} -> {args.state} and regenerated PROGRESS.md")
            return
    raise SystemExit(f"Task ID '{args.task_id}' not found.")


def cmd_hw(args):
    data = load_data()
    for hw in data["hardware_matrix"]:
        if hw["key"].lower() == args.key.lower():
            if args.linux:
                hw["linux"] = args.linux
            if args.macos:
                hw["macos"] = args.macos
            if args.note:
                hw["notes"] = args.note
            save_data(data)
            print(f"[✓] Updated hardware row '{hw['key']}' and regenerated PROGRESS.md")
            return
    raise SystemExit(f"Hardware key '{args.key}' not found.")


def main():
    parser = argparse.ArgumentParser(description="opendarwin-boot Progress Tracker")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_status = sub.add_parser("status", help="Show milestone completion summary")
    p_status.set_defaults(func=cmd_status)

    p_render = sub.add_parser("render", help="Regenerate PROGRESS.md from tasks.json")
    p_render.set_defaults(func=lambda _a: (render_progress_md(load_data()), print("[✓] Regenerated PROGRESS.md")))

    p_tasks = sub.add_parser("tasks", help="List tasks")
    p_tasks.add_argument("--milestone", "-m", help="Filter by milestone ID (M0..M6)")
    p_tasks.set_defaults(func=cmd_tasks)

    p_done = sub.add_parser("done", help="Mark a task done/in_progress/todo")
    p_done.add_argument("task_id", help="Task ID (e.g. M0.1)")
    p_done.add_argument("--state", default="done", choices=["todo", "in_progress", "done"])
    p_done.add_argument("--note", "-n", help="Verification note")
    p_done.set_defaults(func=cmd_done)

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
