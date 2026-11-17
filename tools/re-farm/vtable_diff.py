#!/usr/bin/env python3
"""
vtable_diff.py — Automated Mach-O OSMetaClass & Vtable Diff Indexer (S3.1.4)

Indexes demangled `llvm-nm -C` output from macOS kexts/frameworks (such as
NVDAResmanWeb, GeForceWeb, IOGraphicsFamily, and IOAcceleratorFamily2) into a
searchable JSON report of classes, methods, and external KPI dependencies.
"""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path
from typing import Any


def parse_nm_dump(lines: list[str]) -> dict[str, Any]:
    vtables: list[str] = []
    classes: dict[str, list[str]] = {}
    imports: list[str] = []

    for line in lines:
        s = line.strip()
        if not s:
            continue
        if s.startswith("U "):
            imports.append(s[2:].strip())
            continue
        parts = s.split(None, 2)
        if len(parts) < 3:
            continue
        sym_type, sym_name = parts[1], parts[2]
        if sym_name.startswith("vtable for "):
            vtables.append(sym_name.removeprefix("vtable for ").strip())
        elif sym_type in ("T", "t") and "::" in sym_name:
            cls = sym_name.split("::", 1)[0]
            classes.setdefault(cls, []).append(sym_name)

    return {
        "vtable_count": len(vtables),
        "vtables": sorted(set(vtables)),
        "class_count": len(classes),
        "classes": {k: sorted(set(v)) for k, v in sorted(classes.items())},
        "import_count": len(set(imports)),
        "imports": sorted(set(imports)),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Diff/Index llvm-nm -C dumps for IOKit vtables")
    parser.add_argument("dump_file", type=Path, help="Path to text file containing `llvm-nm -C` output")
    parser.add_argument("-o", "--output", type=Path, help="Optional JSON output file")
    args = parser.parse_args()

    lines = args.dump_file.read_text(encoding="utf-8", errors="replace").splitlines()
    report = parse_nm_dump(lines)
    rendered = json.dumps(report, indent=2)
    if args.output:
        args.output.write_text(rendered + "\n", encoding="utf-8")
        print(f"[✓] Indexed {report['class_count']} classes and {report['vtable_count']} vtables -> {args.output}")
    else:
        print(rendered)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
