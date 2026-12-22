# Engineering Roadmap & Milestones (`opendarwin-boot`)

This roadmap unifies two sequential, tightly coupled tracks:
- **Track 1 (`M0`–`M6`, Weeks 1–20+):** Bring up an open-source macOS XNU/IOKit kernel driver and graphics stack (`NVDATuring.kext`) for the **NVIDIA GeForce GTX 1660 Ti (`TU116`, PCI `10de:2182`)** on Proxmox (`pve`) targeting **macOS Monterey (12.7.x)**.
- **Track 2 (`M7`–`M11`):** Generalize the driver architecture across GPU families and build the **OpenDarwinBoot** universal platform & desktop app (drawing on **OpenCore** and **Rufus**): hardware profiler, zero-Mac Apple installer downloader, custom driver/EFI synthesizer, boot-disk flasher, and post-boot macOS software installer.

---

## Executive Timeline Summary

### Track 1: Proxmox + GTX 1660 Ti Driver Stack (`NVDATuring.kext`)

| Milestone | Title | Target Timeline | Core Deliverable | Exit / Verification Gate |
| :--- | :--- | :--- | :--- | :--- |
| **M0** | **Proxmox Testbed, Dynamic VFIO & Monterey Harness** | **Weeks 1–2** | Dynamic `vfio-pci` toggle (preserving LXC `201`), macOS Monterey 12.7.x VM (`macrecovery` + OpenCore + KDK), serial console & MMIO trace | `ioreg -l` inside Monterey shows `pci10de,2182` & `pci10de,1aeb`; unsigned test kext loads & logs via serial |
| **M1** | **Reference Corpus, Symbol Mapping & Clean-Room RE** | **Weeks 3–4** | Indexed `open-gpu-kernel-modules` (TU116), `open-gpu-doc`, Mesa `NVK`, KDK headers, and Web Driver (`387.10.10.10.40.140`) vtable map | Complete specification (`docs/OS_INTERFACE_MAP.md`) mapping `NVRM` calls to XNU `IOPCIDevice`, `IOFramebuffer`, and `IOAcceleratorFamily2` |
| **M2** | **Skeleton Kext, PCIe BAR Bring-Up & VBIOS Extraction** | **Weeks 5–7** | `NVDATuringStartup.kext` matching `pci10de,2182`, mapping BAR0/BAR1/BAR3, reading `PMC_BOOT_0` & VBIOS, plus `nvturing-ctl` CLI | Kext reads `PMC_BOOT_0 == 0x168000a1` (TU116), parses DCB/connector tables from VBIOS, and maps BAR1 VRAM cleanly |
| **M3** | **XNU OS Abstraction Layer & GSP Firmware Boot** | **Weeks 8–11** | Port of `os-interface.h` to XNU (`os-interface-xnu.cpp`) + `gsp_tu116.bin` RISC-V GSP boot via `booter_load` | TU116 GSP boots `gsp_tu116.bin` to `GSP_INIT_DONE` RPC message; clocks, thermals, and VRAM controller initialized |
| **M4** | **Display Engine (`NVDisplay 3.0`) & `IOFramebuffer`** | **Weeks 12–15** | `NVDATuringFramebuffer.kext` + `nvidia-modeset` (NVKMS) port driving physical HDMI/DP outputs & BAR1 scanout | macOS `WindowServer` boots to desktop on physical HDMI/DP monitor (or BAR1 framebuffer) with mode switching & hardware cursor |
| **M5** | **GPFIFO Channels, DMA Copy Engine & 2D Acceleration** | **Weeks 16–18** | `NVDATuringAccelerator.kext` + `IOUserClient` allocating `TURING_CHANNEL_GPFIFO_A` (`0xc46f`) & Copy Engine (`0xc5b5`) | Userland tool & WindowServer submit pushbuffers via GPFIFO; async Sysmem/VRAM DMA blits (>8 GB/s PCIe, >100 GB/s VRAM) pass |
| **M6** | **3D / Compute Pipeline (`TURING_A`) & Metal/Vulkan Bridge** | **Weeks 19–20+** | Userspace driver bridge (`NVK` + `NAK` + a Metal-on-Vulkan layer over `NVDATuringUserClient` / `GeForceMTLDriver` evaluation) | Triangle render + compute shader dispatch executing on all 24 TU116 SMs from macOS userspace |

### Track 2: Multi-GPU Expansion & Universal OpenDarwinBoot Platform

| Milestone | Title | Core Deliverable | Exit / Verification Gate |
| :--- | :--- | :--- | :--- |
| **M7** | **Multi-GPU Abstraction & Driver Matrix** | Generalized XNU NVRM/GSP HAL + `gpu-catalog.json` expanding from `TU116` to Turing (`TU10x`), Ampere (`GA10x`), Ada (`AD10x`), and reusable driver templates | Driver build matrix compiles & probes multiple GPU PCI IDs from unified HAL definitions |
| **M8** | **Cross-Platform Hardware Profiler (`odb-probe`)** | Windows & Linux telemetry collector extracting CPUID, PCIe IDs, ACPI (`DSDT`/`SSDT`), SMBIOS, NIC/Audio/NVMe & EDIDs | Outputs validated `HardwareProfile.json` + automated compatibility/quirk plan on arbitrary PCs |
| **M9** | **No-Mac macOS Fetcher, OpenCore Synth & Rufus-Style Flasher** | Direct Apple CDN base installer/recovery fetcher + `HardwareProfile`-driven OpenCore/SSDT synthesizer + raw GPT/EFI USB & VM `.img` flasher | Cold-boots a target PC (or QEMU VM) into the macOS installer from a freshly flashed USB/image without ever touching a Mac |
| **M10** | **OpenDarwinBoot Desktop App (Tauri / Rust)** | Cross-platform GUI unifying hardware scan, driver/kext selection, macOS installer download, and verified USB/disk flashing | End-to-end guided workflow produces a verified boot disk in one application |
| **M11** | **Post-Boot macOS Companion & Installer (`odb-setup`)** | First-boot macOS app/CLI verifying `ioreg`, installing built GPU/device kexts & Vulkan/Metal bridges, syncing EFI, and installing software | Clean first-boot setup completes GPU acceleration verification & 1-click toolchain installation |

---

## Detailed Milestone Breakdown (Track 1: `M0`–`M6`)

### Milestone 0: Proxmox Testbed, Dynamic VFIO & Monterey Harness (Weeks 1–2)
**Objective:** Establish a zero-friction kernel development loop on `pve` (`100.64.0.124`) where LXC `201` (`gpu`) remains intact during normal homelab operation and can be cleanly toggled to `vfio-pci` for VM testing, with <10s snapshot-revert and full serial/MMIO tracing.

- [ ] **M0.1 — Dynamic VFIO Toggle & Clean VBIOS Dump on `pve`:**
  - Verify `AMD-Vi` IOMMU isolation (Group 9: `01:00.0` `10de:2182`, `.1` `10de:1aeb`, `.2` `10de:1aec`, `.3` `10de:1aed`).
  - Build `scripts/proxmox/pve-vfio-toggle.sh` to cleanly stop LXC `201` (`gpu`), unbind `nvidia`/`snd_hda_intel`/`xhci_hcd`/`i2c_nvidia_gpu`, bind all 4 functions to `vfio-pci`, and restore LXC `201` on demand.
  - Dump clean VBIOS ROM (`tu116_1660ti.rom`) for QEMU `romfile=` passthrough.
- [ ] **M0.2 — No-Mac macOS Monterey (`12.7.x`) Acquisition & Proxmox VM Provisioning:**
  - Fetch macOS Monterey `BaseSystem.dmg` / recovery payload directly from Apple CDN (`macrecovery.py` / `osrecovery.apple.com`) — proving the zero-Mac acquisition pipeline from Day 1.
  - Deploy `macos-turing-dev` VM on `pve` (`q35`, OVMF UEFI, VirtIO storage/net) with Dual-Display (`vga: vmware` rescue console + `hostpci0: 0000:01:00,pcie=1,x-vga=0`).
- [ ] **M0.3 — OpenCore Config, XNU Serial Console & Monterey KDK:**
  - Configure OpenCore `boot-args`: `"-v keepsyms=1 debug=0x14e serial=3 kext-dev-mode=1 amfi_get_out_of_my_way=1"` and `csr-active-config = EF0F0000`.
  - Attach `serial0: socket` on `pve` for real-time `IOLog`/`kprintf` capture and install matching Apple Monterey **Kernel Debug Kit (KDK)**.
- [ ] **M0.4 — Reference Linux VFIO VM & QEMU BAR0 MMIO Trace Harness:**
  - Provision a lightweight Linux VFIO VM sharing `hostpci0` with `nvidia-open` (`560.35.03`) and `trace:vfio_region_read/write` for differential MMIO comparison.

*(See [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md) for detailed `M1`–`M6` GPU driver specifications and [`docs/PLATFORM_ARCHITECTURE.md`](./docs/PLATFORM_ARCHITECTURE.md) for detailed `M7`–`M11` universal platform specifications.)*

---

## Risk Register & Mitigations

| Risk | Impact | Likelihood | Mitigation Strategy |
| :--- | :--- | :--- | :--- |
| **GSP Firmware WPR2 / SEC2 Falcon Boot Failure under VFIO** | High | Medium | Verify VBIOS ROM clean handoff in QEMU (`romfile=`); compare BAR0 MMIO trace of Linux `nvidia.ko` booting the exact same 1660 Ti on `pve` against our XNU kext's trace. |
| **Apple Private `IOAcceleratorFamily2` Vtable Drift Across macOS Versions** | High | High | Pin initial target to **macOS Monterey 12.7.x** + matching Apple KDK; decouple `IOFramebuffer` (`M4`) and `NVK` Vulkan bridge (`M6.1`) from private `IOAcceleratorFamily2` internals. |
| **PCIe Reset Bug / Host LXC Contention on `pve`** | Medium | Medium | Turing (`TU116`) supports PCIe FLR; use `pve-vfio-toggle.sh` so only one consumer (LXC `201` OR VFIO VM) holds the GPU at a time with clean module unbind/rebind. |
| **Apple Recovery CDN / Installer Format Changes (`M9`)** | Medium | Low | Mirror OpenCore's `macrecovery` board-ID & Apple `swscan` catalog parser with automated CI verification tests. |
| **Host Firmware/ACPI Variance Across Arbitrary PCs (`M8`/`M9`)** | High | High | Build a declarative quirk solver + `ocvalidate` schema check + safe pre-boot dry-run mode before writing to physical USB/disks. |
