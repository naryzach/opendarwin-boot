# Project Progress & Bring-Up Tracker (`nv-turing-macos`)

> **Last Updated:** 2026-11-16
> **Current Active Milestone:** **M0 — Proxmox Testbed, VFIO & Kernel Debug Harness**
> **Overall Status:** `PLANNING / REPO INITIALIZED`

---

## 1. Milestone Progress Dashboard

| ID | Milestone | Target Weeks | Tasks Done | Status | Forgejo Milestone |
| :--- | :--- | :---: | :---: | :---: | :--- |
| **M0** | Proxmox Testbed, VFIO & Kernel Debug Harness | Weeks 1–2 | `0 / 4` | 🟡 In Prep | Milestone #1 |
| **M1** | Reference Corpus, Symbol Mapping & Clean-Room RE | Weeks 3–4 | `0 / 3` | ⚪ Planned | Milestone #2 |
| **M2** | Skeleton Kext, PCIe BAR Bring-Up & VBIOS Extraction | Weeks 5–7 | `0 / 4` | ⚪ Planned | Milestone #3 |
| **M3** | XNU OS Abstraction Layer & GSP Firmware Boot | Weeks 8–11 | `0 / 3` | ⚪ Planned | Milestone #4 |
| **M4** | Display Engine (`NVDisplay 3.0`) & `IOFramebuffer` | Weeks 12–15 | `0 / 3` | ⚪ Planned | Milestone #5 |
| **M5** | GPFIFO Channels, DMA Copy Engine & 2D Acceleration | Weeks 16–18 | `0 / 3` | ⚪ Planned | Milestone #6 |
| **M6** | 3D / Compute Pipeline (`TURING_A`) & Metal/Vulkan Bridge | Weeks 19–20+ | `0 / 2` | ⚪ Planned | Milestone #7 |

---

## 2. Hardware Bring-Up Verification Matrix (`TU116` / GTX 1660 Ti)

Track each hardware subsystem on the physical **GTX 1660 Ti (`10de:2182`)** as it transitions from untested -> verified on Linux reference VM -> working in XNU (`NVDATuring.kext`):

| Subsystem | Register / Class / Firmware | Linux VFIO Baseline | macOS XNU (`NVDATuring`) | Notes / Verification Command |
| :--- | :--- | :---: | :---: | :--- |
| **PCIe Config Space** | Vendor `0x10de`, Device `0x2182` | ⬜ Pending | ⬜ Pending | `ioreg -l -p IODeviceTree \| grep 2182` |
| **BAR0 MMIO Mapping** | `16 MB` @ PCI Offset `0x10` | ⬜ Pending | ⬜ Pending | Read `NV_PMC_BOOT_0` (`0x000000`) == `0x168000a1` |
| **BAR1 VRAM Aperture** | `256 MB+` @ PCI Offset `0x14` | ⬜ Pending | ⬜ Pending | Write/Read pattern via `IODeviceMemory` |
| **BAR3 Instance Mem** | `32 MB` @ PCI Offset `0x1C` | ⬜ Pending | ⬜ Pending | RAMIN page directory allocation |
| **VBIOS & DCB 4.1** | `NV_PROM` (`0x300000`) | ⬜ Pending | ⬜ Pending | Parse `0x55AA`, `BIT`, connector table |
| **Thermals & Clocks** | `NV_THERM` (`0x020000`) | ⬜ Pending | ⬜ Pending | Read GPU die temp (°C) via `nvturing-ctl` |
| **MSI / MSI-X IRQ** | `NV_PMC_INTR_0` / `IOFilterInterruptEventSource` | ⬜ Pending | ⬜ Pending | Receive timer/software interrupt in kext |
| **SEC2 / Falcon Boot** | `acr_ucode_load` + `booter_load-tu116` | ⬜ Pending | ⬜ Pending | WPR2 region locked, GSP released from reset |
| **GSP RISC-V Runtime** | `gsp_tu116.bin` RPC Queue | ⬜ Pending | ⬜ Pending | `NV_VGPU_MSG_EVENT_GSP_INIT_DONE` received |
| **NVDisplay 3.0 Core** | `TURING_DISP_CORE_CHANNEL_A` (`0xc57d`) | ⬜ Pending | ⬜ Pending | Modeset HDMI/DP output to 1080p60 |
| **Hardware Cursor** | `TURING_DISP_CURSOR_CHANNEL_A` (`0xc57a`) | ⬜ Pending | ⬜ Pending | `IOFramebuffer::setCursorImage` |
| **GPFIFO Ring** | `TURING_CHANNEL_GPFIFO_A` (`0xc46f`) | ⬜ Pending | ⬜ Pending | Doorbell ring + `NOP` semaphore release |
| **DMA Copy Engine** | `TURING_DMA_COPY_A` (`0xc5b5`) | ⬜ Pending | ⬜ Pending | Async Sysmem -> VRAM DMA > 8 GB/s |
| **2D Blit Engine** | `FERMI_TWOD_A` (`0x902d`) | ⬜ Pending | ⬜ Pending | Surface blit & GOB block-linear conversion |
| **3D / Compute SMs** | `TURING_A` (`0xc597`) / `0xc5c0` | ⬜ Pending | ⬜ Pending | NVK shader dispatch on 24 SMs (1,536 cores) |

---

## 3. How to Track & Update Progress

1. **Automated CLI Sync (`scripts/track.py`):**
   - View live milestone & issue progress from Forgejo:
     ```bash
     python3 scripts/track.py status
     ```
   - Mark an issue complete or add a bring-up log comment:
     ```bash
     python3 scripts/track.py close <issue_number> --comment "Verified BAR0 PMC_BOOT_0 = 0x168000a1 on pve VM 105"
     ```
2. **Weekly Sprint Logs (Below):**
   - At the end of each week or milestone gate, append a log entry below with register dumps, panic traces resolved, and throughput benchmarks.

---

## 4. Engineering Log

### 2026-11-16 — Project Kickoff & Architecture Specification
- Created `nv-turing-macos` repository on Forgejo (`https://git.example.com/user/nv-turing-macos`).
- Defined 7-milestone (20-week) roadmap targeting **NVIDIA GeForce GTX 1660 Ti (`TU116`, `10de:2182`)** on Proxmox host `pve` (`100.64.0.124`, AMD Ryzen 5 5500).
- Next step: Authorize SSH key on `pve`, inspect IOMMU groups for the 1660 Ti, and provision the macOS testbed VM + reference corpus on a high-storage machine (`dev` LXC or `ryan-i9`).
