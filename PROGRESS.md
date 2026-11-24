# Project Progress, Flexible Timeline & Bring-Up Tracker (`opendarwin-boot`)

> **Last Updated:** 2026-11-24
> **Current Active Focus:** **M4.2 (Proxmox Monterey PoC), M1.1-M1.2 (odb-probe/fetch) & M2.1 (NVDATuring.kext)**
> **Master Plan Reference:** [`docs/MASTER_PLAN.md`](./docs/MASTER_PLAN.md)
> **Repository URL:** `https://github.com/naryzach/opendarwin-boot`

---

## 1. Long-Term Strategic Pillars (`L1`–`L4`)

| Pillar | Strategic Goal | Subplans | Short-Term Goals Done | Progress |
| :--- | :--- | :---: | :---: | :---: |
| **L1** | **Frictionless Universal Boot-Drive & Provisioning App**<br>_Zero-Mac hardware profiler, Apple CDN installer fetcher, OpenCore/ACPI synthesizer, Rufus-style raw disk flasher & Tauri Studio GUI_ | `4` | `6 / 12` | `█████░░░░░ 50%` |
| **L2** | **Full Open-Source Driver Stack for All Computers & Peripherals**<br>_NVDATuring.kext (GTX 1660 Ti) -> Multi-GPU (Ampere/Ada/Blackwell, AMD RDNA3/4, Intel Arc/Xe) + Wi-Fi 6E/7, 2.5G/10G NIC, Audio, NVMe & USB4_ | `4` | `0 / 10` | `░░░░░░░░░░ 0%` |
| **L3** | **Rebuilding macOS Binaries for Native Newest macOS on Intel/AMD**<br>_Automated Ghidra/LLVM RE farm on Ryan-i9, Darwin OSS source builder, Mach-O slice relinker, #UD AVX-512/AMD MSR emulator & offline KC/DSC builder_ | `4` | `3 / 9` | `███░░░░░░░ 33%` |
| **L4** | **Bootloader Installation, Multi-OS Dual-Booting & VM Support**<br>_Non-destructive partitioner/ESP manager, boot-loop watchdog, turnkey Proxmox/QEMU/WSL2 exporter, Looking Glass IVSHMEM display & HIL CI farm_ | `4` | `1 / 6` | `█░░░░░░░░░ 16%` |

---

## 2. Medium-Term Subplans & Flexible Timeline Dashboard (`M1.1`–`M4.4`)

| ID | Pillar | Medium-Term Subplan | Target Window | Target Date | Tasks | Progress | Status |
| :--- | :---: | :--- | :---: | :---: | :---: | :---: | :--- |
| **M1.1** | `L1` | Deep Hardware Telemetry & Compatibility Solver (`odb-probe` & `odb-solver`) | Weeks 1-5 | `2026-12-22` | `2/3` | `██████░░░░ 66%` | 🟡 In Progress |
| **M1.2** | `L1` | Zero-Mac Apple CDN Installer & SDK Acquisition Engine (`odb-fetch`) | Weeks 2-6 | `2026-12-29` | `1/3` | `███░░░░░░░ 33%` | 🟡 In Progress |
| **M1.3** | `L1` | Automated OpenCore, ACPI SSDT & Kext Synthesizer (`odb-synth`) | Weeks 4-9 | `2027-01-19` | `1/3` | `███░░░░░░░ 33%` | 🟡 In Progress |
| **M1.4** | `L1` | Rufus-Grade Raw Disk Imager, Tauri Studio GUI & Post-Boot `odb-setup` | Weeks 6-12 | `2027-02-09` | `2/3` | `██████░░░░ 66%` | 🟡 In Progress |
| **M2.1** | `L2` | NVIDIA Turing (`TU116` / GTX 1660 Ti) Full Bring-Up (`NVDATuring.kext`) | Weeks 3-18 | `2027-03-23` | `0/4` | `░░░░░░░░░░ 0%` | 🟡 In Progress |
| **M2.2** | `L2` | Multi-GPU Generalization (`OpenDarwinNV.kext` — Ampere, Ada, Blackwell) | Weeks 16-26 | `2027-05-18` | `0/2` | `░░░░░░░░░░ 0%` | ⚪ Planned |
| **M2.3** | `L2` | Unsupported AMD (`RDNA3`/`RDNA4` & Ryzen APU) and Intel (`Arc`/`Xe`) Graphics | Weeks 24-40 | `2027-08-24` | `0/2` | `░░░░░░░░░░ 0%` | ⚪ Planned |
| **M2.4** | `L2` | Universal Peripheral, Wi-Fi 6E/7, 2.5G/10G NIC, Audio & NVMe Suite | Weeks 16-28 | `2027-06-01` | `0/2` | `░░░░░░░░░░ 0%` | ⚪ Planned |
| **M3.1** | `L3` | Automated XNU, Kext & `dyld_shared_cache` RE & Diff Farm (`Ryan-i9`) | Weeks 1-4 | `2026-12-15` | `3/4` | `███████░░░ 75%` | 🟡 In Progress |
| **M3.2** | `L3` | Darwin OSS Source Rebuilder & Mach-O Removed-Slice Relinker | Weeks 18-30 | `2027-06-15` | `0/2` | `░░░░░░░░░░ 0%` | 🟡 In Progress |
| **M3.3** | `L3` | Kernel `#UD` ISA Emulator (`AVX-512`/AMD MSR) & Apple Silicon/ANE Shims | Weeks 22-36 | `2027-07-27` | `0/2` | `░░░░░░░░░░ 0%` | ⚪ Planned |
| **M3.4** | `L3` | Offline Kernel Collection (`.kc`) & `dyld_shared_cache` Rebuilder | Weeks 12-18 | `2027-03-23` | `0/1` | `░░░░░░░░░░ 0%` | 🟡 In Progress |
| **M4.1** | `L4` | Intelligent Bootloader Manager, Safe Dual-Boot & Watchdog (`odb-bootmgr`) | Weeks 10-15 | `2027-03-02` | `0/1` | `░░░░░░░░░░ 0%` | ⚪ Planned |
| **M4.2** | `L4` | Proxmox Monterey PoC (`VM 210`) & 1-Click Hypervisor Appliance Exporter | Weeks 1-2 | `2026-12-01` | `1/3` | `███░░░░░░░ 33%` | 🟡 In Progress |
| **M4.3** | `L4` | Paravirtualized Display (`Looking Glass` IVSHMEM) & `VirtIO-FS` Shared I/O | Weeks 14-20 | `2027-04-06` | `0/1` | `░░░░░░░░░░ 0%` | ⚪ Planned |
| **M4.4** | `L4` | Automated Hardware-in-the-Loop (HIL) CI/CD Regression Farm | Weeks 20-40 | `2027-08-24` | `0/1` | `░░░░░░░░░░ 0%` | 🟡 In Progress |

**Overall Short-Term Goal Completion:** `10 / 37` done (`27%`), `9` actively in progress

---

## 3. Detailed Short-Term Engineering Goals, Kickoffs & Hurdles

### L1: Frictionless Universal Boot-Drive & Provisioning App

#### M1.1 — Deep Hardware Telemetry & Compatibility Solver (`odb-probe` & `odb-solver`) (Weeks 1-5 | Target: `2026-12-22`)
*Exit Gate:* `odb-probe` & `odb-solver` emit validated `HardwareProfile.json` + `BuildPlan.json` on Windows (`Ryan-i9`) and Linux (`pve`)

- [x] ✅ **`S1.1.1`** Cross-platform CPUID, PCIe tree, BAR/ReBAR, IOMMU & USB port-map enumerator (`odb-probe`) `[Weeks 1-2 -> 2026-12-01]` — *Built crates/odb-probe with CPUID/SIMD, PCIe tree, GPU, and ACPI/SMBIOS detection*
  - **Kickoff:** Prototype `tools/odb-probe/odb_probe.py` tested on `Ryan-i9`; port core to Rust `crates/odb-probe`
  - **Hurdle:** *Windows hides PCIe ACPI paths (_ADR / LocationStrings) in standard WMI queries* → **Mitigation:** Query CfgMgr32 CM_Get_DevNode_PropertyW with DEVPKEY_Device_BiosDeviceName and DEVPKEY_Device_LocationPaths
- [x] ✅ **`S1.1.2`** Raw firmware table extractor: ACPI (`DSDT`/`SSDT`/`MCFG`/`DMAR`), SMBIOS & monitor EDIDs `[Weeks 2-3 -> 2026-12-08]` — *Implemented raw Win32/Linux ACPI (DSDT/FACP/APIC/MCFG/DMAR/SSDT) & SMBIOS dumper + DSDT LPC/EC parser in crates/odb-probe*
  - **Kickoff:** Call Win32 GetSystemFirmwareTable('ACPI') & Linux /sys/firmware/acpi/tables in `crates/odb-probe`
  - **Hurdle:** *OEM DSDT tables use inconsistent EC/LPC device names (EC0, H_EC, ECDV)* → **Mitigation:** Locate devices by _HID (PNP0C09, PNP0A08) in AML bytecode rather than hardcoded symbol names
  - **Hurdle:** *Windows EnumSystemFirmwareTables('ACPI') only lists XSDT root tables and omits DSDT* → **Mitigation:** Explicitly append b'DSDT' to GetSystemFirmwareTable query list; verified on Ryan-i9 extracting DSDT.aml and detecting PCI0.LPCB + H_EC
- [-] 🟡 **`S1.1.3`** Declarative compatibility & quirk solver (`crates/odb-solver`) mapping `HardwareProfile` -> `BuildPlan` `[Weeks 3-5 -> 2026-12-22]` — *Built crates/odb-solver & crates/odb-cli with passing unit tests for Ryan-i9 and pve profiles*
  - **Kickoff:** Encode CPU/chipset/GPU rules in TOML/JSON and test against `Ryan-i9` (Z390) and `pve` (Ryzen 5500) golden profiles
  - **Hurdle:** *Motherboard BIOS updates shift MMIO regions and CFG Lock status* → **Mitigation:** Derive MMIO regions from MCFG/UEFI memory map and include safe fallback quirk presets

#### M1.2 — Zero-Mac Apple CDN Installer & SDK Acquisition Engine (`odb-fetch`) (Weeks 2-6 | Target: `2026-12-29`)
*Exit Gate:* Downloads & verifies both Recovery (`BaseSystem.dmg`) and offline full installers (`SharedSupport.dmg`) + KDKs on Windows/Linux

- [x] ✅ **`S1.2.1`** Native Rust `osrecovery.apple.com` client with resumable Range downloads & `.chunklist` SHA-256 verification `[Weeks 2-3 -> 2026-12-08]` — *Implemented native Rust osrecovery.apple.com client, SHA-256 chunklist verifier, and swscan catalog parser in crates/odb-fetch (all tests pass)*
  - **Kickoff:** Port `macrecovery.py` handshake & 10 MB chunk verifier into `crates/odb-fetch`
  - **Hurdle:** *Apple CDN session cookies expire on slow connections* → **Mitigation:** Automatically refresh session cookie and resume via HTTP Range header from last verified chunk
- [-] 🟡 **`S1.2.2`** Apple `swscan` catalog parser & offline full-installer unpacker (`InstallAssistant.pkg` -> `SharedSupport.dmg`) `[Weeks 3-5 -> 2026-12-22]` — *Added XAR (.pkg) header/TOC parser and PBZX chunk stream inspector to crates/odb-fetch with unit tests*
  - **Kickoff:** Implement pure-Rust XAR + PBZX + CPIO + UDIF DMG extractor in `crates/odb-fetch`
  - **Hurdle:** *SharedSupport.dmg (~13 GB) exceeds FAT32 4 GB single-file limit* → **Mitigation:** Write dual-partition USB layout: 512 MB FAT32 ESP + HFS+/ExFAT installer volume
- [ ] ⬜ **`S1.2.3`** Automated Apple KDK (`KdkSupportPkg`) & NVIDIA `linux-firmware` GSP blob harvester `[Weeks 5-6 -> 2026-12-29]`
  - **Kickoff:** Add `odb-cli fetch-sdk` pulling KDK headers/binaries and `nvidia/tu116/gsp/` blobs into `references/sdk/`
  - **Hurdle:** *Direct Apple Developer downloads require auth cookies* → **Mitigation:** Use Dortania KdkSupportPkg GitHub releases with SHA-256 verification + local DMG import fallback

#### M1.3 — Automated OpenCore, ACPI SSDT & Kext Synthesizer (`odb-synth`) (Weeks 4-9 | Target: `2027-01-19`)
*Exit Gate:* Synthesizes complete `EFI/` folder with host-specific AML SSDTs and `config.plist` passing `ocvalidate` with zero warnings

- [-] 🟡 **`S1.3.1`** Programmatic ACPI AML hotpatch compiler (`SSDT-EC`, `SSDT-USBX`, `SSDT-PLUG`, `SSDT-AWAC`, `SSDT-GPU`) `[Weeks 4-6 -> 2026-12-29]` — *Built crates/odb-synth binary AML SSDT compiler (SSDT-EC, SSDT-USBX, SSDT-PLUG, SSDT-AWAC) with verified checksums*
  - **Kickoff:** Emit binary AML tables in `crates/odb-synth` using host DSDT scope paths and verify with `iasl -d`
  - **Hurdle:** *Mismatched PCI/LPC root bridge names silently break SSDT injection* → **Mitigation:** Extract exact parent scope strings from host DSDT before emitting AML
- [x] ✅ **`S1.3.2`** Deterministic OpenCore `config.plist` compiler, SMBIOS generator & `ocvalidate` pre-flight gate `[Weeks 6-8 -> 2027-01-12]` — *Upgraded odb-synth to full OpenCore 1.0.8 schema, SMBIOS generator, OpenCore 1.0.8 binary bundling & passing ocvalidate.exe gate (0 issues)*
  - **Kickoff:** Serialize `config.plist` in `crates/odb-synth` and verify zero warnings with bundled `ocvalidate` 1.0.8
  - **Hurdle:** *Schema drift between OpenCore releases causes boot halts* → **Mitigation:** Lock OpenCore version and matching `ocvalidate` binary in `catalog/opencore-lock.json`
- [ ] ⬜ **`S1.3.3`** Kext dependency graph resolver & artifact cache manager (`Lilu` -> `VirtualSMC` -> `NVDATuring` / plugins) `[Weeks 7-9 -> 2027-01-19]`
  - **Kickoff:** Create `catalog/kext-registry.json` and topological kext sorter with conflict detection
  - **Hurdle:** *Conflicting kexts (e.g. WhateverGreen NVIDIA disable flags vs NVDATuring.kext)* → **Mitigation:** Enforce explicit `conflicts_with` and per-PCI-ID exclusion rules in `odb-solver`

#### M1.4 — Rufus-Grade Raw Disk Imager, Tauri Studio GUI & Post-Boot `odb-setup` (Weeks 6-12 | Target: `2027-02-09`)
*Exit Gate:* Desktop GUI scans PC, builds EFI, flashes verified GPT/FAT32/HFS+ USB or `.img`, and runs `odb-setup` post-boot

- [x] ✅ **`S1.4.1`** Rufus-inspired safe raw disk imager & GPT/FAT32/HFS+ partitioner (`crates/odb-flash`) `[Weeks 6-8 -> 2027-01-12]` — *Implemented Windows raw USB flasher (CreateFileW, lock/dismount, layout wipe, read-back verification, safe_to_flash guard) alongside pure-Rust GPT+FAT32 .img builder*
  - **Kickoff:** Implement `.img`/`.qcow2` writer first on `Ryan-i9`, then add locked `\\.\PhysicalDriveN` USB flashing
  - **Hurdle:** *Windows Explorer/Defender locks newly created partitions mid-flash (ERROR_ACCESS_DENIED)* → **Mitigation:** Write Partition 1 and Partition 2 images through locked raw PhysicalDrive handle before calling IOCTL_DISK_UPDATE_PROPERTIES
- [x] ✅ **`S1.4.2`** OpenDarwinBoot Studio cross-platform desktop app (`Tauri 2.0` + `Rust` + `React/TS`) `[Weeks 8-11 -> 2027-02-02]` — *Built and published OpenDarwinBoot Studio v0.1.0 across Windows (NSIS installer & portable zip), macOS (.dmg & .app.tar.gz), and Linux (.deb & portable tar.gz) via Forgejo Actions release pipeline.*
  - **Kickoff:** Scaffold `apps/odb-studio` on `Ryan-i9` and connect `Scan This PC` view to `crates/odb-probe`
  - **Hurdle:** *Raw disk writing requires Administrator elevation while GUI runs unprivileged* → **Mitigation:** Spawn elevated `odb-flash-helper` binary over a named pipe only during physical disk write
- [ ] ⬜ **`S1.4.3`** Post-boot macOS companion & 1-click toolchain installer (`odb-setup`) `[Weeks 10-12 -> 2027-02-09]`
  - **Kickoff:** Build `odb-setup` CLI to verify `ioreg`, sync USB `EFI` to internal NVMe ESP, and install kexts/Homebrew
  - **Hurdle:** *Monterey+ requires `kmutil install` AuxKC rebuild + reboot for `/Library/Extensions` kexts* → **Mitigation:** Inject boot-critical kexts via OpenCore `EFI/OC/Kexts` and automate AuxKC rebuild for userspace bundles

### L2: Full Open-Source Driver Stack for All Computers & Peripherals

#### M2.1 — NVIDIA Turing (`TU116` / GTX 1660 Ti) Full Bring-Up (`NVDATuring.kext`) (Weeks 3-18 | Target: `2027-03-23`)
*Exit Gate:* `NVDATuring.kext` boots GSP (`gsp_tu116.bin`), drives `NVDisplay 3.0` `IOFramebuffer`, and executes GPFIFO/DMA + `NVK`/`MoltenVK` 3D/Compute

- [-] 🟡 **`S2.1.1`** `NVDATuringStartup.kext` BAR0/1/3 mapping, `PMC_BOOT_0` check, VBIOS/DCB 4.1 parser & `nvturing-ctl` CLI `[Weeks 3-6 -> 2026-12-29]` — *Added NVDATuringVbios.hpp/.cpp BIT & DCB 4.1 connector parser alongside NVDATuringStartup.cpp*
  - **Kickoff:** Skeleton kext written (`drivers/NVDATuring/`); add standalone VBIOS BIT/DCB parser & `NVDATuringDiagUserClient`
  - **Hurdle:** *VFIO passthrough may read 0xFF from NV_PROM (0x300000) if host disabled ROM shadow* → **Mitigation:** Dump clean `tu116_1660ti.rom` via `pve-vfio-toggle.sh`, pass via QEMU `romfile=`, and fallback to RAMIN `0x700000`
- [ ] ⬜ **`S2.1.2`** Port `NVRM` (`os-interface-xnu.cpp`, 141 hooks) & boot `gsp_tu116.bin` via SEC2 Falcon to `GSP_INIT_DONE` `[Weeks 6-10 -> 2027-01-26]`
  - **Kickoff:** Create host/KDK compile-check harness on `Ryan-i9` for `os-interface-xnu.cpp` + Radix3 DMA page builder
  - **Hurdle:** *GSP `booter_load` Falcon mailbox failure if WPR2 or Radix3 page table physical addresses are misaligned* → **Mitigation:** Compare QEMU `trace:vfio_region_*` BAR0 log from Linux `nvidia-open 560.35.03` against our XNU kext
- [ ] ⬜ **`S2.1.3`** `NVDATuringFramebuffer` (`IOFramebuffer` BAR1 scanout) & `NVKMS` (`NVDisplay 3.0` `0xc57d`/`0xc57e`/`0xc57a`) `[Weeks 10-14 -> 2027-02-23]`
  - **Kickoff:** Bring up Stage A linear BAR1 scanout first for immediate Monterey desktop, then wire 52 `nvkms_*` hooks
  - **Hurdle:** *WindowServer crashes if IOFramebuffer nub properties or pixel format strings are incomplete* → **Mitigation:** Mirror exact `NVDA::enableController` IORegistry keys from `NVDAResmanWeb.kext` analysis
- [ ] ⬜ **`S2.1.4`** GPFIFO (`0xc46f`), DMA Copy Engine (`0xc5b5`), 2D (`0x902d`), and Mesa `NVK`/`NAK` (`SM_75`) -> `MoltenVK` bridge `[Weeks 14-18 -> 2027-03-23]`
  - **Kickoff:** Submit NOP + semaphore release pushbuffer via `nvturing-test-dma`, then port `nvk_ws_darwin.c`
  - **Hurdle:** *Undocumented `IOAcceleratorFamily2` vtables across macOS releases* → **Mitigation:** Run 3D/Compute via `NVK` + `MoltenVK` over `NVDATuringUserClient` and use minimal `IOGraphicsAccelerator2` for `IOSurface`

#### M2.2 — Multi-GPU Generalization (`OpenDarwinNV.kext` — Ampere, Ada, Blackwell) (Weeks 16-26 | Target: `2027-05-18`)
*Exit Gate:* Unified XNU NVRM/GSP/NVKMS/NVK stack supports Turing, Ampere, Ada, and Blackwell (`RTX 5070 Ti` `10de:2c05`)

- [ ] ⬜ **`S2.2.1`** Multi-architecture GSP dispatcher (`OpenDarwinNV.kext`) & `NVDisplay 4.0` for Ampere, Ada, and Blackwell (`5070 Ti`) `[Weeks 16-22 -> 2027-04-20]`
  - **Kickoff:** Drive PCI ID matching and LZ4-compressed GSP firmware loading from `drivers/gpu-catalog.json`
  - **Hurdle:** *Ampere/Ada/Blackwell GSP firmware blobs (45-60 MB) exceed Mach-O kext segment limits* → **Mitigation:** Load LZ4-compressed firmware resources via `OSKextRequestResource` into `IOBufferMemoryDescriptor`
- [ ] ⬜ **`S2.2.2`** Multi-ISA Mesa `NVK` + `NAK` (`SM_75`/`SM_86`/`SM_89`/`SM_120`) & zero-copy `IOSurface` Metal interposer `[Weeks 20-26 -> 2027-05-18]`
  - **Kickoff:** Cross-compile `mesa/src/nouveau/compiler` (`nak`) for Darwin `x86_64` and run shader unit tests on `Ryan-i9`
  - **Hurdle:** *Mesa expects Linux `drm.h` / `libdrm` headers* → **Mitigation:** Provide `drm_uapi_shim` headers and route ioctls to `IOConnectCallMethod`

#### M2.3 — Unsupported AMD (`RDNA3`/`RDNA4` & Ryzen APU) and Intel (`Arc`/`Xe`) Graphics (Weeks 24-40 | Target: `2027-08-24`)
*Exit Gate:* `IOFramebuffer` + Mesa `RADV`/`ANV` Vulkan-to-Metal bridges run hardware-accelerated desktop & 3D on RDNA3/4 and Intel Xe/Arc

- [ ] ⬜ **`S2.3.1`** AMD `RDNA3`/`RDNA4` & Ryzen 7000/8000/9000 APU `IOFramebuffer` + Mesa `RADV`/`ACO` bridge `[Weeks 24-32 -> 2027-06-29]`
  - **Kickoff:** Document Linux `amdgpu` PSP/SMU/GFX11 ring init in `docs/AMD_RDNA3_MAP.md`
  - **Hurdle:** *AMD Display Core (`dml`) uses floating-point math in kernel space* → **Mitigation:** Use GOP scanout for Stage A and isolate DML FP state or run mode timing solver in userspace helper
- [ ] ⬜ **`S2.3.2`** Intel Iris Xe (`Alder/Raptor/Arrow Lake`) & Intel Arc (`DG2`/`Battlemage`) `IOFramebuffer` + Mesa `ANV` bridge `[Weeks 30-40 -> 2027-08-24]`
  - **Kickoff:** Document Intel `xe` GuC firmware boot & GGTT/PPGTT setup in `docs/INTEL_XE_MAP.md`
  - **Hurdle:** *Intel iGPUs require BIOS stolen memory (`BDSM`) aperture mapping* → **Mitigation:** Read PCI config `0x5C` (`BDSM`) in `IOPCIDevice::start` and map stolen range into GGTT

#### M2.4 — Universal Peripheral, Wi-Fi 6E/7, 2.5G/10G NIC, Audio & NVMe Suite (Weeks 16-28 | Target: `2027-06-01`)
*Exit Gate:* Out-of-the-box networking (`I225`/`RTL8125`/`AX210`/`BE200`), auto-synthesized `ALC*`/HDMI audio, and NVMe quirk fixes

- [ ] ⬜ **`S2.4.1`** Modern Ethernet (`I225`/`I226`/`RTL8125`/`AQC107`) & Wi-Fi 6E/7 (`AX210`/`BE200`) virtual-Ethernet + WPA3 suite `[Weeks 16-22 -> 2027-04-20]`
  - **Kickoff:** Integrate `AppleIGC`, `LucyRTL8125`, and `itlwm` 802.11ax/be into `catalog/kext-registry.json`
  - **Hurdle:** *Apple removed legacy `IO80211Family` in newer macOS versions* → **Mitigation:** Expose Wi-Fi via `IOEthernetController` + integrated WPA3 supplicant in `odb-setup`
- [ ] ⬜ **`S2.4.2`** Auto-synthesized HDA/HDMI Audio (`ALC*` & `10de:1aeb`) and non-standard NVMe controller quirk fixer `[Weeks 22-28 -> 2027-06-01]`
  - **Kickoff:** Configure GTX 1660 Ti HDMI/DP audio (`10de:1aeb`) in VM 210 and build HDA codec pin-config parser
  - **Hurdle:** *Budget NVMe controllers panic `IONVMeFamily` on 4K sector / APST transitions* → **Mitigation:** Inject controller-specific NVMeFix quirks and page-alignment shims from `odb-solver`

### L3: Rebuilding macOS Binaries for Native Newest macOS on Intel/AMD

#### M3.1 — Automated XNU, Kext & `dyld_shared_cache` RE & Diff Farm (`Ryan-i9`) (Weeks 1-4 | Target: `2026-12-15`)
*Exit Gate:* Complete `OS_INTERFACE_MAP.md` + automated vtable/symbol diff database across macOS 10.13, 12, 13, 14, 15, and 16+

- [x] ✅ **`S3.1.1`** Fetch & index Turing reference corpus (`open-gpu-kernel-modules`, `open-gpu-doc`, Mesa `NVK`, `OpenCorePkg`) `[Week 1 -> 2026-11-17]` — *Completed on dev LXC 196 (/home/runner/opendarwin-boot/references)*
  - **Kickoff:** Run `scripts/fetch_references.sh` on `dev` LXC 196
- [x] ✅ **`S3.1.2`** Extract High Sierra Web Driver (`387.10.10.10.40.140`) & dump IOKit vtables / XNU imports `[Week 1 -> 2026-11-17]` — *Extracted all kexts/bundles; indexed 78 NVDA:: methods, 617 XNU imports, and GeForceWeb vtables*
  - **Kickoff:** Unpack `WebDriver-387.10.10.10.40.140.pkg` with `7z` and dump symbols via `llvm-nm`
- [x] ✅ **`S3.1.3`** Author 1:1 XNU-to-NVRM & NVKMS OS Interface Mapping Specification (`docs/OS_INTERFACE_MAP.md`) `[Week 1 -> 2026-11-17]` — *Committed in docs/OS_INTERFACE_MAP.md*
  - **Kickoff:** Map all 141 `os-interface.h` and 52 `nvkms_*` functions to XNU primitives
- [-] 🟡 **`S3.1.4`** Build automated multi-macOS vtable & KPI symbol diff engine on `Ryan-i9` (`tools/re-farm/vtable_diff.py`) `[Weeks 2-4 -> 2026-12-15]` — *Built tools/re-farm/vtable_diff.py and indexed NVDAResmanWeb (4 classes, 8 vtables) & GeForceWeb (140 classes, 218 vtables) on Ryan-i9*
  - **Kickoff:** Pull WebDriver-387 symbol JSON to `Ryan-i9` and diff against Monterey/Ventura/Sonoma/Sequoia KDK headers
  - **Hurdle:** *Monolithic Ghidra analysis on full `dyld_shared_cache` is slow* → **Mitigation:** Use fast `llvm-nm`/`llvm-objdump` pass for vtables/imports and run headless Ghidra only on targeted functions

#### M3.2 — Darwin OSS Source Rebuilder & Mach-O Removed-Slice Relinker (Weeks 18-30 | Target: `2027-06-15`)
*Exit Gate:* Rebuilds `xnu`/`IOGraphics` for Intel/AMD and transplants/relinks stripped `x86_64` slices into newer macOS releases

- [ ] ⬜ **`S3.2.1`** Automated Darwin OSS builder (`xnu`, `IOGraphics`, `IOPCIFamily`, `dyld`) with Intel/AMD x86_64 optimizations `[Weeks 18-24 -> 2027-05-04]`
  - **Kickoff:** Compile `references/IOGraphics` (`IOFramebuffer.kext`) against Monterey KDK headers
  - **Hurdle:** *Public `apple-oss-distributions` omits certain `PrivateHeaders`* → **Mitigation:** Overlay missing headers from matching Apple KDKs in `darwin-sdk-overlay/`
- [-] 🟡 **`S3.2.2`** Mach-O binary surgical relinker & removed `x86_64` slice transporter (`crates/odb-macho`) `[Weeks 24-30 -> 2027-06-15]` — *Implemented thin 64-bit Mach-O SHA-256 ad-hoc LC_CODE_SIGNATURE (CS_CodeDirectory v20400) signer in crates/odb-kc; verified on NVDAStartupWeb*
  - **Kickoff:** Build `crates/odb-macho` on `Ryan-i9` supporting Mach-O symbol/vtable fixups and ad-hoc `LC_CODE_SIGNATURE` signing
  - **Hurdle:** *`LC_DYLD_CHAINED_FIXUPS` pointer chains break on naive binary edits* → **Mitigation:** Parse and re-emit valid `DYLD_CHAINED_PTR_64` chains in `crates/odb-macho`

#### M3.3 — Kernel `#UD` ISA Emulator (`AVX-512`/AMD MSR) & Apple Silicon/ANE Shims (Weeks 22-36 | Target: `2027-07-27`)
*Exit Gate:* `OpenDarwinCPU.kext` emulates missing SIMD instructions & AMD MSRs in-kernel; `OpenDarwinANE` routes CoreML/ANE to GPU compute

- [ ] ⬜ **`S3.3.1`** `OpenDarwinCPU.kext`: Kernel `#UD` instruction emulator (`AVX-512` on `AVX2`) & AMD `#GP` MSR virtualizer `[Weeks 22-30 -> 2027-06-15]`
  - **Kickoff:** Build userland `EVEX` (`AVX-512`) -> `AVX2` emulator test suite on `Ryan-i9` using `iced-x86`/`Zydis`
  - **Hurdle:** *Per-instruction `#UD` trap overhead in tight SIMD loops (`Accelerate` / `SkyLight`)* → **Mitigation:** Pair `#UD` trap handler with dynamic hot-function binary redirection to native `AVX2` codepaths
- [ ] ⬜ **`S3.3.2`** Apple Neural Engine (`OpenDarwinANE.kext`) & Metal feature-tier shim routing CoreML to GPU compute `[Weeks 30-36 -> 2027-07-27]`
  - **Kickoff:** Extract `H11ANEIn` user-client selectors in `M3.1` and stub virtual ANE capabilities for CoreML Metal fallback
  - **Hurdle:** *Opaque `.hwx` ANE microcode blobs in some system CoreML models* → **Mitigation:** Return graceful fallback status on raw `.hwx` load so CoreML dispatches its built-in Metal/BNNS graph

#### M3.4 — Offline Kernel Collection (`.kc`) & `dyld_shared_cache` Rebuilder (Weeks 12-18 | Target: `2027-03-23`)
*Exit Gate:* `crates/odb-kc` parses and patches `MH_FILESET` `.kc` collections and shared caches offline on Windows/Linux

- [-] 🟡 **`S3.4.1`** Pure-Rust Kernel Collection (`MH_FILESET` `.kc`) & `dyld_shared_cache` offline inspector/patcher (`crates/odb-kc`) `[Weeks 12-18 -> 2027-03-23]` — *Built crates/odb-kc Mach-O & MH_FILESET (.kc) inspector; verified against real NVDAStartupWeb Mach-O kext*
  - **Kickoff:** Implement `odb-kc list` on `Ryan-i9` parsing `LC_FILESET_ENTRY` records from Monterey's `BootKernelExtensions.kc`
  - **Hurdle:** *Modifying on-disk `BootKernelExtensions.kc` invalidates APFS Signed System Volume (SSV) seal* → **Mitigation:** Use OpenCore in-RAM prelink injection by default; provide automated SSV snapshot re-blessing when offline `.kc` replacement is required

### L4: Bootloader Installation, Multi-OS Dual-Booting & VM Support

#### M4.1 — Intelligent Bootloader Manager, Safe Dual-Boot & Watchdog (`odb-bootmgr`) (Weeks 10-15 | Target: `2027-03-02`)
*Exit Gate:* Resizes partitions non-destructively, coexists with Windows/Linux ESPs, syncs UTC RTC, and auto-recovers from boot loops

- [ ] ⬜ **`S4.1.1`** Non-destructive partition resizer, multi-OS ESP manager (`\EFI\OpenDarwin`), UTC RTC sync & boot-loop watchdog `[Weeks 10-15 -> 2027-03-02]`
  - **Kickoff:** Implement `\EFI\OpenDarwin` side-by-side ESP installer + `\EFI\OpenDarwin-Fallback` NVRAM boot-counter watchdog
  - **Hurdle:** *Windows Updates overwrite `\EFI\BOOT\BOOTx64.efi` and Windows/macOS disagree on RTC local vs UTC time* → **Mitigation:** Install to `\EFI\OpenDarwin\OpenCore.efi` with dedicated UEFI BootXXXX entry and set Windows `RealTimeIsUniversal=1`

#### M4.2 — Proxmox Monterey PoC (`VM 210`) & 1-Click Hypervisor Appliance Exporter (Weeks 1-2 | Target: `2026-12-01`)
*Exit Gate:* Proxmox VM 210 boots macOS Monterey with VFIO GTX 1660 Ti (`pci10de,2182`) & serial/KDK debugging; `odb-vm` automates export

- [-] 🟡 **`S4.2.1`** Complete Proxmox VM 210 (`macos-turing-dev`) Monterey install, dynamic VFIO toggle (`pve-vfio-toggle.sh`) & KDK setup `[Weeks 1-2 -> 2026-12-01]` — *Monterey booted to desktop (1920x1080) on Proxmox VM 210 (192.168.1.30); created ZFS snapshot clean-monterey-desktop*
  - **Kickoff:** Finish Monterey Stage 2 install on VM 210, copy EFI to `virtio0`, snapshot VM, and test `pve-vfio-toggle.sh` + `10de:2182` passthrough
  - **Hurdle:** *OVMF does not connect `virtio-blk-pci` (`virtio0`) during fast boot unless `UEFI.APFS.GlobalConnect` is enabled, hiding `macOS Installer` in OpenCore* → **Mitigation:** Set `UEFI -> APFS -> GlobalConnect = True` in `EFI/OC/config.plist` (applied on VM 210)
  - **Hurdle:** *Proxmox host (31 GiB total RAM, ~14 GiB used by docker/frigate) OOM-killed VM 210 when configured with 16 GiB RAM during 12 GB installer extraction* → **Mitigation:** Right-size VM 210 to 8192 MB (8 GiB) RAM and 6 cores, leaving >8 GiB free host headroom on pve
- [ ] ⬜ **`S4.2.2`** Set up Reference Linux VFIO VM & QEMU BAR0 MMIO trace harness (`trace:vfio_region_*`) on `pve` `[Weeks 2-3 -> 2026-12-08]`
  - **Kickoff:** Provision lightweight Debian/Ubuntu VFIO VM on `pve` with `nvidia-open 560.35.03` to record golden BAR0 GSP boot trace
  - **Hurdle:** *High-frequency VFIO MMIO tracing can slow down GSP boot if logged synchronously to disk* → **Mitigation:** Use QEMU ring-buffer trace backend or filter specifically to `NV_PGSP` (`0x110000`) and `NV_PSEC` (`0x840000`)
- [x] ✅ **`S4.2.3`** 1-Click VM appliance exporter (`odb-cli vm-export --proxmox / --qemu / --wsl2`) `[Weeks 8-12 -> 2027-02-09]` — *Implemented crates/odb-vm with WSL2 KVM x86_64, Proxmox VE VFIO, and macOS 27 Golden Gate ARM64 vmapple research exporters plus remote HTTP-Range IPSW extraction and Studio VM tab.*
  - **Kickoff:** Port `provision-monterey-vm.sh` and `pve-vfio-toggle.sh` into `crates/odb-vm` with automatic Proxmox storage/CPU detection

#### M4.3 — Paravirtualized Display (`Looking Glass` IVSHMEM) & `VirtIO-FS` Shared I/O (Weeks 14-20 | Target: `2027-04-06`)
*Exit Gate:* 60-120Hz low-latency desktop streaming via `IVSHMEM` without a physical monitor + zero-copy host folder sharing

- [ ] ⬜ **`S4.3.1`** macOS `Looking Glass` `IVSHMEM` 120Hz framebuffer bridge & `VirtIO-FS` shared folder driver `[Weeks 14-20 -> 2027-04-06]`
  - **Kickoff:** Add virtual EDID injection + BAR1 -> `IVSHMEM` `KVMFR` frame copier in `NVDATuringFramebuffer`
  - **Hurdle:** *WindowServer throttles VBlank if no physical display is plugged into the GPU* → **Mitigation:** Inject virtual 1080p/1440p 120Hz EDID in `NVDATuringFramebuffer` when headless/Looking Glass mode is active

#### M4.4 — Automated Hardware-in-the-Loop (HIL) CI/CD Regression Farm (Weeks 20-40 | Target: `2027-08-24`)
*Exit Gate:* Forgejo CI builds Rust/kext artifacts and runs automated snapshot-revert + serial verification tests on `pve` VM 210

- [-] 🟡 **`S4.4.1`** Forgejo CI/CD + Proxmox VM 210 snapshot hardware-in-the-loop (HIL) test runner `[Weeks 20-40 -> 2027-08-24]` — *Added .forgejo/workflows/ci.yml running cargo test --workspace and tracker validation on Forgejo linux runner*
  - **Kickoff:** Add `.forgejo/workflows/ci.yml` testing the Rust workspace on `dev` LXC 196 and kext compilation on `mac-mini-m4`
  - **Hurdle:** *`mac-mini-m4` runner has limited (~16 GB) free disk space* → **Mitigation:** Keep large reference/RE corpora on `Ryan-i9` and `pve` (`/tank` 25 TB), passing only compact headers to `mac-mini-m4`

---

## 4. Hardware Bring-Up Verification Matrix (`TU116` / GTX 1660 Ti)

| Key | Subsystem | Register / Class / Firmware | Linux VFIO | macOS XNU (`NVDATuring`) | Notes / Verification |
| :--- | :--- | :--- | :---: | :---: | :--- |
| `PCIE` | **PCIe Config Space** | `Vendor 0x10de, Device 0x2182` | ✅ Pass | ⬜ Pending | Verified IOMMU Group 9 (`01:00.0`-`.3`) on `pve`; `pve-vfio-toggle.sh` deployed |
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

## 5. Flexible CLI Progress & Timeline Commands

```bash
# Show live pillar, subplan & timeline summary:
python scripts/track.py status

# Inspect short-term goals with kickoff steps and hurdles:
python scripts/track.py tasks --pillar L1 --verbose

# Mark a short-term goal done / in_progress / blocked:
python scripts/track.py done S1.1.1 --state in_progress --note "Initialized crates/odb-probe"

# Dynamically adjust or shift a subplan or task timeline:
python scripts/track.py schedule S2.1.2 --shift-days 7 --reason "Added differential MMIO trace step"

# Add a newly realized short-term goal on the fly:
python scripts/track.py add-task --id S1.1.4 --milestone M1.1 --title "USB4/Thunderbolt topology probe" --weeks "Week 4"

# Log a newly discovered hurdle and mitigation strategy:
python scripts/track.py hurdle S2.1.2 --issue "WPR2 alignment" --mitigation "Match Linux nvidia-open BAR0 trace"
```

---

## 6. Engineering & Schedule Log

### 2026-11-16 — Project Kickoff & Architecture Specification
- Created initial repository on Forgejo targeting NVIDIA GeForce GTX 1660 Ti (`TU116`, `10de:2182`) on Proxmox host `pve` (`100.64.0.124`).

### 2026-11-17 — Rebranded to OpenDarwinBoot, Completed WebDriver RE & Launched Monterey VM 210
- Renamed Forgejo repository to `opendarwin-boot` (`https://github.com/naryzach/opendarwin-boot`).
- Completed `S3.1.1`-`S3.1.3`: fetched upstream reference corpus (`open-gpu-kernel-modules` `560.35.03`, `open-gpu-doc`, `IOGraphics`, `IOPCIFamily`, `mesa/nouveau`, `OpenCorePkg`), unpacked `WebDriver-387.10.10.10.40.140.pkg`, and authored `docs/OS_INTERFACE_MAP.md`.
- Provisioned Proxmox VM `210` (`macos-turing-dev`) using zero-Mac `macrecovery` Monterey recovery image and started macOS Monterey installation onto `Macintosh HD` (`virtio0`).
- Expanded master plan (`docs/MASTER_PLAN.md`, `tasks.json`, `scripts/track.py`) to 4 Long-Term Pillars (`L1`-`L4`), 16 Medium-Term Subplans (`M1.1`-`M4.4`), and 34 Short-Term Engineering Goals (`S*`) with flexible timeline tracking, kickoff steps, and hurdle/mitigation playbooks.

### 2026-11-17 — Hurdle & Mitigation Logged
- `S4.2.1` — Hurdle: *Proxmox host (31 GiB total RAM, ~14 GiB used by docker/frigate) OOM-killed VM 210 when configured with 16 GiB RAM during 12 GB installer extraction* | Mitigation: Right-size VM 210 to 8192 MB (8 GiB) RAM and 6 cores, leaving >8 GiB free host headroom on pve

### 2026-11-17 — Task Progress Update
- `S1.1.3` marked `in_progress`: Built crates/odb-solver & crates/odb-cli with passing unit tests for Ryan-i9 and pve profiles
- `S2.1.1` marked `in_progress`: Added NVDATuringVbios.hpp/.cpp BIT & DCB 4.1 connector parser alongside NVDATuringStartup.cpp

### 2026-11-17 — Hurdle & Mitigation Logged
- `S1.1.2` — Hurdle: *Windows EnumSystemFirmwareTables('ACPI') only lists XSDT root tables and omits DSDT* | Mitigation: Explicitly append b'DSDT' to GetSystemFirmwareTable query list; verified on Ryan-i9 extracting DSDT.aml and detecting PCI0.LPCB + H_EC

### 2026-11-17 — Task Progress Update
- `S1.1.1` marked `done`: Built crates/odb-probe with CPUID/SIMD, PCIe tree, GPU, and ACPI/SMBIOS detection
- `S1.1.2` marked `done`: Implemented raw Win32/Linux ACPI (DSDT/FACP/APIC/MCFG/DMAR/SSDT) & SMBIOS dumper + DSDT LPC/EC parser in crates/odb-probe
- `S1.3.1` marked `in_progress`: Built crates/odb-synth binary AML SSDT compiler (SSDT-EC, SSDT-USBX, SSDT-PLUG, SSDT-AWAC) with verified checksums
- `S1.3.2` marked `in_progress`: Built OpenCore config.plist XML synthesizer in crates/odb-synth & wired odb-cli synth
- `S4.2.1` marked `in_progress`: Monterey booted to desktop (1920x1080) on Proxmox VM 210 (192.168.1.30); created ZFS snapshot clean-monterey-desktop
- `S1.2.1` marked `done`: Implemented native Rust osrecovery.apple.com client, SHA-256 chunklist verifier, and swscan catalog parser in crates/odb-fetch (all tests pass)
- `S1.4.1` marked `in_progress`: Built pure-Rust GPT + FAT32 boot image writer & Windows/Linux target drive enumerator in crates/odb-flash (verified 64 MB boot image build & drive safety checks on Ryan-i9)
- `S1.4.2` marked `in_progress`: Scaffolded OpenDarwinBoot Studio (apps/odb-studio, Tauri 2.0 + React/TS) wired to all odb-* crates; Vite build & cargo check pass with 0 errors
- `S3.1.4` marked `in_progress`: Built tools/re-farm/vtable_diff.py and indexed NVDAResmanWeb (4 classes, 8 vtables) & GeForceWeb (140 classes, 218 vtables) on Ryan-i9
- `S3.4.1` marked `in_progress`: Built crates/odb-kc Mach-O & MH_FILESET (.kc) inspector; verified against real NVDAStartupWeb Mach-O kext
- `S4.4.1` marked `in_progress`: Added .forgejo/workflows/ci.yml running cargo test --workspace and tracker validation on Forgejo linux runner
- `S1.3.2` marked `done`: Upgraded odb-synth to full OpenCore 1.0.8 schema, SMBIOS generator, OpenCore 1.0.8 binary bundling & passing ocvalidate.exe gate (0 issues)
- `S1.4.1` marked `done`: Implemented Windows raw USB flasher (CreateFileW, lock/dismount, layout wipe, read-back verification, safe_to_flash guard) alongside pure-Rust GPT+FAT32 .img builder
- `S1.2.2` marked `in_progress`: Added XAR (.pkg) header/TOC parser and PBZX chunk stream inspector to crates/odb-fetch with unit tests
- `S3.2.2` marked `in_progress`: Implemented thin 64-bit Mach-O SHA-256 ad-hoc LC_CODE_SIGNATURE (CS_CodeDirectory v20400) signer in crates/odb-kc; verified on NVDAStartupWeb
- `S1.4.2` marked `done`: Built and published OpenDarwinBoot Studio v0.1.0 across Windows (NSIS installer & portable zip), macOS (.dmg & .app.tar.gz), and Linux (.deb & portable tar.gz) via Forgejo Actions release pipeline.

### 2026-11-24 — Task Progress Update
- `S4.2.3` marked `done`: Implemented crates/odb-vm with WSL2 KVM x86_64, Proxmox VE VFIO, and macOS 27 Golden Gate ARM64 vmapple research exporters plus remote HTTP-Range IPSW extraction and Studio VM tab.
