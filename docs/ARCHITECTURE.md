# Technical Architecture Specification (`NVDATuring.kext`)

This document details the hardware architecture of the **NVIDIA GeForce GTX 1660 Ti (`TU116`)**, its PCIe/MMIO layout, the GSP (GPU System Processor) firmware architecture, and how NVIDIA's open-source kernel stack (`open-gpu-kernel-modules`) and Mesa's `NVK` map onto macOS's XNU `IOKit` / `IOFramebuffer` / `IOAcceleratorFamily2` interfaces.

---

## 1. TU116 Hardware & PCIe BAR Layout

### 1.1 PCI Functions on GTX 1660 Ti
A physical GeForce GTX 1660 Ti exposes up to 4 PCI functions on its PCIe x16 bus (`0000:XX:00.0` – `.3`):

| Function | Vendor : Device ID | Class | Description |
| :--- | :--- | :--- | :--- |
| `.0` | `10de:2182` | `0300` (VGA controller) | **TU116-400-A1 GPU** (24 SMs, 1,536 CUDA cores, 6 GB GDDR6, 192-bit bus) |
| `.1` | `10de:1aeb` | `0403` (Audio device) | TU116 High Definition Audio Controller (HDMI/DP audio) |
| `.2` | `10de:1aec` | `0c03` (USB XHCI) | TU116 USB 3.1 Host Controller (VirtualLink, optional by board vendor) |
| `.3` | `10de:1aed` | `0c80` (Serial bus) | TU116 USB-C UCSI Controller (optional by board vendor) |

### 1.2 PCIe Base Address Registers (Function `.0`)
- **BAR0 (`PCI Offset 0x10`, 32-bit, `16 MB` Non-Prefetchable):**
  Master MMIO register space for all GPU engines:
  - `0x000000 - 0x000FFF`: **`NV_PMC`** — Master Control, Silicon ID (`NV_PMC_BOOT_0` = `0x168000a1`), Engine Enables (`NV_PMC_ENABLE`), Top-level Interrupts.
  - `0x001000 - 0x001FFF`: **`NV_PBUS`** — Bus control, BAR0 window (`NV_PBUS_BAR0_WINDOW` at `0x001700` pointing into VRAM/RAMIN).
  - `0x002000 - 0x003FFF`: **`NV_PFIFO`** — Channel FIFO control & PBDMA (Pushbuffer DMA) status.
  - `0x009000 - 0x009FFF`: **`NV_PTIMER`** — GPU nanosecond timer (`0x009400` / `0x009410`).
  - `0x020000 - 0x020FFF`: **`NV_THERM`** — On-die thermal sensors & clock throttling.
  - `0x088000 - 0x088FFF`: **`NV_XP` / PCIe Config Mirror**.
  - `0x100000 - 0x100FFF`: **`NV_PFB`** — Framebuffer / GDDR6 memory controller configuration.
  - `0x101000 - 0x101FFF`: **`NV_PEXTDEV`** — Straps & crystal frequency (`NV_PEXTDEV_BOOT_0`).
  - `0x110000 - 0x113FFF`: **`NV_PGSP`** — **GPU System Processor (RISC-V / Falcon)** registers, mailboxes, and queue pointers.
  - `0x300000 - 0x3FFFFF`: **`NV_PROM`** — VBIOS ROM shadow aperture (up to 1 MB).
  - `0x400000 - 0x5FFFFF`: **`NV_PGRAPH`** — 2D/3D/Compute Graphics Engine (`TU116` TPCs/SMs).
  - `0x610000 - 0x6FFFFF`: **`NV_PDISP`** — **NVDisplay 3.0** Display Engine, SORs, DACs, and Head timing generators.
  - `0x700000 - 0x7FFFFF`: **`NV_PRAMIN`** — 1 MB sliding window into VRAM pointed to by `NV_PBUS_BAR0_WINDOW`.
  - `0x800000 - 0x8FFFFF`: **`NV_USERMODE`** — Memory-mapped doorbell (`NV_USERMODE_NOTIFY_CHANNEL_PENDING` at `+0x90`) for direct userspace GPFIFO submission.
- **BAR1 (`PCI Offset 0x14–0x18`, 64-bit Prefetchable, `256 MB` default or up to `8 GB` via Resizable BAR):**
  CPU-mapped window into GDDR6 VRAM, backed by BAR1 virtual memory page tables in RAMIN. Used for `IOFramebuffer` linear scanout, CPU staging buffers, and cursor planes.
- **BAR3 (`PCI Offset 0x1C–0x20`, 64-bit Prefetchable, `32 MB`):**
  CPU-mapped window for **RAMIN** (Instance Memory: channel contexts, page directories, and engine context blocks).

---

## 2. Turing Hardware Classes (`TU116`)

Every GPU engine in Turing is programmed by allocating objects of specific 16-bit hardware classes via NVRM (or GSP RPC) and submitting method/data pairs over a GPFIFO ring buffer:

| Engine / Subsystem | Class Name | Hex Class ID | Role in macOS Driver |
| :--- | :--- | :---: | :--- |
| **Display Core** | `TURING_DISP_CORE_CHANNEL_A` | `0xc57d` | Mode setting, SOR routing, head configuration (M4) |
| **Display Base / Window** | `TURING_DISP_WINDOW_CHANNEL_A` | `0xc57e` | Primary desktop scanout plane from VRAM (M4) |
| **Display Cursor** | `TURING_DISP_CURSOR_CHANNEL_A` | `0xc57a` | 64x64 / 256x256 RGBA hardware cursor plane (M4) |
| **GPFIFO Channel** | `TURING_CHANNEL_GPFIFO_A` | `0xc46f` | Ring buffer fetching pushbuffers from GPU VA space (M5) |
| **Usermode Doorbell** | `TURING_USERMODE_A` | `0xc461` | MMIO doorbell page for lockless userspace submission (M5) |
| **Async DMA Copy** | `TURING_DMA_COPY_A` | `0xc5b5` | High-speed PCIe <-> VRAM and tiled <-> linear DMA copies (M5) |
| **2D Blit Engine** | `FERMI_TWOD_A` | `0x902d` | Fast surface blits, color conversion, and solid fills (M5) |
| **3D Graphics Engine** | `TURING_A` | `0xc597` | Full graphics pipeline (Vertex/Tess/Geom/Raster/Fragment/Mesh) (M6) |
| **Compute Engine** | `TURING_COMPUTE_A` | `0xc5c0` | Dispatch compute shaders (QMD v2.2 — Queue Meta Data) on 24 SMs (M6) |

---

## 3. Porting `open-gpu-kernel-modules` to XNU (`os-interface-xnu.cpp`)

NVIDIA's open kernel driver separates OS-specific primitives from the core Resource Manager (`src/nvidia/`) and Modeset (`src/nvidia-modeset/`) engines.

### 3.1 Core `os-interface.h` Mapping to XNU IOKit

| `os-interface.h` Function Group | Linux Implementation (`nv-linux.h`) | macOS XNU Implementation (`os-interface-xnu.cpp`) |
| :--- | :--- | :--- |
| `os_alloc_mem` / `os_free_mem` | `kmalloc` / `vmalloc` / `kfree` | `IOMallocType` / `IOMallocData` / `IOFreeData` (or `IOMalloc` / `IOFree`) |
| `os_alloc_contig_pages` | `alloc_pages(GFP_DMA32)` | `IOBufferMemoryDescriptor::inTaskWithPhysicalMask(kernel_task, kIODirectionInOut \| kIOMemoryPhysicallyContiguous, size, mask)` |
| `os_map_kernel_space` | `ioremap` / `ioremap_wc` | `IOPCIDevice::mapDeviceMemoryWithIndex` / `IOMemoryDescriptor::map(kIOMapInhibitCache / kIOMapWriteCombineCache)` |
| `os_alloc_spinlock` / `os_acquire_spinlock` | `spin_lock_irqsave` | `IOSimpleLockAlloc` / `IOSimpleLockLockDisableInterrupt` |
| `os_alloc_mutex` / `os_acquire_mutex` | `mutex_lock` | `IOLockAlloc` / `IOLockLock` |
| `os_alloc_sema` / `os_acquire_sema` | `down` / `up` | `IOSema` or `IOLock` + `IOLockSleep` / `IOLockWakeup` |
| `os_schedule` / `os_delay` / `os_delay_us` | `schedule()` / `msleep()` / `udelay()` | `IOSleep(ms)` / `IODelay(us)` |
| `os_pci_init_handle` / `os_pci_read_*` | `pci_read_config_*` | `IOPCIDevice::configRead8` / `configRead16` / `configRead32` |
| `os_queue_work_item` | `schedule_work` | `IOWorkLoop::runAction` or `thread_call_enter` |

### 3.2 GSP Firmware Boot Sequence on `TU116`
Unlike Maxwell/Pascal where the host CPU directly programs hundreds of clock/power/display tables, on `TU116` the host CPU (`NVRM`) executes a 4-step GSP bootstrap:
1. **Allocate Radix3 Page Tables & System Memory Buffers:** Host allocates physically contiguous pages for the GSP Firmware image (`gsp_tu116.bin`, ~35 MB) and builds a 3-level radix page table so the GPU's Falcon/RISC-V DMA engine can read it from non-contiguous guest physical memory.
2. **Setup WPR2 (Write-Protected Region 2) in Top-of-VRAM:** Host loads `acr_ucode_load` / `booter_load-tu116` onto the **SEC2 Falcon** engine in High-Secure (HS) mode.
3. **Authenticate & Boot GSP RISC-V Core:** `booter_load` copies `gsp_tu116.bin` into WPR2 at the top of the 6 GB GDDR6 VRAM, verifies the NVIDIA hardware RSA signature against on-die fuses, and releases the GSP RISC-V core from reset.
4. **RPC Ring Handshake:** Host and GSP communicate over two shared-memory ring buffers (`cmdq` CPU->GSP and `msgq` GSP->CPU). Once GSP posts `NV_VGPU_MSG_EVENT_GSP_INIT_DONE`, all subsequent `NvRmAlloc` / `NvRmControl` calls are serialized as RPC messages to the GSP!

---

## 4. macOS Graphics Integration Strategy

### Tier A: `NVDATuringFramebuffer` (`IOFramebuffer`)
- Subclasses `IOFramebuffer` directly.
- During Milestone 4.1 (pre-NVKMS or fallback), uses the UEFI GOP / VBIOS mode or sets up a linear scanout window in BAR1 and returns it via `getApertureRange(kIOFBSystemAperture)`.
- During Milestone 4.2, links against `nvidia-modeset` (`NVKMS`) compiled into the kext. When `WindowServer` calls `setDisplayMode(mode, depth)`, `NVDATuringFramebuffer` invokes `nvKmsIoctl(NVKMS_IOCTL_SET_MODE)` which drives `TURING_DISP_CORE_CHANNEL_A` (`0xc57d`) over the GSP/RM interface.

### Tier B: Userspace 3D/Compute via Mesa `NVK` + a Metal-on-Vulkan layer vs. `IOAcceleratorFamily2`
Rather than blocking 3D/Compute behind a 100% reverse-engineered implementation of Apple's undocumented private `MTLCompilerService` XPC protocol:
1. **Fast-Path 3D/Compute (M5–M6.1):**
   - Expose `NVDATuringUserClient` (`IOUserClient`) supporting 6 core selectors:
     1. `kNVTuringMethodGetDeviceInfo` (query arch, SM count, VRAM size, BAR offsets)
     2. `kNVTuringMethodAllocBOSysmem` / `kNVTuringMethodAllocBOVram` (allocate `IOMemoryDescriptor` + map into GPU VA space via NVRM)
     3. `kNVTuringMethodVMMap` / `kNVTuringMethodVMUnmap` (bind BO into `NV50_MEMORY_VIRTUAL`)
     4. `kNVTuringMethodChannelAlloc` (allocate `TURING_CHANNEL_GPFIFO_A` + map `NV_USERMODE` doorbell to task)
     5. `kNVTuringMethodSubmitPushbuf` (kick GPFIFO + wait/signal timeline syncpoint)
   - Port Mesa's **NVK** (`src/nouveau/vulkan`) winsys backend (~1,200 lines of C in `nvk_ws_drm.c`) to call `IOConnectCallMethod` against `NVDATuringUserClient`.
   - This immediately gives macOS userspace **full Vulkan 1.3 + NAK shader compilation** on the GTX 1660 Ti.
   - **This does not give apps Metal.** MoltenVK implements Vulkan *on top of* Metal, so it needs a working Metal device underneath. Metal apps and `WindowServer` need the opposite: a Metal driver bundle written on top of Vulkan, plus an AIR-to-SPIR-V shader translator. See [`STRATEGY_REVIEW.md`](./STRATEGY_REVIEW.md).
2. **Native `WindowServer` Compositing Path (M5.3 / M6.2):**
   - Implement `NVDATuringAccelerator` (`IOGraphicsAccelerator2`) for `IOSurface` zero-copy sharing and 2D/Copy Engine compositing blits in `WindowServer`.
