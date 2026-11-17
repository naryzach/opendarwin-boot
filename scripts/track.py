#!/usr/bin/env python3
"""
track.py — CLI Progress & Milestone Tracker for nv-turing-macos

Queries and updates Milestones and Issues on the homelab Forgejo instance
(default: https://git.example.com/api/v1/repos/user/nv-turing-macos).

Usage:
  python3 scripts/track.py status
  python3 scripts/track.py issues [--milestone M0]
  python3 scripts/track.py close <issue_number> [--comment "Verified on pve"]
"""

import argparse
import json
import os
import sys
import urllib.request
import urllib.error

DEFAULT_URLS = [
    os.environ.get("FORGEJO_URL", "").rstrip("/"),
    "http://192.168.1.32:3000",
    "https://git.example.com",
]
REPO = os.environ.get("FORGEJO_REPO", "user/nv-turing-macos")
TOKEN = os.environ.get("FORGEJO_TOKEN", "")


def api_request(path: str, method: str = "GET", payload: dict | None = None):
    headers = {"Accept": "application/json"}
    if TOKEN:
        headers["Authorization"] = f"token {TOKEN}"
    data = None
    if payload is not None:
        data = json.dumps(payload).encode("utf-8")
        headers["Content-Type"] = "application/json"

    last_err = None
    for base in [u for u in DEFAULT_URLS if u]:
        url = f"{base}/api/v1/repos/{REPO}{path}"
        req = urllib.request.Request(url, data=data, headers=headers, method=method)
        try:
            with urllib.request.urlopen(req, timeout=5) as resp:
                return json.loads(resp.read().decode("utf-8"))
        except Exception as e:
            last_err = e
            continue
    raise RuntimeError(f"Could not reach Forgejo API ({last_err})")


def cmd_status(_args):
    milestones = api_request("/milestones?state=all&limit=50")
    milestones.sort(key=lambda m: m.get("id", 0))
    print(f"\n=== nv-turing-macos Milestone Status ({REPO}) ===\n")
    print(f"{'ID':<4} {'Milestone':<56} {'Progress':<12} {'Bar'}")
    print("-" * 92)
    total_open = 0
    total_closed = 0
    for m in milestones:
        open_i = m.get("open_issues", 0)
        closed_i = m.get("closed_issues", 0)
        total = open_i + closed_i
        total_open += open_i
        total_closed += closed_i
        pct = int((closed_i / total) * 100) if total else 0
        filled = pct // 10
        bar = "█" * filled + "░" * (10 - filled)
        title = m.get("title", "")[:54]
        print(f"#{m['id']:<3} {title:<56} {closed_i}/{total:<2} ({pct:>3}%)  [{bar}]")
    grand = total_open + total_closed
    gpct = int((total_closed / grand) * 100) if grand else 0
    print("-" * 92)
    print(f"Total Tasks Completed: {total_closed} / {grand} ({gpct}%)\n")


def cmd_issues(args):
    issues = api_request("/issues?state=all&type=issues&limit=100")
    issues.sort(key=lambda i: i.get("number", 0))
    print(f"\n=== nv-turing-macos Task Issues ({len(issues)} total) ===\n")
    for issue in issues:
        ms = (issue.get("milestone") or {}).get("title", "No Milestone")
        if args.milestone and args.milestone.lower() not in ms.lower():
            continue
        state = "✅ DONE" if issue.get("state") == "closed" else "⬜ OPEN"
        num = issue.get("number")
        title = issue.get("title")
        print(f"  #{num:<3} [{state}] {title}  ({ms.split(':')[0]})")
    print()


def cmd_close(args):
    if not TOKEN:
        print("Error: Set FORGEJO_TOKEN=<token> to modify issues.", file=sys.stderr)
        sys.exit(1)
    if args.comment:
        api_request(f"/issues/{args.issue}/comments", method="POST", payload={"body": args.comment})
    res = api_request(f"/issues/{args.issue}", method="PATCH", payload={"state": "closed"})
    print(f"[✓] Closed Issue #{res['number']}: {res['title']}")


def main():
    parser = argparse.ArgumentParser(description="Track nv-turing-macos progress on Forgejo")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_status = sub.add_parser("status", help="Show milestone completion summary")
    p_status.set_defaults(func=cmd_status)

    p_issues = sub.add_parser("issues", help="List all task issues")
    p_issues.add_argument("--milestone", "-m", help="Filter by milestone prefix (e.g. M0, M1)")
    p_issues.set_defaults(func=cmd_issues)

    p_close = sub.add_parser("close", help="Close an issue with an optional verification comment")
    p_close.add_argument("issue", type=int, help="Issue number")
    p_close.add_argument("--comment", "-c", help="Verification comment to post before closing")
    p_close.set_defaults(func=cmd_close)

    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
