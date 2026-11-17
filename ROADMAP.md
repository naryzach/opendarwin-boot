# Engineering Roadmap & Milestones (`nv-turing-macos`)

This document defines the end-to-end engineering plan, timelines, deliverables, and verification gates for bringing up the **NVIDIA GeForce GTX 1660 Ti (`TU116`, PCI `10de:2182`)** on macOS via Proxmox VFIO passthrough.

---

## Executive Timeline Summary (20-Week Plan)

| Milestone | Title | Target Timeline | Core Deliverable | Exit / Verification Gate |
| :--- | :--- | :--- | :--- | :--- |
| **M0** | **Proxmox Testbed, VFIO & Kernel Debug Harness** | **Weeks 1–2** | macOS VM on `pve` with 1660 Ti passed through (`vfio-pci`), serial console, and LLDB/KDK setup | `ioreg -l` inside macOS shows `pci10de,2182` & `pci10de,1aeb`; unsigned test kext loads & logs via serial |
| **M1** | **Reference Corpus, Symbol Mapping & Clean-Room RE** | **Weeks 3–4** | Indexed `open-gpu-kernel-modules` (TU116), `open-gpu-doc`, KDK headers, and Web Driver (`387.10.10.10.40.140`) vtable map | Complete class/vtable specification mapping `NVRM` calls to XNU `IOPCIDevice`, `IOFramebuffer`, and `IOAcceleratorFamily2` |
| **M2** | **Skeleton Kext, PCIe BAR Bring-Up & VBIOS Extraction** | **Weeks 5–7** | `NVDATuringStartup.kext` matching `pci10de,2182`, mapping BAR0/BAR1/BAR3, reading `PMC_BOOT_0` & VBIOS | Kext reads `PMC_BOOT_0 == 0x168000a1` (TU116), parses DCB/connector tables from VBIOS, and maps BAR1 VRAM cleanly |
| **M3** | **XNU OS Abstraction Layer & GSP Firmware Boot** | **Weeks 8–11** | Port of `os-interface.h` to XNU (`os-interface-xnu.cpp`) + `gsp_tu116.bin` RISC-V GSP boot via `booter_load` | TU116 GSP boots `gsp_tu116.bin` to `GSP_INIT_DONE` RPC message; clocks, thermals, and VRAM controller initialized |
| **M4** | **Display Engine (`NVDisplay 3.0`) & `IOFramebuffer`** | **Weeks 12–15** | `NVDATuringFramebuffer.kext` + `nvidia-modeset` (NVKMS) port driving physical HDMI/DP outputs & BAR1 scanout | macOS `WindowServer` boots to desktop on physical HDMI/DP monitor (or high-speed BAR1 framebuffer) with mode switching & hardware cursor |
| **M5** | **GPFIFO Channels, DMA Copy Engine & 2D Blit Acceleration** | **Weeks 16–18** | `NVDATuringAccelerator.kext` (`IOAcceleratorFamily2`) + `IOUserClient` allocating `TURING_CHANNEL_GPFIFO_A` (`0xc46f`) & Copy Engine (`0xc5b5`) | Userland test tool & WindowServer submit pushbuffers via GPFIFO; async VRAM-to-VRAM and Sysmem-to-VRAM DMA blits pass verification |
| **M6** | **3D / Compute Pipeline (`TURING_A` / `0xc597`) & Metal/Vulkan Bridge** | **Weeks 19–20+** | Userspace driver bridge (`NVK` / `MoltenVK` over `NVDATuringUserClient` or `GeForceMTLDriver` shim) | Triangle render + compute shader dispatch executing on TU116 SMs from macOS userspace |

---

## Detailed Milestone Breakdown

### Milestone 0: Proxmox Testbed, VFIO & Kernel Debug Harness (Weeks 1–2)
**Objective:** Establish a zero-friction kernel development and hardware trace loop where a kernel panic takes <10 seconds to snapshot-revert and every MMIO read/write to the 1660 Ti can be logged from the Proxmox host.

#### Tasks
- [ ] **M0.1 — Host IOMMU & VFIO Configuration on `pve` (`100.64.0.124`):**
  - Enable `amd_iommu=on iommu=pt` in `/etc/kernel/cmdline` or `/etc/default/grub` on the Ryzen 5 5500 host.
  - Blacklist `nouveau`, `nvidia`, `nvidiafb`, and `snd_hda_intel` (for the GPU's audio function) in `/etc/modprobe.d/blacklist-nvidia.conf`.
  - Bind PCI IDs `10de:2182` (TU116 VGA) and `10de:1aeb` (TU116 Audio) + `10de:1aec` (USB-C UCSI) / `10de:1aed` (Serial bus, if present on card) to `vfio-pci`.
  - Dump and verify clean VBIOS ROM (`tu116_1660ti.rom`) from the card for QEMU `romfile=` passthrough if the primary PCIe slot shadows VBIOS.
- [ ] **M0.2 — macOS Guest VM Provisioning (`qm` CLI):**
  - Deploy macOS Ventura (13) or Monterey (12) on Proxmox using OpenCore (`KVM-Opencore`), `q35` machine type, OVMF UEFI, and VirtIO storage/network.
  - Configure **Dual-Display Topology**:
    - Display 0: QEMU Standard VGA / VirtIO-GPU (`vga: vmware`) accessible via Proxmox noVNC for guaranteed recovery access.
    - Display 1: Passed-through GTX 1660 Ti (`hostpci0: 0000:XX:00,pcie=1,x-vga=0`).
- [ ] **M0.3 — XNU Kernel Debugging & Serial Console:**
  - Configure OpenCore `NVRAM -> 7C436110-AB2A-4BBB-A880-FE41995C9F82 -> boot-args`:
    `"-v keepsyms=1 debug=0x14e kext-dev-mode=1 amfi_get_out_of_my_way=1 ngfxcompat=1"`
  - Disable SIP (`csr-active-config = EF0F0000`) so unsigned kexts load from `/Library/Extensions`.
  - Attach QEMU `-serial unix:/tmp/macos-serial.sock,server,nowait` on `pve` for real-time capture of `IOLog` / `kprintf` and panic backtraces.
  - Install matching Apple **Kernel Debug Kit (KDK)** inside the VM and on the build workstation.
- [ ] **M0.4 — QEMU VFIO MMIO Trace Harness:**
  - Configure QEMU trace events (`trace:vfio_region_read`, `trace:vfio_region_write`, `trace:vfio_msix_*`) on `pve` so host-side scripts can log every register read/write made by our kext to BAR0.

**Verification Gate (M0):**
- `ioreg -l -p IODeviceTree | grep -i 10de` inside macOS displays the GTX 1660 Ti (`vendor-id = <de100000>`, `device-id = <82210000>`) with valid assigned PCIe BAR ranges.
- A minimal "Hello World" `IOPCIDevice` kext loads via `kmutil load`, prints to `/tmp/macos-serial.sock` on `pve`, and unloads cleanly.

---

### Milestone 1: Reference Corpus, Symbol Mapping & Clean-Room RE (Weeks 3–4)
**Objective:** Assemble all open-source Turing code/docs and extract the macOS IOKit ABI patterns from the final High Sierra Web Driver (`387.10.10.10.40.140`).

#### Tasks
- [ ] **M1.1 — Fetch & Index Open-Source Turing Sources (`scripts/fetch_references.sh`):**
  - Clone `NVIDIA/open-gpu-kernel-modules` (tag `560.35.03` or `550.x`), focusing on:
    - `src/nvidia/arch/nvalloc/unix/` (OS entrypoint glue)
    - `src/nvidia/inc/os/os-interface.h` (exact functions the XNU shim must provide)
    - `src/nvidia/src/kernel/gpu/gsp/` (TU116 GSP initialization & RPC queues)
    - `src/nvidia/generated/` (auto-generated HAL bindings for `TU102` / `TU116`)
    - `src/nvidia-modeset/` (`NVKMS` display engine for `NVDisplay 3.0`)
  - Clone `NVIDIA/open-gpu-doc` (`manuals/turing/tu102/`, `dcb/`, `vbios/`).
  - Clone `mesa/src/nouveau/` (`nvk`, `nak`, `nv_push`, `clc`, and Turing class headers `cl502d.h`, `clc46f.h`, `clc597.h`, `clc5b5.h`, `clc5c0.h`).
- [ ] **M1.2 — Extract & Analyze macOS Web Driver (`387.10.10.10.40.140`):**
  - Unpack `NVDAStartupWeb.kext`, `NVDAResmanWeb.kext`, `NVDAGP100HalWeb.kext`, `GeForceWeb.kext`, and `GeForceMTLDriverWeb.bundle`.
  - Run `iometa` / `nm -m` / Ghidra headless scripts to dump:
    - Exact `OSMetaClass` hierarchy and vtable layouts for `NVDA` (`IOFramebuffer` subclass) and `nvAccelerator` (`IOGraphicsAccelerator2` subclass).
    - All `os_*` functions implemented in `NVDAResmanWeb.kext` (which directly correspond to `os-interface.h` in `open-gpu-kernel-modules`!).
- [ ] **M1.3 — Author XNU-to-NVRM Function Mapping Specification:**
  - Document the 1:1 mapping between `NVDAResmanWeb`'s `os_*` symbols on XNU and `open-gpu-kernel-modules`'s `os-interface.h`.

**Verification Gate (M1):**
- Complete mapping document (`docs/OS_INTERFACE_MAP.md`) covering memory allocation, PCI config space, BAR mapping, spinlocks/mutexes, workqueues, timers, and MSI/MSI-X interrupt registration in XNU.

---

### Milestone 2: Skeleton Kext, PCIe BAR Bring-Up & VBIOS Extraction (Weeks 5–7)
**Objective:** Build `NVDATuringStartup.kext` that matches `pci10de,2182`, enables PCIe bus mastering & memory space, maps BAR0/BAR1/BAR3, verifies the TU116 silicon revision, and extracts/parses the VBIOS image.

#### Tasks
- [ ] **M2.1 — `NVDATuringStartup` IOKit Provider & PCIe Configuration:**
  - Subclass `IOService` matching `IOPCIDevice` with `IOPCIMatch = "0x218210de"`.
  - Enable `kIOPCICommandMemorySpace | kIOPCICommandBusMaster`.
  - Query and map PCIe Base Address Registers via `IOPCIDevice::mapDeviceMemoryWithRegister`:
    - **BAR0 (`0x10`):** 16 MB MMIO register space (`NV_PMC`, `NV_PBUS`, `NV_PFIFO`, `NV_PDISP`, `NV_PGSP`).
    - **BAR1 (`0x14`/`0x18`, 64-bit):** 256 MB+ CPU-visible VRAM aperture.
    - **BAR3 (`0x1C`/`0x20`, 64-bit):** 32 MB RAMIN (Instance Memory / Page Tables).
- [ ] **M2.2 — Silicon Identification & Master Enable (`NV_PMC`):**
  - Read `NV_PMC_BOOT_0` (`BAR0 + 0x000000`): verify architecture `0x168` (`TU116`, full value `0x168000a1`).
  - Read `NV_PMC_ENABLE` (`BAR0 + 0x000200`) and verify engine bitmask.
  - Read strap registers (`NV_PEXTDEV_BOOT_0` at `0x101000`) for crystal frequency and BAR sizing.
- [ ] **M2.3 — VBIOS Extraction & DCB Parser:**
  - Read VBIOS from `NV_PROM` (`BAR0 + 0x300000`, up to 1 MB) or shadow RAMIN (`BAR0 + 0x700000`).
  - Verify `0x55AA` ROM header, locate PCI Data Structure (`PCIR`) and BIT (`BIT\0` — BIOS Information Table).
  - Parse DCB (Device Control Block) 4.1 tables to enumerate physical HDMI / DisplayPort connectors, SOR (Serial Output Resource) links, and GPIO pins on the GTX 1660 Ti.
- [ ] **M2.4 — Userspace Diagnostic CLI (`nvturing-ctl`):**
  - Create an `IOUserClient` (`NVDATuringDiagUserClient`) and companion CLI tool `nvturing-ctl` that prints live GPU registers, BAR addresses, VBIOS version, thermals (`NV_THERM`), and fan tach from macOS userspace.

**Verification Gate (M2):**
- Running `nvturing-ctl info` inside the macOS VM outputs `Chip: TU116 (0x168000a1)`, valid VBIOS version string, parsed HDMI/DP connector topology, current GPU die temperature in °C, and passes a 64 MB BAR1 VRAM read/write pattern test.

---

### Milestone 3: XNU OS Abstraction Layer & GSP Firmware Boot (Weeks 8–11)
**Objective:** Compile NVIDIA's open-source Resource Manager (`NVRM` from `open-gpu-kernel-modules`) for XNU kernel space by implementing `os-interface-xnu.cpp`, and boot the signed Turing GSP firmware (`gsp_tu116.bin`) on the 1660 Ti.

#### Tasks
- [ ] **M3.1 — Cross-Compilation Build System for `src/nvidia/` to XNU Kext:**
  - Configure Clang/Xcode kext build flags (`-mkernel -fapple-kext -nostdinc -fno-builtin -fno-exceptions -fno-rtti`) alongside NVRM's C-style object system (`NVOC` — NVIDIA Object C preprocessor).
  - Stub unused Linux-specific subsystems (e.g., UVM, Tegra/SOC paths, SLI) and isolate `TU102`/`TU116` HAL modules.
- [ ] **M3.2 — Implement `os-interface-xnu.cpp`:**
  - **Memory:** `os_alloc_mem` / `os_free_mem` (`IOMalloc` / `IOFree`), `os_alloc_contig_pages` / `os_alloc_pages` (`IOBufferMemoryDescriptor::inTaskWithPhysicalMask` with `kIOMemoryPhysicallyContiguous` for DMA & GSP radix3 page tables).
  - **Synchronization:** `os_alloc_spinlock` (`IOSimpleLock`), `os_alloc_mutex` (`IOLock`), `os_acquire_sema` (`IOSleep` / `IOWakeup`).
  - **Timers & Delay:** `os_delay` (`IOSleep`), `os_delay_us` (`IODelay`), `os_get_current_time` (`clock_get_uptime`).
  - **PCI & Interrupts:** `os_pci_read_*` / `os_pci_write_*` (`IOPCIDevice` config accessors) and `IOInterruptEventSource` / `IOFilterInterruptEventSource` for MSI handling.
- [ ] **M3.3 — Firmware Packaging & GSP Falcon/RISC-V Boot (`gsp_tu116.bin`):**
  - Extract official signed firmware blobs from Linux `nvidia-firmware` (`560.35.03`):
    - `gsp_tu116.bin` (GSP RM runtime)
    - `booter_load-tu116` & `booter_unload-tu116` (SEC2/Falcon HS microcode that authenticates and starts GSP)
    - `acr_ucode_load-tu116` (Access Control Region setup for WPR2 — Write Protected Region in VRAM)
  - Load firmware via `OSKextRequestResource` or embedded kext section.
  - Execute WPR2 carving in high VRAM, run `booter_load` on SEC2 Falcon, boot GSP RISC-V core, and establish the CPU<->GSP shared memory message/status queues (`GSP_MSG_QUEUE`).

**Verification Gate (M3):**
- GSP firmware boots to completion (`NV_PGSP_QUEUE_HEAD` / RPC handshake completes with `NV_VGPU_MSG_EVENT_GSP_INIT_DONE`).
- NVRM successfully queries total VRAM (`6144 MB GDDR6`), memory clock, graphics clock, and power state via GSP RPC.

---

### Milestone 4: Display Engine (`NVDisplay 3.0`) & `IOFramebuffer` (Weeks 12–15)
**Objective:** Bring up `NVDATuringFramebuffer` (subclassing `IOFramebuffer`) backed by `nvidia-modeset` (`NVKMS`) so macOS `WindowServer` renders the desktop directly to the GTX 1660 Ti's VRAM and drives physical HDMI/DisplayPort displays (or Looking Glass / BAR1 capture).

#### Tasks
- [ ] **M4.1 — Minimal `IOFramebuffer` Bring-Up (Linear BAR1 Scanout):**
  - Implement `NVDATuringFramebuffer : public IOFramebuffer`:
    - `getApertureRange(kIOFBSystemAperture)` returning an `IODeviceMemory` subrange inside BAR1 VRAM.
    - `getPixelInformation()`, `getCurrentDisplayMode()`, `getDisplayModes()`, `setDisplayMode()`.
    - `enableController()`, `getConnectionCount()`, `getAttributeForConnection()`.
  - Verify `WindowServer` attaches to `NVDATuringFramebuffer` and paints the macOS desktop into BAR1 VRAM (`nvturing-ctl dump-fb` saves a valid PNG of the macOS login screen from VRAM!).
- [ ] **M4.2 — Port `nvidia-modeset` (`NVKMS`) OS Layer (`nvidia-modeset-os-interface-xnu.cpp`):**
  - Port the lightweight `nvkms-*` OS glue (~35 functions: malloc, timers, ref_ptr, RM call dispatch `nvRmApiControl`).
  - Initialize `NVDisplay 3.0` core channel (`TURING_DISP_CORE_CHANNEL_A` / `0xc57d`) and base/window channels (`0xc57e`).
- [ ] **M4.3 — Physical Connector Detection, EDID, Modesetting & Hardware Cursor:**
  - Wire `NVKMS` connector hotplug & EDID read to `IOFramebuffer::handleEvent(kIOFBNotifyDisplayModeWillChange)`.
  - Implement hardware cursor plane (`setCursorImage`, `setCursorState`) using `TURING_DISP_CURSOR_CHANNEL_A` (`0xc57a`) to eliminate software cursor tearing.
  - Implement VBlank interrupt delivery (`IOFBWaitForVBL` / `DeferredVBL`) to clock `WindowServer` at native 60Hz/120Hz/144Hz.

**Verification Gate (M4):**
- Plugging a physical monitor (or HDMI dummy plug) into the GTX 1660 Ti displays the native macOS desktop at 1080p/1440p/4K @ 60Hz+, with resolution switching in System Settings -> Displays and hardware cursor acceleration.

---

### Milestone 5: GPFIFO Channels, DMA Copy Engine & 2D Acceleration (Weeks 16–18)
**Objective:** Expose hardware command rings (`TURING_CHANNEL_GPFIFO_A` / `0xc46f`) and the asynchronous DMA Copy Engine (`TURING_DMA_COPY_A` / `0xc5b5`) + 2D Engine (`FERMI_TWOD_A` / `0x902d`) to accelerate memory transfers and `WindowServer` surface blits.

#### Tasks
- [ ] **M5.1 — GPU Virtual Memory (`GMMU`) & Channel Allocation:**
  - Use NVRM APIs (`NvRmAlloc` with `NV01_DEVICE_0`, `NV20_SUBDEVICE_0`, `NV50_MEMORY_VIRTUAL`, `TURING_CHANNEL_GPFIFO_A`) to allocate GPU virtual address spaces and usermode-mapped GPFIFO ring buffers + Doorbell registers (`NV_USERMODE` BAR0 page).
- [ ] **M5.2 — Copy Engine (`0xc5b5`) & 2D Engine (`0x902d`) Verification:**
  - Build a userspace pushbuffer test suite (`nvturing-test-dma`) that constructs Turing GPFIFO methods (`NV_PUSH` headers from Mesa `nvk`) to:
    - Execute async Sysmem -> VRAM and VRAM -> VRAM copies via `TURING_DMA_COPY_A`.
    - Execute pitch-to-block-linear (`GOB` tiling) and color-fill/blit operations via `FERMI_TWOD_A`.
    - Signal completion semaphores and trigger MSI interrupts back to `IOEventSource`.
- [ ] **M5.3 — `IOAcceleratorFamily2` (`IOGraphicsAccelerator2`) Skeleton:**
  - Implement `NVDATuringAccelerator : public IOGraphicsAccelerator2` and `IOSurface` backing mappings so `WindowServer` surfaces reside in GPU-accessible memory rather than CPU-only heap.

**Verification Gate (M5):**
- `nvturing-test-dma` achieves >8 GB/s PCIe DMA throughput and >100 GB/s internal GDDR6 VRAM copy bandwidth via GPFIFO pushbuffers with zero channel faults (`MMU FAULT` / `PBDMA INTR`).

---

### Milestone 6: 3D / Compute Pipeline (`TURING_A`) & Metal/Vulkan Bridge (Weeks 19–20+)
**Objective:** Execute 3D graphics (`TURING_A` / `0xc597`) and compute shaders (`TURING_COMPUTE_A` / `0xc5c0`) on the GTX 1660 Ti's 24 Streaming Multiprocessors (1,536 CUDA cores) from macOS userspace, and bridge to macOS applications.

#### Tasks
- [ ] **M6.1 — Port Mesa `NVK` & `NAK` Shader Compiler to macOS Userspace (`libvulkan_nvturing.dylib`):**
  - Mesa's **NVK** (open-source Turing+ Vulkan driver) + **NAK** (Rust/C Turing ISA shader compiler) already generate native `TU116` (`SM_75`) machine code and `0xc597` / `0xc5c0` pushbuffers.
  - Replace NVK's Linux `drm_nouveau` ioctl backend (`nouveau_ws_device` / `nouveau_ws_context` / `VM_BIND` / `EXEC`) with calls to our `NVDATuringUserClient` (`IOConnectCallMethod` wrapping NVRM channel/VA allocations).
- [ ] **M6.2 — Metal-over-Vulkan / `IOAccelerator` Integration:**
  - Layer **MoltenVK** (or custom `MTLDevice` wrapper) on top of `libvulkan_nvturing.dylib` so Metal apps and test harnesses dispatch directly to the GTX 1660 Ti via NVK -> `NVDATuringUserClient` -> `NVDATuring.kext`.
  - Evaluate secondary path: adapting `GeForceMTLDriverWeb.bundle` (`GP100` -> `TU116` class ID & ISA header patch) for native `WindowServer` Metal compositing.

**Verification Gate (M6):**
- `vulkaninfo` and `vkcube` / Metal compute benchmarks run natively on macOS, reporting `NVIDIA GeForce GTX 1660 Ti (TU116)` with hardware shader execution on all 24 SMs.

---

## Risk Register & Mitigations

| Risk | Impact | Likelihood | Mitigation Strategy |
| :--- | :--- | :--- | :--- |
| **GSP Firmware WPR2 / SEC2 Falcon Boot Failure under VFIO** | High | Medium | Verify VBIOS ROM clean handoff in QEMU (`romfile=`); compare BAR0 MMIO trace of Linux `nvidia.ko` booting the exact same 1660 Ti on `pve` against our XNU kext's trace. |
| **Apple Private `IOAcceleratorFamily2` Vtable Drift Across macOS Versions** | High | High | Pin initial target to a single macOS build + matching Apple KDK (e.g., Monterey 12.7.x or Ventura 13.6.x) where `IOAcceleratorFamily2` symbols are present in the KDK; decouple `IOFramebuffer` (M4) and `NVK` Vulkan bridge (M6.1) from private `IOAcceleratorFamily2` internals. |
| **PCIe Reset Bug / D3cold Hang on VM Reboot** | Medium | Low | Turing (`TU116`) implements functional PCIe FLR (Function Level Reset); verify FLR in `pve` and hook `IOPCIDevice` power state transitions cleanly. |
