# OpenDarwinBoot Universal Platform Architecture (`M7`–`M11`)

While Track 1 (`M0`–`M6`) proves the hardest core technology—an open-source macOS XNU/IOKit GPU kernel driver (`NVDATuring.kext`) and userspace Vulkan/Metal stack on the **NVIDIA GeForce GTX 1660 Ti (`TU116`)**—Track 2 (`M7`–`M11`) generalizes those drivers and wraps the entire Hackintosh / custom-Darwin bring-up lifecycle into an accessible, open-source platform.

The guiding principle: **zero existing Mac required.** Drawing on proven architectural innovations from **Acidanthera's OpenCore** (declarative `config.plist`, `macrecovery.py`, ACPI hotpatching, `Lilu`/plugin injection, `ocvalidate`) and **Rufus** (clean raw GPT/EFI partitioning, hybrid disk flashing, and direct upstream OS payload fetching), OpenDarwinBoot automates everything from bare-metal hardware discovery to post-boot driver & software installation.

---

## 1. End-to-End Platform Pipeline

```text
+------------------------------------------------------------------------------------+
|                          OpenDarwinBoot Desktop App (Tauri/Rust)                   |
+------------------------------------------------------------------------------------+
          |                         |                         |
          v                         v                         v
+-------------------+    +--------------------+    +--------------------+
| 1. odb-probe      |    | 2. odb-build       |    | 3. odb-flash       |
| Hardware Profiler | -> | Driver & EFI Synth | -> | Boot Disk Flasher  |
+-------------------+    +--------------------+    +--------------------+
- CPUID / Topology       - Match HardwareProfile    - Fetch Base macOS
- PCIe Device Tree         to GPU/NIC/Audio matrix    from Apple CDN
- ACPI (DSDT/SSDT)       - Build/fetch kexts          (no Mac needed)
- SMBIOS / Memory          (NVDATuring, Lilu, ...)  - Rufus-style GPT +
- Display EDIDs          - Generate OpenCore EFI      EFI + BaseSystem
                           & SSDT hotpatches          raw disk imaging
                                                              |
                                                              v
                                                   +--------------------+
                                                   | 4. odb-setup       |
                                                   | Post-Boot macOS    |
                                                   +--------------------+
                                                   - Verify IOReg / Kext
                                                   - Install GPU & ICDs
                                                   - 1-Click App Suite
```

---

## 2. Subsystem Specifications

### 2.1 Multi-GPU Driver Generalization (`M7`)
Everything built in `M0`–`M6` for `TU116` is structured around clean separation between:
1. **XNU OS Layer (`os-interface-xnu.cpp` + `nvidia-modeset-os-interface-xnu.cpp`):** Shared across all GSP-based NVIDIA architectures (`Turing`, `Ampere`, `Ada Lovelace`, `Blackwell`).
2. **Silicon HAL & Firmware Manifest (`gpu-catalog.json`):** Maps PCI `vendor:device` IDs (e.g., `10de:2182` TU116, `10de:1e84` TU104, `10de:2204` GA102, `10de:2684` AD102) to:
   - Required signed GSP + SEC2/Booter microcode blobs (`gsp_tu10x.bin`, `gsp_tu11x.bin`, `gsp_ga10x.bin`, `gsp_ad10x.bin`)
   - Display engine class IDs (`NVDisplay 3.0` / `4.0`)
   - 3D/Compute class IDs (`TURING_A` `0xc597`, `AMPERE_A`, `ADA_A`) and Mesa `NAK` ISA target (`SM_75`, `SM_86`, `SM_89`)
3. **Longer-Term Multi-Vendor Hooks:** Establish clean `IOFramebuffer` / `IOAccelerator` / `NVK`-style abstraction templates so lessons learned can inform unsupported AMD/Intel/NVIDIA architectures.

### 2.2 Hardware Telemetry & Profiling (`odb-probe`, `M8`)
Runs natively on **Windows** (SetupAPI / WMI / ACPI firmware table `GetSystemFirmwareTable('ACPI', ...)` / CPUID) and **Linux** (`/sys/bus/pci`, `/sys/firmware/acpi/tables`, `/proc/cpuinfo`) without root where possible, elevating only for raw ACPI/EDID reads:
- Emits a deterministic `HardwareProfile.json` containing:
  - CPU vendor, family/model/stepping, AVX/AVX2/AVX-512 flags (determines `CPUID` spoofing & kernel patches needed for AMD Ryzen vs Intel)
  - Full PCIe bus tree (`vendor:device:subsys:rev`, BAR sizes, IOMMU/Resizable BAR status)
  - Raw `DSDT` + `SSDT` ACPI tables (for automated EC, USBX, HPET/IRQ, AWAC/RTC, and GPU `_DSM` SSDT generation)
  - Storage NVMe controllers (flagging incompatible controllers like Samsung PM981 / Micron 2200S), Ethernet/Wi-Fi chipsets, Audio codecs (`ALC*`), and Display EDIDs

### 2.3 OpenCore & Driver Synthesizer (`odb-build`, `M9.2`)
Driven by `HardwareProfile.json` and drawing on **OpenCore** (`OpenCorePkg` + `ocvalidate`) and `SSDTTime` techniques:
- Selects the minimal SMBIOS (e.g., `iMacPro1,1`, `MacPro7,1`, `iMac20,1`, `MacBookPro16,1`) matched to CPU/GPU topology.
- Compiles custom AML SSDTs (`SSDT-EC`, `SSDT-USBX`, `SSDT-PLUG`, AMD Ryzen kernel patches if AMD CPU) and validates the generated `EFI/OC/config.plist` with `ocvalidate`.
- Bundles required kexts (`Lilu`, `VirtualSMC`, `WhateverGreen` or `NVDATuring.kext` / `OpenDarwinGPU.kext`, `AppleALC`, `IntelMausi` / `RealtekRTL8111`, `NVMeFix`, `RestrictEvents`) and caches prebuilt/CI-built artifacts from Forgejo releases.

### 2.4 Zero-Mac Base macOS Acquisition & Rufus-Style Boot Disk Flasher (`odb-flash`, `M9.1` & `M9.3`)
- **Base macOS Acquisition (No Mac Required):** Implements Apple Software Update Catalog (`swscan.apple.com`) + `osrecovery.apple.com` board-ID recovery retrieval (the same protocol used by OpenCore's `macrecovery.py` / `gibMacOS`) to download authentic, checksum-verified Apple `BaseSystem.dmg` / `RecoveryImage.dmg` (or full `InstallAssistant.pkg` -> `SharedSupport.dmg` offline payload) directly on Windows or Linux.
- **Rufus-Style Low-Level Disk Flasher:**
  - Enumerates removable USB drives and target disks safely (protecting system/boot partitions).
  - Writes a clean **GPT** partition layout:
    1. Partition 1: **FAT32 EFI System Partition (`ESP`, ~512 MB)** containing the synthesized `EFI/BOOT/BOOTx64.efi` and `EFI/OC/...`.
    2. Partition 2: **macOS Installer / Recovery Partition** containing `com.apple.recovery.boot/BaseSystem.dmg` + `.chunklist` (or formatted HFS+/installer volume for offline full installers).
  - Supports **block-level write verification** and **VM disk image output** (`.img` / `.raw` / `.qcow2`) so the exact same pipeline builds Proxmox test images for `pve`!

### 2.5 Post-Boot macOS Companion (`odb-setup`, `M11`)
Once booted into macOS:
- Inspects `ioreg` and `kmutil`/`kextstat` to verify hardware bindings against `HardwareProfile.json`.
- Installs or updates open-source GPU kexts (`NVDATuring.kext`) and userspace ICDs (`libvulkan_nvturing.dylib`, `MoltenVK`), handles SIP/KDK/auxiliary kext collection steps cleanly, and optionally copies the synthesized `EFI` onto the internal boot drive's ESP.
- Provides a curated 1-click post-install software manager (Homebrew, Xcode Command Line Tools, Vulkan SDK / MoltenVK diagnostics, `nvturing-ctl`, and productivity utilities).
