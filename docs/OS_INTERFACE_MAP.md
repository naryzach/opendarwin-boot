# XNU-to-NVRM & NVKMS OS Interface Mapping Specification (`M1.3`)

This specification maps the OS abstraction interfaces in NVIDIA's open-source kernel modules (`open-gpu-kernel-modules` `560.35.03`) onto Apple XNU / IOKit kernel primitives, cross-referenced directly against the extracted symbol tables and XNU imports of NVIDIA's final macOS Web Driver (`387.10.10.10.40.140`: `NVDAStartupWeb.kext`, `NVDAResmanWeb.kext`, and `GeForceWeb.kext`).

---

## 1. Observed High Sierra Web Driver (`387.10.10.10.40.140`) Class & Symbol Architecture

Inspection of the unpacked Mach-O kexts via `llvm-nm` establishes the exact IOKit pattern NVIDIA used on macOS:

| Kext Binary | Primary `OSMetaClass` / C++ Classes | Superclass / Kernel Role |
| :--- | :--- | :--- |
| **`NVDAStartupWeb.kext`** | `NVDAStartupWeb` | `IOService` — `probe(IOService*, int*)` inspects PCI config/BAR0 `PMC_BOOT_0` and creates/enables the driver nub (`createDriverNub` / `enableDriverNub`). |
| **`NVDAResmanWeb.kext`** | `NVDA`, `NVDC`, `NVDAUser`, `NVDCUserClient` | `NVDA` subclasses `IONDRVFramebuffer` (`IOFramebuffer`), hosting `rmStart`/`rmStop`, `doDriverIO`, VBL/Hotplug interrupts (`VSLNewInterruptService`, `VSLDoInterruptService`), and `IOBufferMemoryDescriptor`/`IODMACommand` RM glue. |
| **`GeForceWeb.kext`** | `nvAccelerator`, `nvAcceleratorParent`, `nvPascalHAL`, `nvGpFifoChannel`, `nvVidMemory`, `nvSysMemory`, `nvSharedUserClient` | `IOGraphicsAccelerator2` / `IOAccelDevice2` / `IOAccelShared2` / `IOAccelTask` — channel/pushbuffer/surface lifecycle and GPU virtual address spaces. |

### Key Verified XNU Imports in `NVDAResmanWeb.kext`
- **Memory & DMA:** `IOMalloc`, `IOFree`, `IOMallocAligned`, `IOFreeAligned`, `IOMallocPageable`, `IOFreePageable`, `IOBufferMemoryDescriptor::inTaskWithOptions`, `IOMemoryDescriptor::withAddress`, `IOMemoryDescriptor::withAddressRange`, `IOMemoryDescriptor::withOptions`, `IOMemoryDescriptor::createMappingInTask`, `IODMACommand::withSpecification`, `IODMACommand::OutputHost64`.
- **PCIe & BAR Mapping:** `IOPCIDevice::extendedConfigRead{8,16,32}`, `IOPCIDevice::extendedConfigWrite{8,16,32}`, `IOService::getDeviceMemoryWithIndex`, `IOService::mapDeviceMemoryWithIndex`, `IODeviceMemory::withRange`, `IODeviceMemory::withSubRange`.
- **Synchronization:** `IOLockAlloc`/`Lock`/`Unlock`/`Free`, `IORecursiveLockAlloc`/`Lock`/`TryLock`/`Unlock`/`Free`, `OSCompareAndSwap`.
- **Scheduling, Timers & Interrupts:** `IOSleep`, `IODelay`, `IOPause`, `thread_call_allocate`, `thread_call_enter1`, `thread_call_enter1_delayed`, `thread_call_cancel`, `thread_call_free`, `clock_get_uptime`, `clock_get_system_microtime`, `clock_interval_to_absolutetime_interval`, `clock_interval_to_deadline`, `IOFilterInterruptEventSource::filterInterruptEventSource`, `IOInterruptEventSource::interruptEventSource`.
- **Framebuffer & VSL:** `IONDRVFramebuffer::doControl`, `IONDRVFramebuffer::doStatus`, `VSLNewInterruptService`, `VSLDoInterruptService`, `VSLDisposeInterruptService`, `VSLPrepareCursorForHardwareCursor`.

---

## 2. `NVRM` Core `os-interface.h` -> XNU Mapping (`src/nvidia/arch/nvalloc/unix/include/os-interface.h`)

`open-gpu-kernel-modules` defines **141 `os_*` functions** in `os-interface.h`. Below is the 1:1 implementation plan for `os-interface-xnu.cpp`, grouped by subsystem and prioritized for `TU116` GSP bring-up.

### 2.1 Memory Allocation, DMA Pages & Mappings

| `os-interface.h` Function(s) | Linux Reference (`os-interface.c`) | XNU Implementation (`os-interface-xnu.cpp`) | Notes |
| :--- | :--- | :--- | :--- |
| `os_alloc_mem` / `os_free_mem` | `kmalloc` / `vmalloc` / `kfree` | `IOMallocData` / `IOFreeData` (Monterey+) or `IOMalloc` / `IOFree` | Track allocation size in header or use `IOMallocZero` wrapper. |
| `os_alloc_pages_node` / `os_free_pages_phys` | `alloc_pages_node` / `__free_pages` | `IOBufferMemoryDescriptor::inTaskWithPhysicalMask(kernel_task, kIODirectionInOut \| kIOMemoryPhysicallyContiguous, size, physMask)` + `IODMACommand::OutputHost64` | Required for GSP `gsp_tu116.bin` Radix3 page tables and GPFIFO/pushbuffers. |
| `os_get_page` / `os_put_page` / `os_get_page_refcount` / `os_count_tail_pages` | `get_page` / `put_page` | `IOMemoryDescriptor::retain()` / `release()` | Reference-counted page descriptor wrapper. |
| `os_lock_user_pages` / `os_unlock_user_pages` | `pin_user_pages` | `IOMemoryDescriptor::withAddressRange(addr, len, kIODirectionInOut, current_task())` + `prepare()` / `complete()` | Used when mapping userspace Vulkan/Compute staging buffers. |
| `os_map_kernel_space` / `os_unmap_kernel_space` | `ioremap` / `ioremap_wc` / `iounmap` | `IODeviceMemory::withRange(start, size)->map(kIOMapInhibitCache \| kIOMapWriteCombineCache)` | Map BAR0 (UC), BAR1 VRAM (WC), BAR3 RAMIN (UC/WC). |
| `os_map_user_space` / `os_unmap_user_space` | `remap_pfn_range` | `IOMemoryDescriptor::createMappingInTask(task, 0, kIOMapAnywhere, offset, size)` | Used inside `IOUserClient::clientMemoryForType`. |
| `os_flush_cpu_cache_all` / `os_flush_user_cache` / `os_flush_cpu_write_combine_buffer` | `wbinvd` / `sfence` | `cache_flush` / `asm volatile("sfence" ::: "memory")` + `OSMemoryBarrier()` | Crucial before ringing `NV_USERMODE` doorbell or GSP queue head. |

### 2.2 Synchronization & Concurrency

| `os-interface.h` Function(s) | XNU Implementation | Notes |
| :--- | :--- | :--- |
| `os_alloc_spinlock` / `os_free_spinlock` | `IOSimpleLockAlloc()` / `IOSimpleLockFree()` | Non-blocking spinlocks safe in interrupt context. |
| `os_acquire_spinlock` / `os_release_spinlock` | `IOSimpleLockLockDisableInterrupt()` / `IOSimpleLockUnlockEnableInterrupt()` | Returns `IOInterruptState` token matching `oldIrql`. |
| `os_alloc_mutex` / `os_free_mutex` / `os_acquire_mutex` / `os_cond_acquire_mutex` / `os_release_mutex` | `IOLockAlloc()` / `IOLockFree()` / `IOLockLock()` / `IOLockTryLock()` / `IOLockUnlock()` | Sleepable mutexes; assert `!ml_at_interrupt_context()`. |
| `os_alloc_rwlock` / `os_acquire_rwlock_read` / `os_acquire_rwlock_write` / `os_cond_acquire_rwlock_*` / `os_release_rwlock_*` / `os_free_rwlock` | `IORWLockAlloc()` / `IORWLockRead()` / `IORWLockWrite()` / `IORWLockUnlock()` / `IORWLockFree()` | From `<kern/locks.h>` / `lck_rw_t` in KDK. |
| `os_alloc_semaphore` / `os_acquire_semaphore` / `os_cond_acquire_semaphore` / `os_release_semaphore` / `os_free_semaphore` / `os_semaphore_may_sleep` | `semaphore_create(kernel_task, &sem, SYNC_POLICY_FIFO, val)` / `semaphore_wait` / `semaphore_trywait` / `semaphore_signal` / `semaphore_destroy` | Or `IOLock` + condition counter (`IOLockSleep` / `IOLockWakeup`) matching `NVDAResmanWeb` style. |
| `os_alloc_wait_queue` / `os_wait_interruptible` / `os_wait_uninterruptible` / `os_wake_up` / `os_free_wait_queue` | `IOLock` + `IOLockSleep(..., THREAD_INTERRUPTIBLE / THREAD_UNINT)` + `IOLockWakeup` | Used for GSP RPC completion wait queues. |

### 2.3 PCIe Configuration Space, I/O Ports & Firmware

| `os-interface.h` Function(s) | XNU Implementation | Notes |
| :--- | :--- | :--- |
| `os_pci_init_handle` | Look up matching `IOPCIDevice*` (by `domain:bus:slot:func`) and retain | Store in opaque `nv_pci_handle_t` struct. |
| `os_pci_read_{byte,word,dword}` / `os_pci_write_{byte,word,dword}` | `pciDev->extendedConfigRead{8,16,32}(offset)` / `extendedConfigWrite{8,16,32}(offset, val)` | Verified in `NVDAResmanWeb` imports! |
| `os_io_read_{byte,word,dword}` / `os_io_write_{byte,word,dword}` | `pciDev->ioRead{8,16,32}(port)` / `ioWrite{8,16,32}(port, val)` | Legacy VGA/IO fallback (rarely needed on Turing). |
| `os_open_readonly_file` / `os_read_file` / `os_close_file` / `os_open_and_read_file` | `OSKextRequestResource("nvidia/tu116/gsp_tu116.bin", ...)` or embedded kext `__DATA` firmware blobs | Delivers `gsp_tu116.bin`, `booter_load-tu116`, `acr_ucode_load` cleanly inside the kext bundle without VFS race conditions at boot. |
| `os_get_acpi_rsdp_from_uefi` / `os_get_smbios_header` / `os_is_efi_enabled` | `IOService::getPlatform()` / `IOACPIPlatformDevice` / `IODTPlatformExpert` | Returns UEFI/ACPI tables cleanly on XNU. |

### 2.4 Time, Delays, Workqueues, Logging & Process Info

| `os-interface.h` Function(s) | XNU Implementation | Notes |
| :--- | :--- | :--- |
| `os_delay` / `os_delay_us` | `IOSleep(ms)` / `IODelay(us)` | Direct 1:1 match in `NVDAResmanWeb`. |
| `os_get_current_time` / `os_get_current_tick` / `os_get_current_tick_hr` / `os_get_tick_resolution` | `clock_get_calendar_microtime` / `clock_get_uptime` + `absolutetime_to_nanoseconds` | Verified in `NVDAResmanWeb`. |
| `os_queue_work_item` / `os_flush_work_queue` | `thread_call_allocate` + `thread_call_enter1` (or `IOWorkLoop` action) | Verified in `NVDAResmanWeb` (`_thread_call_*`). |
| `os_schedule` | `thread_block(THREAD_CONTINUE_NULL)` / `IOSleep(1)` | Yield CPU during polling waits. |
| `os_dbg_init` / `os_dbg_set_level` / `os_log_error` / `os_dump_stack` / `os_bug_check` | `IOLog` / `kprintf` (for `serial=3` output), `OSReportWithBacktrace`, `panic()` | Essential for M2/M3 serial console bring-up. |
| `os_mem_copy` / `os_mem_set` / `os_mem_cmp` / `os_string_*` / `os_snprintf` / `os_vsnprintf` / `os_strtoul` | `memcpy`, `memset`, `memcmp`, `strcmp`, `strlcpy`, `strlen`, `snprintf`, `vsnprintf`, `strtoul` | Standard `<libkern/libkern.h>` / `<string.h>` functions. |
| `os_get_current_process` / `os_get_current_process_name` / `os_get_current_thread` / `os_is_administrator` | `current_proc()`, `proc_selfname()`, `current_thread()`, `kauth_cred_getuid(kauth_cred_get()) == 0` | Used for RM client ownership tracking. |
| `os_get_cpu_count` / `os_get_cpu_number` / `os_get_cpu_frequency` / `os_get_random_bytes` | `ml_get_max_cpus()`, `cpu_number()`, `gPEClockFrequencyInfo.cpu_clock_rate_hz`, `read_random()` | XNU `<pexpert/pexpert.h>` & `<libkern/crypto/rand.h>`. |

### 2.5 Linux-Only / Hypervisor Stubs (Safe No-Ops or Unsupported Returns on XNU)
- **NUMA / Memory-Hotplug:** `os_numa_add_gpu_memory`, `os_numa_remove_gpu_memory`, `os_numa_memblock_size`, `os_get_numa_node_memory_usage`, `os_offline_page_at_address` -> return `NV_ERR_NOT_SUPPORTED` / `0`.
- **Linux Capabilities & VGPU/Xen:** `os_nv_cap_*`, `os_call_vgpu_vfio`, `os_inject_vgx_msi`, `os_is_vgx_hyper`, `os_is_xen_dom0`, `os_imex_*`, `os_is_nvswitch_present` -> return `NV_FALSE` / `NV_ERR_NOT_SUPPORTED`.

---

## 3. `nvidia-modeset` (`NVKMS`) OS Layer (`nvidia-modeset-os-interface.h`) -> XNU Mapping

`NVKMS` has only **52 lightweight OS hooks**, making it remarkably clean to host inside `NVDATuring.kext`:

| `nvkms_*` Function Group | XNU Implementation |
| :--- | :--- |
| `nvkms_alloc` / `nvkms_free` | `IOMallocData` / `IOFreeData` |
| `nvkms_alloc_timer` / `nvkms_alloc_timer_with_ref_ptr` / `nvkms_free_timer` | `IOTimerEventSource` attached to `NVDATuringFramebuffer`'s `IOWorkLoop` |
| `nvkms_alloc_ref_ptr` / `nvkms_free_ref_ptr` / `nvkms_inc_ref` / `nvkms_dec_ref` | Atomic refcount struct (`OSIncrementAtomic` / `OSDecrementAtomic`) |
| `nvkms_sema_alloc` / `nvkms_sema_down` / `nvkms_sema_up` / `nvkms_sema_free` | `IOLock` / `semaphore_t` |
| `nvkms_call_rm` / `nvkms_open_gpu` / `nvkms_close_gpu` / `nvkms_enumerate_gpus` | Direct in-kext function calls to our linked `NVRM` (`RmControl` / `NvRmAlloc`) — zero syscall overhead! |
| `nvkms_event_queue_changed` / `nvkms_vblank_sem_control` | Signal `VSLDoInterruptService` (VBL / Hotplug) & `IOFramebuffer::handleEvent` |
| `nvkms_usleep` / `nvkms_get_usec` / `nvkms_yield` | `IODelay` / `IOSleep`, `clock_get_uptime`, `thread_block` |
| `nvkms_copyin` / `nvkms_copyout` | `copyin` / `copyout` (or direct `memcpy` when invoked in-kernel from `IOFramebuffer`) |
