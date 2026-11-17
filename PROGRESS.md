# Project Progress & Bring-Up Tracker (`nv-turing-macos`)

> **Last Updated:** 2026-11-16
> **Current Active Milestone:** **M0 — Proxmox Testbed, VFIO & Kernel Debug Harness**
> **Repository URL:** `https://git.example.com/user/nv-turing-macos` (`https://git.example.com/user/nv-turing-macos`)

---

## 1. Milestone Progress Dashboard

| ID | Milestone | Target Weeks | Tasks Done | Progress | Status |
| :--- | :--- | :---: | :---: | :---: | :--- |
| **M0** | Proxmox Testbed, VFIO & Kernel Debug Harness | Weeks 1-2 | `0 / 4` | `░░░░░░░░░░ 0%` | 🟡 In Progress |
| **M1** | Reference Corpus, Symbol Mapping & Clean-Room RE | Weeks 3-4 | `0 / 3` | `░░░░░░░░░░ 0%` | ⚪ Planned |
| **M2** | Skeleton Kext, PCIe BAR Bring-Up & VBIOS Extraction | Weeks 5-7 | `0 / 4` | `░░░░░░░░░░ 0%` | ⚪ Planned |
| **M3** | XNU OS Abstraction Layer & GSP Firmware Boot | Weeks 8-11 | `0 / 3` | `░░░░░░░░░░ 0%` | ⚪ Planned |
| **M4** | Display Engine (`NVDisplay 3.0`) & `IOFramebuffer` | Weeks 12-15 | `0 / 3` | `░░░░░░░░░░ 0%` | ⚪ Planned |
| **M5** | GPFIFO Channels, DMA Copy Engine & 2D Acceleration | Weeks 16-18 | `0 / 3` | `░░░░░░░░░░ 0%` | ⚪ Planned |
| **M6** | 3D / Compute Pipeline (`TURING_A`) & Metal/Vulkan Bridge | Weeks 19-20+ | `0 / 2` | `░░░░░░░░░░ 0%` | ⚪ Planned |

**Overall Completion:** `0 / 22` tasks (`0%`)

---

## 2. Detailed Milestone Task Checklist

### M0: Proxmox Testbed, VFIO & Kernel Debug Harness (Weeks 1-2)
*Exit Gate:* `ioreg -l` inside macOS shows `pci10de,2182` & `pci10de,1aeb`; unsigned test kext loads & logs via serial

- [ ] **`M0.1`** Configure AMD-Vi IOMMU & bind GTX 1660 Ti (`10de:2182` / `10de:1aeb`) to `vfio-pci` on `pve`
- [ ] **`M0.2`** Provision macOS Testbed VM on Proxmox with Dual-Display (`vmware` VGA + VFIO 1660 Ti)
- [ ] **`M0.3`** Configure XNU Serial Console Debugging (`serial=3`), SIP Disable & Apple KDK
- [ ] **`M0.4`** Set up Reference Linux VFIO VM & QEMU BAR0 MMIO Trace Harness (`trace:vfio_region_*`)

### M1: Reference Corpus, Symbol Mapping & Clean-Room RE (Weeks 3-4)
*Exit Gate:* Complete class/vtable specification mapping `NVRM` calls to XNU `IOPCIDevice`, `IOFramebuffer`, and `IOAcceleratorFamily2`

- [ ] **`M1.1`** Fetch & index upstream Turing reference corpus (`open-gpu-kernel-modules`, `open-gpu-doc`, Mesa `NVK`)
- [ ] **`M1.2`** Extract High Sierra Web Driver (`387.10.10.10.40.140`) & dump IOKit vtables (`NVDAResmanWeb`, `GeForceWeb`)
- [ ] **`M1.3`** Author 1:1 XNU-to-NVRM OS Interface Mapping Specification (`docs/OS_INTERFACE_MAP.md`)

### M2: Skeleton Kext, PCIe BAR Bring-Up & VBIOS Extraction (Weeks 5-7)
*Exit Gate:* Kext reads `PMC_BOOT_0 == 0x168000a1` (TU116), parses DCB/connector tables from VBIOS, and maps BAR1 VRAM cleanly

- [ ] **`M2.1`** Implement `NVDATuringStartup.kext` matching `pci10de,2182` & mapping BAR0/BAR1/BAR3
- [ ] **`M2.2`** Verify TU116 Silicon ID (`NV_PMC_BOOT_0 == 0x168000a1`), Straps & Thermals (`NV_THERM`)
- [ ] **`M2.3`** Implement VBIOS ROM Reader (`NV_PROM` `0x300000`) & DCB 4.1 Connector Parser
- [ ] **`M2.4`** Build `nvturing-ctl` Userspace Diagnostic CLI & `NVDATuringDiagUserClient`

### M3: XNU OS Abstraction Layer & GSP Firmware Boot (Weeks 8-11)
*Exit Gate:* TU116 GSP boots `gsp_tu116.bin` to `GSP_INIT_DONE` RPC message; clocks, thermals, and VRAM controller initialized

- [ ] **`M3.1`** Set up XNU Kext Build System for `NVRM` (`src/nvidia/` + `NVOC` targeting `TU102`/`TU116`)
- [ ] **`M3.2`** Implement `os-interface-xnu.cpp` (Memory, Contiguous DMA Pages, Locks, Timers, PCI & MSI IRQs)
- [ ] **`M3.3`** Package & Boot TU116 GSP Firmware (`acr_ucode_load`, `booter_load-tu116`, `gsp_tu116.bin`) to `GSP_INIT_DONE`

### M4: Display Engine (`NVDisplay 3.0`) & `IOFramebuffer` (Weeks 12-15)
*Exit Gate:* macOS `WindowServer` boots to desktop on physical HDMI/DP monitor (or BAR1 framebuffer) with mode switching & hardware cursor

- [ ] **`M4.1`** Implement `NVDATuringFramebuffer` (`IOFramebuffer`) with Linear BAR1 Scanout
- [ ] **`M4.2`** Port `nvidia-modeset` (`NVKMS`) OS Layer & Initialize `NVDisplay 3.0` Channels (`0xc57d` / `0xc57e`)
- [ ] **`M4.3`** Enable Physical HDMI/DP Modesetting, EDID Hotplug, VBlank IRQs & Hardware Cursor (`0xc57a`)

### M5: GPFIFO Channels, DMA Copy Engine & 2D Acceleration (Weeks 16-18)
*Exit Gate:* Userland test tool & WindowServer submit pushbuffers via GPFIFO; async DMA blits (>8 GB/s PCIe, >100 GB/s VRAM) pass verification

- [ ] **`M5.1`** Implement GMMU Virtual Address Space & `TURING_CHANNEL_GPFIFO_A` (`0xc46f`) Allocation
- [ ] **`M5.2`** Bring up Async DMA Copy Engine (`0xc5b5`) & 2D Engine (`0x902d`) with `nvturing-test-dma`
- [ ] **`M5.3`** Implement `NVDATuringAccelerator` (`IOGraphicsAccelerator2`) Skeleton & `IOSurface` Backing

### M6: 3D / Compute Pipeline (`TURING_A`) & Metal/Vulkan Bridge (Weeks 19-20+)
*Exit Gate:* Triangle render + compute shader dispatch executing on all 24 TU116 SMs from macOS userspace

- [ ] **`M6.1`** Port Mesa `NVK` & `NAK` (`SM_75`) Vulkan Driver to `NVDATuringUserClient` (`libvulkan_nvturing.dylib`)
- [ ] **`M6.2`** Layer MoltenVK / Metal Bridge for Hardware 3D & Compute Dispatch on 24 SMs

---

## 3. Hardware Bring-Up Verification Matrix (`TU116` / GTX 1660 Ti)

| Key | Subsystem | Register / Class / Firmware | Linux VFIO | macOS XNU (`NVDATuring`) | Notes / Verification |
| :--- | :--- | :--- | :---: | :---: | :--- |
| `PCIE` | **PCIe Config Space** | `Vendor 0x10de, Device 0x2182` | ⬜ Pending | ⬜ Pending | `ioreg -l -p IODeviceTree | grep 2182` |
| `BAR0` | **BAR0 MMIO Mapping** | `16 MB @ PCI Offset 0x10` | ⬜ Pending | ⬜ Pending | Read `NV_PMC_BOOT_0` (`0x000000`) == `0x168000a1` |
| `BAR1` | **BAR1 VRAM Aperture** | `256 MB+ @ PCI Offset 0x14` | ⬜ Pending | ⬜ Pending | Write/Read pattern via `IODeviceMemory` |
| `BAR3` | **BAR3 Instance Mem** | `32 MB @ PCI Offset 0x1C` | ⬜ Pending | ⬜ Pending | RAMIN page directory allocation |
| `VBIOS` | **VBIOS & DCB 4.1** | `NV_PROM (0x300000)` | ⬜ Pending | ⬜ Pending | Parse `0x55AA`, `BIT`, connector table |
| `THERM` | **Thermals & Clocks** | `NV_THERM (0x020000)` | ⬜ Pending | ⬜ Pending | Read GPU die temp (°C) via `nvturing-ctl` |
| `MSI` | **MSI / MSI-X IRQ** | `NV_PMC_INTR_0 / IOFilterInterruptEventSource` | ⬜ Pending | ⬜ Pending | Receive timer/software interrupt in kext |
| `SEC2` | **SEC2 / Falcon Boot** | `acr_ucode_load + booter_load-tu116` | ⬜ Pending | ⬜ Pending | WPR2 region locked, GSP released from reset |
| `GSP` | **GSP RISC-V Runtime** | `gsp_tu116.bin RPC Queue` | ⬜ Pending | ⬜ Pending | `NV_VGPU_MSG_EVENT_GSP_INIT_DONE` received |
| `NVDISP` | **NVDisplay 3.0 Core** | `TURING_DISP_CORE_CHANNEL_A (0xc57d)` | ⬜ Pending | ⬜ Pending | Modeset HDMI/DP output to 1080p60 |
| `CURSOR` | **Hardware Cursor** | `TURING_DISP_CURSOR_CHANNEL_A (0xc57a)` | ⬜ Pending | ⬜ Pending | `IOFramebuffer::setCursorImage` |
| `GPFIFO` | **GPFIFO Ring** | `TURING_CHANNEL_GPFIFO_A (0xc46f)` | ⬜ Pending | ⬜ Pending | Doorbell ring + `NOP` semaphore release |
| `CE` | **DMA Copy Engine** | `TURING_DMA_COPY_A (0xc5b5)` | ⬜ Pending | ⬜ Pending | Async Sysmem -> VRAM DMA > 8 GB/s |
| `TWOD` | **2D Blit Engine** | `FERMI_TWOD_A (0x902d)` | ⬜ Pending | ⬜ Pending | Surface blit & GOB block-linear conversion |
| `SM3D` | **3D / Compute SMs** | `TURING_A (0xc597) / 0xc5c0` | ⬜ Pending | ⬜ Pending | NVK shader dispatch on 24 SMs (1,536 cores) |

---

## 4. CLI Progress Tracking Commands

Update tasks and hardware bring-up status from any workstation using `scripts/track.py` (automatically updates `tasks.json` and regenerates `PROGRESS.md`):

```bash
# Show live milestone & task summary:
python3 scripts/track.py status

# List all tasks (or filter by milestone M0..M6):
python3 scripts/track.py tasks --milestone M0

# Mark a task as completed with a verification note:
python3 scripts/track.py done M0.1 --note "Bound 10de:2182 and 10de:1aeb to vfio-pci on pve"

# Update a hardware matrix row:
python3 scripts/track.py hw BAR0 --linux pass --macos pass --note "PMC_BOOT_0 = 0x168000a1 verified"
```

---

## 5. Engineering Log

### 2026-11-16 — Project Kickoff & Architecture Specification
- Created `nv-turing-macos` repository on Forgejo (`https://git.example.com/user/nv-turing-macos`).
- Defined 7-milestone (20-week) roadmap targeting **NVIDIA GeForce GTX 1660 Ti (`TU116`, `10de:2182`)** on Proxmox host `pve` (`100.64.0.124`, AMD Ryzen 5 5500).
- Added `tasks.json` + `scripts/track.py` git-native tracker and `scripts/fetch_references.sh` for high-capacity build machines.
