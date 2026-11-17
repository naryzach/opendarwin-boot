# nv-turing-macos (`NVDATuring.kext`)

**Experimental macOS XNU/IOKit Kernel Driver & Graphics Stack for NVIDIA Turing GPUs (GeForce GTX 1660 Ti / `TU116`)**

---

## 1. Project Overview

Apple and NVIDIA ended official driver collaboration after macOS High Sierra (10.13.6), leaving Pascal (`GP10x`) as the final architecture supported by NVIDIA's proprietary macOS Web Drivers (`387.10.10.10.40.140`). Consequently, **Turing (`TU10x` / `TU11x`)** GPUs—such as the **NVIDIA GeForce GTX 1660 Ti (`TU116-400-A1`, PCI ID `10de:2182`)**—have never had macOS drivers.

However, **Turing is uniquely positioned** to bridge this gap:
1. **NVIDIA's Open-Source Kernel Modules start at Turing:** Turing introduced the on-die **GSP (GPU System Processor)**, enabling NVIDIA to open-source its production Resource Manager (`NVRM`) and Modeset (`nvidia-modeset`) kernel drivers under dual MIT/GPLv2 licenses in [`NVIDIA/open-gpu-kernel-modules`](https://github.com/NVIDIA/open-gpu-kernel-modules). Crucially, `NVRM` and `nvidia-modeset` are written in OS-agnostic C/C++ behind a portable OS abstraction layer (`os-interface.h` / `nvidia-modeset-os-interface.h`).
2. **Complete Open Hardware Documentation & Userspace Stack:** Between [`NVIDIA/open-gpu-doc`](https://github.com/NVIDIA/open-gpu-doc) and Mesa's production-grade **NVK** Vulkan driver + **NAK** shader compiler (`src/nouveau/`), the TU116 register map, VBIOS DCB tables, GSP RPC protocol, GPFIFO channel setup, Copy Engine, 2D/3D classes (`TURING_A` / `0xc597`, `TURING_COMPUTE_A` / `0xc5c0`), and ISA are completely documented in open source.
3. **macOS ABI Reference Corpus:** NVIDIA's final macOS Web Driver (`387.10.10.10.40.140`) provides a complete binary reference for how `NVRM` maps onto Apple's `IOKit`, `IOPCIDevice`, `IOFramebuffer`, and `IOAcceleratorFamily2` C++ vtables.

---

## 2. Target Hardware & Homelab Environment

| Component | Specification | Details / Role |
| :--- | :--- | :--- |
| **Target GPU** | NVIDIA GeForce GTX 1660 Ti | Architecture: **Turing (`TU116-400-A1`)**, Chip ID: `0x168000a1` (`NV168`), 6 GB GDDR6, PCI IDs `10de:2182` (VGA) + `10de:1aeb` (Audio) |
| **Hypervisor Host** | `pve` (`100.64.0.124`) | Proxmox VE (AMD Ryzen 5 5500 6C/12T), KVM/QEMU with VFIO PCIe Passthrough & MMIO tracing |
| **Build & RE Workstations** | `dev` LXC (`192.168.1.31`), `ryan-i9`, `mac-mini-m4` | Heavy C++/LLVM builds, Ghidra/radare2 binary analysis, KDK symbol indexing, and Xcode kext compilation |
| **Target Guest OS** | macOS Monterey (12) / Ventura (13) | Running under OpenCore + QEMU (`q35`, spoofed Intel `Cascadelake-Server`) with dual-display serial/VNC + physical HDMI/DP output |

---

## 3. Architecture & Driver Tiers

```
+-----------------------------------------------------------------------------------+
|                               macOS Userspace                                     |
|  +---------------------------+    +--------------------------------------------+  |
|  |       WindowServer        |    | Metal / Vulkan Apps                        |  |
|  | (CoreGraphics / SkyLight) |    | (GeForceMTLDriver / NVK-macOS Bridge)      |  |
|  +-------------+-------------+    +----------------------+---------------------+  |
+----------------|-----------------------------------------|------------------------+
                 | IOFramebuffer UserClient                | IOAcceleratorFamily2 /
                 v                                         v Custom IOUserClient
+-----------------------------------------------------------------------------------+
|                            XNU Kernel Space (IOKit)                               |
|                                                                                   |
|  +-----------------------------------+   +-------------------------------------+  |
|  |     NVDATuringFramebuffer         |   |       NVDATuringAccelerator         |  |
|  |  (Subclass of IOFramebuffer /     |   |  (IOGraphicsAccelerator2 /          |  |
|  |   IONDRVFramebuffer)              |   |   GPFIFO + Copy Engine + 2D/3D)     |  |
|  +-----------------+-----------------+   +------------------+------------------+  |
|                    |                                        |                     |
|                    +-------------------+--------------------+                     |
|                                        v                                          |
|  +-----------------------------------------------------------------------------+  |
|  |                    NVDATuringStartup / NVRM Core Port                       |  |
|  |   - XNU OS Abstraction Layer (os-interface-xnu.cpp)                         |  |
|  |   - nvidia-modeset (NVKMS) Core Port                                        |  |
|  |   - GSP Firmware Loader (booter_load + gsp_tu116.bin RPC Queue)             |  |
|  +-------------------------------------+---------------------------------------+  |
|                                        | IOPCIDevice (BAR0, BAR1, BAR3, MSI-X)    |
+----------------------------------------|------------------------------------------+
                                         v
+-----------------------------------------------------------------------------------+
|             NVIDIA GeForce GTX 1660 Ti (TU116 / PCI 10de:2182)                    |
|   [PMC / PBUS]   [GSP RISC-V Core]   [NVDisplay 3.0]   [GPFIFO / CE / PGRAPH]     |
+-----------------------------------------------------------------------------------+
```

---

## 4. Repository Structure

```text
nv-turing-macos/
├── README.md                        # Project overview & quickstart
├── ROADMAP.md                       # Detailed 20-week milestone plan, timelines & gates
├── PROGRESS.md                      # Living progress dashboard, sprint logs & KPIs
├── docs/
│   ├── ARCHITECTURE.md              # Deep-dive technical spec (BARs, GSP, IOKit, Metal)
│   ├── PROXMOX_TESTBED.md           # Proxmox VFIO passthrough, OpenCore & LLDB kernel debug guide
│   └── RE_CORPUS_AND_TOOLS.md       # Clean-room reference sources, Web Driver RE & Ghidra workflows
└── scripts/
    ├── fetch_references.sh          # Clones open-gpu-kernel-modules, open-gpu-doc, Mesa & XNU headers
    └── track.py                     # CLI tracker to inspect/update Forgejo Milestones & Issues
```

---

## 5. Tracking Progress

Progress is tracked in two synchronized places:
1. **Forgejo Milestones & Issues:** Native issue boards and milestone progress bars on this Forgejo instance (`/user/nv-turing-macos/milestones` and `/issues`).
2. **In-Repo Dashboards:**
   - [`ROADMAP.md`](./ROADMAP.md) — Master milestone definitions, timelines, and verification gates.
   - [`PROGRESS.md`](./PROGRESS.md) — Current sprint status, checklist items, and hardware bring-up logs.
   - Run `python3 scripts/track.py status` from any workstation to query live milestone completion from Forgejo.
