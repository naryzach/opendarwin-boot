#!/usr/bin/env python3
"""
odb_probe.py — Cross-Platform Hardware Telemetry Collector (M8.1 Prototype)

Collects host CPU, PCIe (GPUs, NICs, Audio, NVMe, USB), SMBIOS, firmware/UEFI,
and display metadata into a canonical `HardwareProfile.json` for OpenDarwinBoot.
Works on Windows and Linux without requiring an existing macOS machine.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
import platform
import re
import subprocess
import sys
from pathlib import Path
from typing import Any


def _run_powershell_json(script: str) -> Any:
    cmd = [
        "powershell",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        f"$ProgressPreference='SilentlyContinue'; {script} | ConvertTo-Json -Depth 5",
    ]
    res = subprocess.run(cmd, capture_output=True, text=True, check=False)
    if res.returncode != 0 or not res.stdout.strip():
        return None
    try:
        return json.loads(res.stdout)
    except json.JSONDecodeError:
        return None


def _parse_pci_ids(pnp_id: str) -> dict[str, str | None]:
    ven = re.search(r"VEN_([0-9A-Fa-f]{4})", pnp_id or "")
    dev = re.search(r"DEV_([0-9A-Fa-f]{4})", pnp_id or "")
    sub = re.search(r"SUBSYS_([0-9A-Fa-f]{8})", pnp_id or "")
    rev = re.search(r"REV_([0-9A-Fa-f]{2})", pnp_id or "")
    return {
        "vendor_id": f"0x{ven.group(1).lower()}" if ven else None,
        "device_id": f"0x{dev.group(1).lower()}" if dev else None,
        "subsystem_id": f"0x{sub.group(1).lower()}" if sub else None,
        "revision_id": f"0x{rev.group(1).lower()}" if rev else None,
    }


def _collect_windows() -> dict[str, Any]:
    cpu_raw = _run_powershell_json(
        "Get-CimInstance Win32_Processor | Select-Object Name,Manufacturer,Architecture,NumberOfCores,NumberOfLogicalProcessors,MaxClockSpeed,ProcessorId"
    )
    if isinstance(cpu_raw, dict):
        cpu_raw = [cpu_raw]

    board_raw = _run_powershell_json(
        "Get-CimInstance Win32_BaseBoard | Select-Object Manufacturer,Product,Version"
    )
    bios_raw = _run_powershell_json(
        "Get-CimInstance Win32_BIOS | Select-Object Manufacturer,SMBIOSBIOSVersion,ReleaseDate"
    )
    cs_raw = _run_powershell_json(
        "Get-CimInstance Win32_ComputerSystem | Select-Object Manufacturer,Model,TotalPhysicalMemory"
    )
    gpu_raw = _run_powershell_json(
        "Get-CimInstance Win32_VideoController | Select-Object Name,PNPDeviceID,AdapterRAM,DriverVersion,CurrentHorizontalResolution,CurrentVerticalResolution"
    )
    if isinstance(gpu_raw, dict):
        gpu_raw = [gpu_raw]

    pci_raw = _run_powershell_json(
        "Get-PnpDevice -PresentOnly | Where-Object { $_.InstanceId -like 'PCI\\*' } | Select-Object Class,FriendlyName,Manufacturer,InstanceId,Status"
    )
    if isinstance(pci_raw, dict):
        pci_raw = [pci_raw]

    nvme_raw = _run_powershell_json(
        "Get-PhysicalDisk | Select-Object FriendlyName,MediaType,BusType,Size,FirmwareVersion"
    )
    if isinstance(nvme_raw, dict):
        nvme_raw = [nvme_raw]

    gpus = []
    for g in gpu_raw or []:
        ids = _parse_pci_ids(g.get("PNPDeviceID", ""))
        gpus.append({
            "name": g.get("Name"),
            "pnp_id": g.get("PNPDeviceID"),
            **ids,
            "vram_bytes": g.get("AdapterRAM"),
            "resolution": (
                f"{g.get('CurrentHorizontalResolution')}x{g.get('CurrentVerticalResolution')}"
                if g.get("CurrentHorizontalResolution")
                else None
            ),
        })

    pci_devices = []
    for d in pci_raw or []:
        ids = _parse_pci_ids(d.get("InstanceId", ""))
        pci_devices.append({
            "class": d.get("Class"),
            "name": d.get("FriendlyName"),
            "manufacturer": d.get("Manufacturer"),
            "instance_id": d.get("InstanceId"),
            **ids,
        })

    return {
        "os_host": "windows",
        "cpu": cpu_raw or [],
        "motherboard": board_raw or {},
        "bios": bios_raw or {},
        "system": cs_raw or {},
        "gpus": gpus,
        "pci_devices": pci_devices,
        "storage": nvme_raw or [],
    }


def _read_sysfs(path: Path) -> str | None:
    try:
        return path.read_text(encoding="utf-8", errors="replace").strip()
    except OSError:
        return None


def _collect_linux() -> dict[str, Any]:
    cpus = []
    cpuinfo = Path("/proc/cpuinfo")
    if cpuinfo.exists():
        model = None
        vendor = None
        flags: list[str] = []
        cores = 0
        for line in cpuinfo.read_text(encoding="utf-8", errors="replace").splitlines():
            if line.startswith("processor\t:") or line.startswith("processor "):
                cores += 1
            elif line.startswith("model name") and model is None:
                model = line.split(":", 1)[1].strip()
            elif line.startswith("vendor_id") and vendor is None:
                vendor = line.split(":", 1)[1].strip()
            elif line.startswith("flags") and not flags:
                flags = line.split(":", 1)[1].strip().split()
        cpus.append({
            "Name": model,
            "Manufacturer": vendor,
            "NumberOfLogicalProcessors": cores,
            "has_avx2": "avx2" in flags,
        })

    pci_devices = []
    gpus = []
    pci_root = Path("/sys/bus/pci/devices")
    if pci_root.exists():
        for dev in sorted(pci_root.iterdir()):
            ven = _read_sysfs(dev / "vendor")
            did = _read_sysfs(dev / "device")
            cls = _read_sysfs(dev / "class")
            sub_v = _read_sysfs(dev / "subsystem_vendor")
            sub_d = _read_sysfs(dev / "subsystem_device")
            drv = (dev / "driver").resolve().name if (dev / "driver").is_symlink() else None
            entry = {
                "bdf": dev.name,
                "class_code": cls,
                "vendor_id": ven,
                "device_id": did,
                "subsystem": f"{sub_v}:{sub_d}" if sub_v and sub_d else None,
                "driver": drv,
            }
            pci_devices.append(entry)
            if cls and cls.startswith("0x03"):
                gpus.append(entry)

    dmi_root = Path("/sys/class/dmi/id")
    motherboard = {
        "Manufacturer": _read_sysfs(dmi_root / "board_vendor"),
        "Product": _read_sysfs(dmi_root / "board_name"),
        "Version": _read_sysfs(dmi_root / "board_version"),
    }
    bios = {
        "Manufacturer": _read_sysfs(dmi_root / "bios_vendor"),
        "SMBIOSBIOSVersion": _read_sysfs(dmi_root / "bios_version"),
        "ReleaseDate": _read_sysfs(dmi_root / "bios_date"),
    }
    acpi_tables = sorted(p.name for p in Path("/sys/firmware/acpi/tables").iterdir()) if Path("/sys/firmware/acpi/tables").exists() else []

    return {
        "os_host": "linux",
        "cpu": cpus,
        "motherboard": motherboard,
        "bios": bios,
        "gpus": gpus,
        "pci_devices": pci_devices,
        "acpi_tables": acpi_tables,
    }


def evaluate_compatibility(profile: dict[str, Any]) -> dict[str, Any]:
    """Map detected GPUs and CPU to recommended OpenDarwinBoot driver tracks."""
    notes: list[str] = []
    recommended_kexts = ["Lilu.kext", "VirtualSMC.kext"]
    gpu_targets: list[dict[str, Any]] = []

    for g in profile.get("gpus", []):
        vid = (g.get("vendor_id") or "").lower()
        did = (g.get("device_id") or "").lower()
        if vid == "0x10de":
            if did == "0x2182":
                gpu_targets.append({"vendor": "NVIDIA", "device": did, "arch": "TU116", "driver": "NVDATuring.kext", "support": "primary_target"})
                recommended_kexts.append("NVDATuring.kext")
            else:
                gpu_targets.append({"vendor": "NVIDIA", "device": did, "arch": "NVIDIA-GSP/Legacy", "driver": "OpenDarwinNV.kext (planned)", "support": "experimental"})
        elif vid == "0x1002":
            gpu_targets.append({"vendor": "AMD", "device": did, "driver": "WhateverGreen.kext / Native", "support": "community_opencore"})
            recommended_kexts.append("WhateverGreen.kext")
        elif vid == "0x8086":
            gpu_targets.append({"vendor": "Intel", "device": did, "driver": "WhateverGreen.kext", "support": "community_opencore"})
            recommended_kexts.append("WhateverGreen.kext")

    for c in profile.get("cpu", []):
        mfg = (c.get("Manufacturer") or "").lower()
        if "amd" in mfg:
            notes.append("AMD CPU detected: OpenCore AMD_Vanilla kernel patches + AppleMCEReporterDisabler required.")
            recommended_kexts.append("AppleMCEReporterDisabler.kext")
        elif "intel" in mfg:
            notes.append("Intel CPU detected: Standard XNU CPU power management + SSDT-PLUG supported.")

    return {
        "gpu_targets": gpu_targets,
        "recommended_kexts": sorted(set(recommended_kexts)),
        "notes": notes,
    }


def collect_profile() -> dict[str, Any]:
    sys_name = platform.system().lower()
    if sys_name == "windows":
        data = _collect_windows()
    elif sys_name == "linux":
        data = _collect_linux()
    else:
        data = {"os_host": sys_name}

    profile: dict[str, Any] = {
        "schema_version": "0.1.0",
        "generated_at_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "machine": platform.machine(),
        "hostname": platform.node(),
        **data,
    }
    profile["opendarwin_plan"] = evaluate_compatibility(profile)
    return profile


def main() -> int:
    parser = argparse.ArgumentParser(description="OpenDarwinBoot Hardware Telemetry Collector (odb-probe)")
    parser.add_argument("-o", "--output", type=Path, help="Write HardwareProfile JSON to file")
    args = parser.parse_args()

    profile = collect_profile()
    rendered = json.dumps(profile, indent=2)
    if args.output:
        args.output.write_text(rendered + "\n", encoding="utf-8")
        print(f"[✓] Wrote hardware profile to {args.output}")
    else:
        print(rendered)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
