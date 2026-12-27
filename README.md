# OpenDarwinBoot (`opendarwin-boot`)

**Open-Source macOS GPU Driver Stack (`NVDATuring.kext` for GTX 1660 Ti / `TU116` & Beyond) and Universal Hardware-Profiling, Driver-Building, and Boot-Disk Platform**

> **Where things stand (2026-12-22):** the boot-drive app is at v0.5.4 and is used from Windows. Version 0.6.0 (2026-12-26) is a pre-release: it builds and passes its tests, but nobody has tried it on a real drive yet, so use a spare one first. The NVIDIA driver work runs on a different card from the one below: an RTX 5070 Ti on bare-metal macOS 13.7.8, on the unmerged branch `feat/opendarwin-nv-iofb-extended-desktop-v0.3.6`. Read [`docs/STRATEGY_REVIEW.md`](./docs/STRATEGY_REVIEW.md) before planning new work.
>
> **Original Proximate Goal:** Bring up a clean-room, open-source macOS XNU/IOKit kernel driver and graphics stack for the **NVIDIA GeForce GTX 1660 Ti (`TU116`)** on Proxmox (`pve`) via VFIO passthrough, targeting **macOS Monterey (12.7.x)**.
>
> **Long-Term Goal:** Generalize what we learn into a multi-GPU open-source macOS driver suite and a cross-platform desktop app (**OpenDarwinBoot**) that profiles any PC's hardware, fetches the base macOS installer directly from Apple (no Mac required), builds/bundles custom OpenCore configs and drivers, flashes a bootable USB/disk (drawing on **OpenCore** and **Rufus**), and automates post-boot driver & software installation inside macOS.

---

## 1. Why This Is Possible

Apple and NVIDIA ended official driver collaboration after macOS High Sierra (10.13.6), leaving Pascal (`GP10x`) as the final architecture supported by NVIDIA's proprietary macOS Web Drivers (`387.10.10.10.40.140`). Consequently, **Turing (`TU10x` / `TU11x`)** and newer GPUs—such as the **NVIDIA GeForce GTX 1660 Ti (`TU116-400-A1`, PCI ID `10de:2182`)**—have never had macOS drivers.

However, **Turing is uniquely positioned** to unlock modern NVIDIA GPUs on macOS and establish the foundation for a broader open-source driver ecosystem:

1. **NVIDIA's Open-Source Kernel Modules Start at Turing:** Turing introduced the on-die **GSP (GPU System Processor)**, enabling NVIDIA to open-source its production Resource Manager (`NVRM`) and Modeset (`nvidia-modeset`) kernel drivers under dual MIT/GPLv2 licenses in [`NVIDIA/open-gpu-kernel-modules`](https://github.com/NVIDIA/open-gpu-kernel-modules). Crucially, `NVRM` and `nvidia-modeset` sit behind an OS abstraction layer (`os-interface.h` / `nvidia-modeset-os-interface.h`) that can be ported to Apple's XNU kernel.
2. **Complete Open Hardware Documentation & Userspace Stack:** Between [`NVIDIA/open-gpu-doc`](https://github.com/NVIDIA/open-gpu-doc) and Mesa's production-grade **NVK** Vulkan driver + **NAK** shader compiler (`src/nouveau/`), the TU116 register map, VBIOS DCB tables, GSP RPC protocol, GPFIFO channel setup, Copy Engine, 2D/3D classes (`TURING_A` / `0xc597`, `TURING_COMPUTE_A` / `0xc5c0`), and ISA are documented in open source.
3. **macOS ABI Reference Corpus:** NVIDIA's final macOS Web Driver (`387.10.10.10.40.140`) provides a complete binary reference for how `NVRM` maps onto Apple's `IOKit`, `IOPCIDevice`, `IOFramebuffer`, and `IOAcceleratorFamily2` C++ vtables.
4. **Proven Boot & Imaging Primitives:** Projects like **OpenCore** (`acidanthera/OpenCorePkg`, `macrecovery.py`, ACPI hotpatching, Lilu/WhateverGreen) and **Rufus** (low-level GPT/EFI raw disk imaging and direct Apple/OS recovery download pipelines) prove that a Mac is not required to acquire base macOS recovery/installer payloads and construct a reliable boot medium.

---

## 2. Two-Track Architecture

### Track 1: GPU Driver Stack (`NVDATuring.kext` -> Multi-GPU Matrix)
```
+-----------------------------------------------------------------------------------+
|                               macOS Userspace                                     |
|  +---------------------------+    +--------------------------------------------+  |
|  |       WindowServer        |    | Metal / Vulkan Apps                        |  |
|  | (CoreGraphics / SkyLight) |    | (NVK for Vulkan; Metal-on-Vulkan bundle)   |  |
|  +-------------+-------------+    +----------------------+---------------------+  |
+----------------|-----------------------------------------|------------------------+
                 | IOFramebuffer UserClient                | IOAcceleratorFamily2 /
                 v                                         v Custom IOUserClient
+-----------------------------------------------------------------------------------+
|                            XNU Kernel Space (IOKit)                               |
|  +-----------------------------------+   +-------------------------------------+  |
|  |     NVDATuringFramebuffer         |   |       NVDATuringAccelerator         |  |
|  |  (Subclass of IOFramebuffer)      |   |  (IOGraphicsAccelerator2 / GPFIFO)  |  |
|  +-----------------+-----------------+   +------------------+------------------+  |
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

### Track 2: OpenDarwinBoot Universal Platform (`M7`–`M11`)
```
[1. Hardware Profiler]   --->   [2. Driver & EFI Builder]   --->   [3. Boot Disk Flasher]   --->   [4. Post-Boot Setup]
     (odb-probe)                      (odb-build)                       (odb-flash)                    (odb-setup)
- CPUID / PCIe IDs              - OpenCore config.plist           - Direct Apple CDN             - Mount EFI & verify
- ACPI DSDT/SSDT dump           - Custom SSDT hotpatches            installer fetch                driver load
- NIC / Audio / NVMe            - Multi-GPU kext bundle             (no Mac required)            - Install Vulkan/Metal
- Display EDIDs                   (NVDATuring & beyond)           - Rufus-style GPT/EFI            & GPU drivers
                                - Lilu/VirtualSMC/etc.              USB/disk imaging             - 1-click app/CLI setup
```

---

## 3. Target Hardware & Homelab Environment

| Component | Specification | Details / Role |
| :--- | :--- | :--- |
| **Target GPU** | NVIDIA GeForce GTX 1660 Ti | Architecture: **Turing (`TU116-400-A1`)**, Chip ID: `0x168000a1` (`NV168`), 6 GB GDDR6, PCI IDs `10de:2182` (VGA) + `10de:1aeb` (Audio) |
| **Hypervisor Host** | `pve` (`<pve-ip>`) | Proxmox VE (AMD Ryzen 5 5500 6C/12T), KVM/QEMU with VFIO PCIe Passthrough (toggled cleanly with LXC `201`) & MMIO tracing |
| **Build & RE Workstations** | `dev` LXC (`<dev-ip>`), `mac-mini-m4`, Windows Dev PC | C++/LLVM/Rust builds, Ghidra/radare2 binary analysis, KDK symbol indexing, and kext/desktop-app compilation |
| **Target Guest OS** | **macOS Monterey (12.7.x)** | Running under OpenCore + QEMU (`q35`, spoofed Intel `Cascadelake-Server`) with dual-display (`vmware` VGA + VFIO 1660 Ti) & serial console |

---

## 4. Repository Structure

```text
opendarwin-boot/
├── README.md                        # Project overview & quickstart
├── ROADMAP.md                       # Master 12-milestone roadmap (Track 1 GPU Driver + Track 2 Platform)
├── PROGRESS.md                      # Auto-generated living progress dashboard & hardware matrix
├── tasks.json                       # Canonical milestone/task/hardware state database
├── docs/
│   ├── ARCHITECTURE.md              # Technical spec for NVDATuring.kext (BARs, GSP, IOKit, NVK/Metal)
│   ├── PLATFORM_ARCHITECTURE.md     # Universal OpenDarwinBoot platform spec (Probe, Build, Flash, Post-Boot)
│   ├── STRATEGY_REVIEW.md           # December 2026 review: what to focus on, park and fix
│   ├── PROXMOX_TESTBED.md           # Proxmox VFIO toggle, OpenCore Monterey VM & LLDB/serial debug guide
│   └── RE_CORPUS_AND_TOOLS.md       # Clean-room reference sources, Web Driver RE & Ghidra/radare2 workflows
├── LICENSE-MIT                      # License texts (use either one)
├── LICENSE-GPL-2.0
└── scripts/
    ├── fetch_references.sh          # Clones open-gpu-kernel-modules, open-gpu-doc, Mesa & Apple OSS headers
    ├── proxmox/                     # Proxmox VFIO toggle & VM provisioning scripts
    └── track.py                     # CLI tracker for milestones M0–M11 & hardware matrix
```

---

## 5. Tracking Progress

Progress is tracked in `tasks.json` and rendered to [`PROGRESS.md`](./PROGRESS.md):
```bash
python3 scripts/track.py status
python3 scripts/track.py tasks --milestone M0
```

---

## 6. License

You can use OpenDarwinBoot under either of these licenses, whichever you prefer:

- [MIT](./LICENSE-MIT)
- [GNU GPL, version 2 only](./LICENSE-GPL-2.0)

This covers the code in this repository. Software that the tools download while they run, such as OpenCore, kexts and Apple's macOS files, isn't part of it and keeps its own license.
