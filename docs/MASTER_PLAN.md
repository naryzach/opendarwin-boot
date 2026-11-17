# OpenDarwinBoot (`opendarwin-boot`) — Master Engineering Plan & Flexible Roadmap

> [!IMPORTANT]
> **Living & Flexible Plan:** This document and its backing database ([tasks.json](file:///c:/Users/you/Documents/Development/opendarwin-boot/tasks.json) + [track.py](file:///c:/Users/you/Documents/Development/opendarwin-boot/scripts/track.py)) are designed to evolve continuously. Every Long-Term Pillar (`L1`–`L4`), Medium-Term Subplan (`M1.1`–`M4.4`), and Short-Term Goal (`S*`) carries explicit dependencies, kickoff steps, hurdle playbooks, and adjustable timelines that can be shifted, expanded, or reprioritized via CLI as new reverse-engineering findings emerge.

---

## 1. Strategic Architecture & Four Long-Term Pillars

OpenDarwinBoot unifies four long-term engineering pillars into a single open-source ecosystem developed primarily on **`Ryan-i9`** (Windows/WSL2/Rust/LLVM/Ghidra workstation), validated on **`pve`** (Proxmox VE hypervisor with VFIO GTX 1660 Ti & VM `210` `macos-turing-dev`), and cross-compiled via **`dev` LXC (`196`)** and **`mac-mini-m4`**:

```mermaid
flowchart TD
    subgraph L1["Pillar L1: Frictionless Universal Boot & Provisioning App"]
        M11["M1.1: odb-probe\nHardware Telemetry & Quirk Solver"]
        M12["M1.2: odb-fetch\nZero-Mac Apple CDN Installer Engine"]
        M13["M1.3: odb-synth\nOpenCore + ACPI SSDT + Kext Synthesizer"]
        M14["M1.4: odb-flash & Studio\nRufus-Style Raw Imager & Tauri GUI"]
        M11 --> M13
        M12 --> M14
        M13 --> M14
    end

    subgraph L2["Pillar L2: Full Open-Source Driver Stack (GPUs & Peripherals)"]
        M21["M2.1: NVDATuring.kext\nGTX 1660 Ti (TU116) XNU/GSP/Display/NVK"]
        M22["M2.2: OpenDarwinNV.kext\nMulti-GPU (Ampere, Ada, Blackwell 5070 Ti)"]
        M23["M2.3: AMD RDNA3/4 & Intel Arc/Xe\nVulkan-to-Metal & IOAcceleratorFamily2"]
        M24["M2.4: Universal Peripherals\nWi-Fi 6E/7, 2.5G/10G NIC, Audio, NVMe, USB4"]
        M21 --> M22
        M21 --> M23
    end

    subgraph L3["Pillar L3: Rebuilding macOS Binaries for Newest macOS on Intel/AMD"]
        M31["M3.1: Automated RE & Diff Farm\nGhidra + dyld_shared_cache + KDK Indexer"]
        M32["M3.2: Darwin OSS Builder & Relinker\nxnu/IOGraphics/dyld + Removed Slice Recovery"]
        M33["M3.3: ISA & Silicon Emulation\nAMD MSR/CPUID Trap + AVX-512/#UD + ANE Shim"]
        M34["M3.4: Offline KC & DSC Rebuilder\nBootKernelExtensions.kc + AuxKC + SSV Seal"]
        M31 --> M32
        M31 --> M33
        M32 --> M34
        M33 --> M34
    end

    subgraph L4["Pillar L4: Bootloader Management, Dual-Booting & VMs"]
        M41["M4.1: odb-bootmgr\nSafe Dual-Boot, ESP Partitioner & Watchdog"]
        M42["M4.2: Turnkey Hypervisor Engine\nProxmox VM 210 PoC + QEMU/Hyper-V Export"]
        M43["M4.3: Paravirt Display & I/O\nLooking Glass IVSHMEM + VirtIO-FS + Clipboard"]
        M44["M4.4: HIL CI/CD Regression Farm\nAutomated Proxmox Snapshot & Serial Gate"]
        M42 --> M43
        M42 --> M44
    end

    L2 --> M13
    L3 --> M13
    L4 --> M14
```

---

## 2. Master Timeline & Flexible Schedule Matrix

The timeline is anchored at **Project Kickoff (`2026-11-17`)** and organized into overlapping waves so that **Track A (App & Boot Platform on `Ryan-i9`)** and **Track B (GPU/Kernel Drivers & Binary Rebuilding)** advance in parallel without blocking one another.

| Pillar | Medium-Term Subplan | Target Window | Baseline Dates | Current Status | Primary Host |
| :--- | :--- | :---: | :---: | :---: | :--- |
| **L4 / L2** | **M4.2 — Proxmox Monterey PoC & VFIO Testbed (`VM 210`)** | Weeks 1–2 | `2026-11-17` → `2026-12-01` | 🟡 In Progress (`50%`) | `pve` + `Ryan-i9` |
| **L3 / L2** | **M3.1 — Reference Corpus, WebDriver RE & Symbol Diff Farm** | Weeks 1–4 | `2026-11-17` → `2026-12-15` | 🟢 Active (`75%`) | `dev` (`196`) + `Ryan-i9` |
| **L1** | **M1.1 — `odb-probe` Hardware Telemetry & Compatibility Solver** | Weeks 1–5 | `2026-11-17` → `2026-12-22` | 🟡 In Progress (`25%`) | `Ryan-i9` |
| **L1** | **M1.2 — `odb-fetch` Zero-Mac Apple CDN Installer Engine** | Weeks 2–6 | `2026-11-24` → `2026-12-29` | 🟡 In Progress (`25%`) | `Ryan-i9` |
| **L2** | **M2.1 — `NVDATuring.kext` (`TU116` GTX 1660 Ti Full Stack)** | Weeks 3–18 | `2026-12-01` → `2027-03-23` | 🟡 In Progress (`15%`) | `Ryan-i9` + `pve` |
| **L1** | **M1.3 — `odb-synth` OpenCore, ACPI SSDT & Kext Synthesizer** | Weeks 4–9 | `2026-12-08` → `2027-01-19` | ⚪ Planned | `Ryan-i9` |
| **L1** | **M1.4 — `odb-flash` Rufus-Style Disk Imager & Tauri Studio App** | Weeks 6–12 | `2026-12-22` → `2027-02-09` | ⚪ Planned | `Ryan-i9` |
| **L4** | **M4.1 — `odb-bootmgr` Non-Destructive Dual-Boot & Watchdog** | Weeks 10–15 | `2027-01-19` → `2027-03-02` | ⚪ Planned | `Ryan-i9` |
| **L3** | **M3.4 — Offline `.kc` (`BootKernelExtensions`/`AuxKC`) & DSC Builder** | Weeks 12–18 | `2027-02-02` → `2027-03-23` | ⚪ Planned | `Ryan-i9` |
| **L4** | **M4.3 — Paravirtualized Display (`Looking Glass`) & VirtIO-FS** | Weeks 14–20 | `2027-02-16` → `2027-04-06` | ⚪ Planned | `Ryan-i9` + `pve` |
| **L2** | **M2.2 — `OpenDarwinNV.kext` Multi-GPU (Ampere, Ada, Blackwell)** | Weeks 16–26 | `2027-03-02` → `2027-05-18` | ⚪ Planned | `Ryan-i9` + `pve` |
| **L2** | **M2.4 — Universal Peripheral, Wi-Fi 6E/7, Audio & NVMe Suite** | Weeks 16–28 | `2027-03-02` → `2027-06-01` | ⚪ Planned | `Ryan-i9` |
| **L3** | **M3.2 — Darwin OSS Source Rebuilder & Removed-Slice Relinker** | Weeks 18–30 | `2027-03-16` → `2027-06-15` | ⚪ Planned | `Ryan-i9` |
| **L3** | **M3.3 — Kernel `#UD` ISA Emulator (AVX-512/AMD) & ANE/Metal Shims** | Weeks 22–36 | `2027-04-13` → `2027-07-27` | ⚪ Planned | `Ryan-i9` |
| **L2** | **M2.3 — AMD RDNA3/4, Ryzen iGPU & Intel Arc/Xe Driver Stack** | Weeks 24–40 | `2027-04-27` → `2027-08-24` | ⚪ Planned | `Ryan-i9` |
| **L4** | **M4.4 — Automated Hardware-in-the-Loop (HIL) CI/CD Farm** | Weeks 20–40 | `2027-03-30` → `2027-08-24` | ⚪ Planned | `pve` + `dev` |

---

## 3. Pillar L1: Frictionless Universal Boot-Drive & Provisioning App

### Medium-Term Subplan `M1.1`: Hardware Telemetry & Compatibility Solver (`odb-probe` & `odb-solver`)
**Objective:** Inspect any Windows, Linux, or macOS machine without manual user guesswork and produce a deterministic `HardwareProfile.json` + resolved `BuildPlan.json`.

#### Short-Term Goal `S1.1.1` — Deep CPU, PCIe, USB Port-Map & NVMe Enumerator (Weeks 1–2)
- **How We Will Tackle It:** Expand [odb_probe.py](file:///c:/Users/you/Documents/Development/opendarwin-boot/tools/odb-probe/odb_probe.py) and port its core into a native Rust crate (`crates/odb-probe`) using Windows `CfgMgr32` / `SetupAPI` / `NtQuerySystemInformation` and Linux `sysfs` / `procfs`. Extract exact CPUID leaves (`0x00`–`0x1F`, `0x80000000`–`0x80000021`), core topology (Intel P/E core masks, AMD CCD/CCX layout), PCIe `vendor:device:subsys:rev`, PCIe bridge paths (`\_SB.PCI0.PEG0.PEGP`), BAR sizes, Resizable BAR capability caps, USB controller companion routing, and NVMe namespace/block-size geometry.
- **Necessary Components:** Rust toolchain on `Ryan-i9` (`windows-sys`, `raw-cpuid`, `serde`), test profiles from `Ryan-i9` (`i9-9900K` + `Z390` + `RTX 5070 Ti` `10de:2c05`) and `pve` (`Ryzen 5 5500` + `GTX 1660 Ti` `10de:2182`).
- **Getting It Off the Ground (Day 1):** Initialize the Cargo workspace (`Cargo.toml`) at the repo root on `Ryan-i9` with `crates/odb-probe` and validate its JSON output against `tools/odb-probe/odb_probe.py` on both `Ryan-i9` and `pve`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Windows hides PCIe ACPI paths (`_ADR` /LocationStrings) unless queried via `DEVPKEY_Device_LocationPaths` / `DEVPKEY_Device_BiosDeviceName`.
  - *Mitigation:* Call `CM_Get_DevNode_PropertyW` with `DEVPKEY_Device_BiosDeviceName` and `DEVPKEY_Device_LocationPaths` directly so we get exact ACPI paths (e.g., `PCIROOT(0)#PCI(0100)#PCI(0000)`) without requiring third-party drivers.

#### Short-Term Goal `S1.1.2` — Raw Firmware Table Extractor: ACPI (`DSDT`/`SSDT`), SMBIOS & EDID (Weeks 2–3)
- **How We Will Tackle It:** Use Win32 `EnumSystemFirmwareTables('ACPI')` / `GetSystemFirmwareTable('ACPI', ...)` and `'RSMB'` on Windows (and `/sys/firmware/acpi/tables` + `/sys/firmware/dmi/tables` on Linux) to dump raw binary `DSDT.aml`, all `SSDT-*.aml` tables, `MCFG`, `DMAR`, `APIC`, SMBIOS structures, and active monitor EDID blocks (`WmiMonitorDescriptorMethods` / registry `EDID`).
- **Necessary Components:** `crates/odb-probe` firmware module + embedded `iasl` (ACPICA disassembler) binary or pure-Rust AML parser.
- **Getting It Off the Ground:** Implement `dump_acpi_tables()` in `crates/odb-probe` on `Ryan-i9` and verify it extracts `Ryan-i9`'s Gigabyte Z390 `DSDT.aml` and `SSDT` tables cleanly into a `.zip` / directory bundle without administrator elevation where possible.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* OEM `DSDT` tables often contain buggy AML or non-standard Embedded Controller (`EC0`/`H_EC`/`ECDV`) names and `_STA` methods.
  - *Mitigation:* Parse AML opcodes directly (matching `SSDTTime` heuristics) to locate PNP0C09 (`_HID` `PNP0C09`), LPC bridge, HPET, RTC, and AWAC devices by hardware ID rather than hardcoded OEM symbol names.

#### Short-Term Goal `S1.1.3` — Declarative Compatibility & Quirk Solver (`odb-solver`) (Weeks 3–5)
- **How We Will Tackle It:** Build `crates/odb-solver` backed by versioned TOML/JSON rule catalogs (`catalog/cpus.toml`, `catalog/chipsets.toml`, [gpu-catalog.json](file:///c:/Users/you/Documents/Development/opendarwin-boot/drivers/gpu-catalog.json), `catalog/peripherals.toml`). Given a `HardwareProfile.json` and target macOS version (e.g., Monterey 12 through Tahoe 16+), compute:
  1. Target SMBIOS (`iMacPro1,1`, `MacPro7,1`, `iMac20,2`),
  2. Required OpenCore Booter/Kernel/UEFI quirks (e.g., `DevirtualiseMmio`, `SetupVirtualMap`, `RebuildAppleMemoryMap`, `ProvideCurrentCpuInfo`, `AppleXcpmCfgLock`),
  3. Required ACPI hotpatches and kernel patches (AMD Vanilla patches with automatic core-count byte substitution, Intel hybrid `CpuTopologyRebuild`),
  4. Required kext list & GPU driver track (`NVDATuring.kext`, `OpenDarwinNV.kext`, `WhateverGreen`, etc.),
  5. Actionable warnings for unsupported hardware (e.g., disabling an incompatible secondary NVMe slot via `SSDT` if a user has a Samsung PM981 alongside a supported drive).
- **Necessary Components:** Dortmund/Dortania OpenCore quirk matrix encoded as machine-readable rules + unit tests covering Intel Coffee Lake (`Ryan-i9`), AMD Zen 3 (`pve`), Laptop Ice Lake/Alder Lake, and Proxmox QEMU `q35`.
- **Getting It Off the Ground:** Encode the first 4 reference profiles (`Ryan-i9 Z390`, `pve Ryzen 5500`, `QEMU q35`, `Generic Intel Comet Lake`) as golden test fixtures in `crates/odb-solver/tests/`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Motherboard BIOS updates can change MMIO whitelist regions (`DevirtualiseMmio`) and CFG Lock status.
  - *Mitigation:* Parse the extracted `MCFG` / UEFI memory map when available, and include a safe fallback quirk preset + `VerifyMsrE2` automatic check on first boot.

---

### Medium-Term Subplan `M1.2`: Zero-Mac Apple Installer & Asset Engine (`odb-fetch`)
**Objective:** Download and assemble both lightweight Recovery images (`~650 MB`) and full **offline** macOS installers (`~13–16 GB`) on Windows or Linux without ever needing a Mac.

#### Short-Term Goal `S1.2.1` — Native Rust `osrecovery.apple.com` Client & Chunklist Verifier (Weeks 2–3)
- **How We Will Tackle It:** Port the `osrecovery.apple.com` protocol (proven in `M0.2` via `macrecovery.py`) into `crates/odb-fetch` with async HTTP (`reqwest`), parallel byte-range downloading, automatic retry on CDN stalls, and streaming Apple `.chunklist` (`10 MB` chunk SHA-256) verification.
- **Necessary Components:** Board-ID / MLB database (`boards.json` covering High Sierra 10.13 through Sequoia 15 / Tahoe 16+).
- **Getting It Off the Ground:** Implement `odb-cli fetch-recovery --macos monterey -o ./cache/` on `Ryan-i9` and verify chunk-by-chunk parity against the `BaseSystem.dmg` fetched in `M0.2`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Apple's `osrecovery` session cookies expire if a slow connection takes >30 minutes.
  - *Mitigation:* Automatically re-authenticate and resume from the last verified 10 MB chunk using HTTP `Range: bytes=...` headers.

#### Short-Term Goal `S1.2.2` — Offline Full-Installer Unpacker (`swscan` Catalog -> Bootable Installer Volume on Windows/Linux) (Weeks 3–5)
- **How We Will Tackle It:** Query Apple's production Software Update catalog (`swscan.apple.com`), download `InstallAssistant.pkg` (`SharedSupport.dmg`), and unpack the XAR -> PBZX -> CPIO -> DMG hierarchy entirely in Rust on Windows/Linux to extract the internal `BaseSystem.dmg` and stage the full `SharedSupport.dmg` payload so target machines can install macOS **100% offline** (solving the classic problem where a target PC's Ethernet/Wi-Fi kext isn't supported inside base Recovery).
- **Necessary Components:** Pure-Rust XAR, PBZX (LZMA chunks), CPIO, and DMG (`UDIF` `koly` trailer + `zlib`/`lzfse`/`bzip2` blkx chunk reader) extractors.
- **Getting It Off the Ground:** Build a standalone DMG/PBZX stream extractor in `crates/odb-fetch` and test extracting `InstallAssistant.pkg` on `Ryan-i9`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* `SharedSupport.dmg` is 12–15 GB, which exceeds the 4 GB single-file limit of FAT32!
  - *Mitigation:* Format the USB installer's second partition as **HFS+ (Journaled)** or **ExFAT** (with `ExFatDxeLegacy.efi` / `OpenHfsPlus.efi` loaded in OpenCore), or use a dual-partition GPT layout (Partition 1: `512 MB` FAT32 ESP with OpenCore; Partition 2: `16 GB` HFS+ generated directly by our pure-Rust HFS+ volume builder!).

#### Short-Term Goal `S1.2.3` — Automated Apple KDK & NVIDIA/Linux Firmware Blob Fetcher (Weeks 5–6)
- **How We Will Tackle It:** Add a developer subcommand (`odb-cli fetch-sdk`) that pulls matching Apple Kernel Debug Kits (`KDK_*.dmg`), extracts `Kernel.framework` headers/symbols + `IOAcceleratorFamily2` binaries, and fetches signed NVIDIA GSP firmware blobs (`gsp_tu116.bin`, `gsp_tu10x.bin`, `gsp_ga10x.bin`, `gsp_ad10x.bin`) from `linux-firmware` / NVIDIA driver packages.
- **Necessary Components:** DMG/PKG unpacker from `S1.2.2`.
- **Getting It Off the Ground:** Automate fetching the Monterey `12.7.x` KDK and `560.35.03` GSP firmware blobs into `references/sdk/` on `Ryan-i9`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Apple Developer KDK URLs sometimes require developer session cookies or GitHub mirror fallback (`dortania/KdkSupportPkg`).
  - *Mitigation:* Support `dortania/KdkSupportPkg` public GitHub release mirrors automatically with SHA-256 pinning, plus optional user cookie/local file import.

---

### Medium-Term Subplan `M1.3`: OpenCore, ACPI SSDT & Driver Synthesizer (`odb-synth`)
**Objective:** Turn a `BuildPlan.json` into a complete, schema-validated `EFI/` directory ready to boot on bare metal or QEMU.

#### Short-Term Goal `S1.3.1` — Programmatic ACPI AML Hotpatch Compiler (Weeks 4–6)
- **How We Will Tackle It:** Generate binary AML tables (`SSDT-EC.aml`, `SSDT-USBX.aml`, `SSDT-PLUG.aml`, `SSDT-AWAC.aml`, `SSDT-HPET.aml`, `SSDT-RTC0.aml`, and GPU/NVMe slot `_DSM`/`_STA` SSDTs) directly from the host's parsed `DSDT.aml` PCIe/LPC paths.
- **Necessary Components:** Embedded AML bytecode emitter (or bundled `iasl.exe` / `iasl` binary invoked by `crates/odb-synth`).
- **Getting It Off the Ground:** Implement AML generation for `SSDT-EC`, `SSDT-USBX`, and `SSDT-PLUG` on `Ryan-i9` and verify byte-for-byte validity with `iasl -d`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Wrong LPC/PCI root bridge names (`PCI0.LPCB` vs `PC00.SBUS` vs `S0D0`) cause OpenCore ACPI injection to silently no-op.
  - *Mitigation:* Always extract the exact parent scope string from the host's `DSDT.aml` in `S1.1.2` before emitting the SSDT.

#### Short-Term Goal `S1.3.2` — Deterministic `config.plist` Generator & `ocvalidate` Gate (Weeks 6–8)
- **How We Will Tackle It:** Serialize the complete OpenCore `config.plist` in Rust (`plist` crate), generate valid Apple SMBIOS serials/MLB/UUID (`macserial` algorithm), order all kexts (`Lilu.kext` first, then `VirtualSMC.kext`, then GPU/Audio/NIC plugins), and run the official `ocvalidate` binary (matching the bundled OpenCore version `1.0.8`) as a hard pre-flight gate.
- **Necessary Components:** `plist` crate, bundled `ocvalidate` binary for Windows/Linux/macOS.
- **Getting It Off the Ground:** Generate the exact `config.plist` used by VM `210` (`macos-turing-dev`) programmatically from `odb-synth` and pass `ocvalidate` with zero warnings.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Version skew between `OpenCore.efi` and `config.plist` schema causes boot-time halts.
  - *Mitigation:* Pin `OpenCorePkg` version and its matching `ocvalidate` binary in a single atomic manifest (`catalog/opencore-lock.json`).

#### Short-Term Goal `S1.3.3` — Kext & Driver Bundle Repository Manager (Weeks 7–9)
- **How We Will Tackle It:** Maintain a signed/checksummed manifest of both upstream Acidanthera kexts (`Lilu`, `VirtualSMC`, `WhateverGreen`, `AppleALC`, `NVMeFix`, `RestrictEvents`) and our own OpenDarwinBoot drivers (`NVDATuring.kext`, `OpenDarwinNV.kext`, `OpenDarwinCPU.kext`), automatically downloading and caching them on `Ryan-i9`.
- **Necessary Components:** `catalog/kext-registry.json` + Forgejo release integration.
- **Getting It Off the Ground:** Create `catalog/kext-registry.json` and wire `odb-cli synth --profile profile.json -o ./build/EFI`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Conflicting kexts (e.g., loading both `WhateverGreen`'s NVIDIA blocker `-wegnoegpu` and `NVDATuring.kext` on the same PCI device).
  - *Mitigation:* Encode explicit `conflicts_with` and per-PCI-ID `IONameMatch` exclusion rules in `odb-solver`.

---

### Medium-Term Subplan `M1.4`: Rufus-Style Raw Disk Flasher & Tauri Desktop Studio (`odb-flash` & `odb-studio`)
**Objective:** Deliver a fast, foolproof desktop app and CLI that creates physical USB boot drives and VM disk images with one click, plus a post-boot macOS installer app.

#### Short-Term Goal `S1.4.1` — Safe Raw Block I/O & USB Drive Partitioner (`odb-flash`) (Weeks 6–8)
- **How We Will Tackle It:** Drawing on **Rufus**'s Windows raw disk architecture:
  1. Enumerate physical disks via WMI / `IOCTL_STORAGE_QUERY_PROPERTY`, strictly filtering out non-removable system/boot disks (`BusType != Usb` unless `--allow-fixed-disk` or VM `.img`/`.qcow2` output is chosen),
  2. Dismount and lock all existing volumes on the target USB (`FSCTL_LOCK_VOLUME` + `FSCTL_DISMOUNT_VOLUME` + `IOCTL_DISK_DELETE_DRIVE_LAYOUT`),
  3. Write a clean protective MBR + GPT header, format Partition 1 (`512 MB` FAT32 `EFI`) and Partition 2 (Recovery/Offline Installer HFS+/FAT32), stream files with progress callbacks, and verify partition CRCs.
- **Necessary Components:** Rust `gpt`, `fatfs`, and custom HFS+ volume writer crates.
- **Getting It Off the Ground:** Implement `.img` / `.vhd` / `.qcow2` file-backed image generation first (testable in 2 seconds on `Ryan-i9` without plugging in a USB stick!), then add physical `\\.\PhysicalDriveN` support behind a strict drive-safety check.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Windows Explorer / Defender immediately opens handles on newly created USB partitions mid-flash, causing `ERROR_ACCESS_DENIED` (`os error 5`).
  - *Mitigation:* Use Rufus's proven sequence: clear drive layout (`IOCTL_DISK_DELETE_DRIVE_LAYOUT`), disable automount temporarily or write both Partition 1 and Partition 2 images directly through the locked raw `\\.\PhysicalDriveN` handle at their exact LBA offsets before calling `IOCTL_DISK_UPDATE_PROPERTIES` at the very end!

#### Short-Term Goal `S1.4.2` — OpenDarwinBoot Desktop Studio (`Tauri 2.0` + `Rust` + `React/TypeScript`) (Weeks 8–11)
- **How We Will Tackle It:** Build a native desktop GUI on `Ryan-i9` (using the same Tauri 2.0 + Rust + `cargo-xwin` / NSIS toolchain already established across your Forgejo repos in [INFRASTRUCTURE.md](file:///c:/Users/you/Documents/Development/INFRASTRUCTURE.md)) with four views:
  1. **Hardware Scanner:** Live tree of CPU, GPUs, Motherboards, Audio, NICs, Storage, and Compatibility badges (Green = Native/Supported, Blue = OpenDarwin Driver, Amber = Quirk/Patch applied, Red = Action needed).
  2. **OS & Driver Customizer:** Pick macOS version (Monterey → Sequoia/Tahoe), toggle OpenDarwin GPU drivers (`NVDATuring`, etc.), dual-boot mode, or Proxmox/QEMU export.
  3. **USB / VM Image Flasher:** Rufus-style target device selector, live download + write + verification progress bars, and serial/debug log viewer.
  4. **Post-Boot & Driver Lab:** Live kext builder, VBIOS/ACPI inspector, and 1-click Proxmox deployment over SSH.
- **Necessary Components:** Node + Rust + Tauri v2 on `Ryan-i9`.
- **Getting It Off the Ground:** Scaffold `apps/odb-studio` in the workspace and wire the first screen (`Scan This PC`) to `crates/odb-probe`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Raw USB disk flashing requires Administrator/root privileges while the main GUI runs as a normal user.
  - *Mitigation:* Spawn a small elevated helper binary (`odb-flash-helper.exe` via `ShellExecuteExW("runas")` on Windows / `pkexec` on Linux) communicating over a named pipe with the unprivileged Tauri UI.

#### Short-Term Goal `S1.4.3` — Post-Boot macOS Companion & Toolchain Installer (`odb-setup`) (Weeks 10–12)
- **How We Will Tackle It:** Place `OpenDarwinSetup.app` (and CLI `odb-setup`) directly onto the USB drive's EFI/Installer partition so once macOS boots to the desktop:
  1. It verifies loaded kexts (`kmutil showloaded`) and GPU acceleration (`ioreg -l | grep -iE "NVDA|IOAccelerator"`),
  2. Copies the working `EFI/` folder from the USB onto the internal NVMe drive's ESP so the USB stick can be unplugged,
  3. Installs `NVDATuring.kext` / `OpenDarwinNV.kext` into `/Library/Extensions` + triggers `kmutil install --update-all` + installs userspace Vulkan/MoltenVK ICDs (`/usr/local/share/vulkan/icd.d/`),
  4. Offers 1-click installation of Homebrew, Xcode CLT, Vulkan tools, and user apps.
- **Necessary Components:** Universal (`x86_64` + `arm64`) macOS binary built via CI on `mac-mini-m4`.
- **Getting It Off the Ground:** Write the CLI core of `odb-setup` and test it inside Proxmox VM `210` (`macos-turing-dev`) as soon as Monterey finishes installing!
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* macOS Monterey+ requires a reboot after `kmutil install` rebuilds the Auxiliary Kernel Collection (`AuxKC`) before third-party `/Library/Extensions` kexts load.
  - *Mitigation:* Inject early-boot critical kexts via OpenCore's `EFI/OC/Kexts` (which XNU loads immediately without waiting for `AuxKC` rebuild!), and use `AuxKC` + `/Library/Extensions` only when persistent system-volume integration is needed.

---

## 4. Pillar L2: Full Open-Source Driver Stack for All Computers & Peripherals

### Medium-Term Subplan `M2.1`: NVIDIA Turing (`TU116` / GTX 1660 Ti) Full Bring-Up (`NVDATuring.kext`)
**Objective:** Take our `NVDATuring.kext` from PCIe BAR probe (`M2`) through GSP RISC-V boot (`M3`), `NVDisplay 3.0` HDMI/DP modesetting (`M4`), GPFIFO/DMA (`M5`), and `NVK`/`MoltenVK` 3D & Compute (`M6`) on Proxmox VM `210`.

#### Short-Term Goal `S2.1.1` — `NVDATuringStartup.kext` BAR Mapping, VBIOS/DCB Parser & `nvturing-ctl` (Weeks 3–6)
- **How We Will Tackle It:** Expand [NVDATuringStartup.cpp](file:///c:/Users/you/Documents/Development/opendarwin-boot/drivers/NVDATuring/NVDATuringStartup.cpp) with:
  1. VBIOS ROM extraction from `NV_PROM` (`BAR0 + 0x300000`, `1 MB`) with fallback to shadow RAMIN (`BAR0 + 0x700000`),
  2. BIT (`BIOS Information Table`) and DCB 4.1 (`Device Control Block`) parser enumerating all physical HDMI/DP connectors, SOR links, and I2C/AUX ports on the MSI GTX 1660 Ti (`Subsys 1462:3750`),
  3. On-die thermal sensor (`NV_THERM` `0x020400`) and crystal strap (`NV_PEXTDEV_BOOT_0` `0x101000`) reader,
  4. `NVDATuringDiagUserClient` (`IOUserClient`) + userspace CLI `nvturing-ctl` (`info`, `dump-vbios`, `read-reg`, `test-bar1`).
- **Necessary Components:** Monterey KDK headers (`KDK_12.7.x`), `mac-mini-m4` or `dev` (`196`) Clang cross-compiler, and VM `210`.
- **Getting It Off the Ground:** Implement `NVDATuringVbios.cpp` (pure C++ VBIOS BIT/DCB parser — testable standalone on `Ryan-i9` against a dumped `.rom` file before even loading into the kernel!) and `NVDATuringDiagUserClient.cpp`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Under VFIO passthrough, the primary GPU's `NV_PROM` aperture can return `0xFF` if the host POSTed the card and disabled the ROM shadow.
  - *Mitigation:* Dump the clean VBIOS on `pve` via `pve-vfio-toggle.sh dump-vbios` (or pass `romfile=tu116_1660ti.rom` in QEMU `hostpci0`), and allow `NVDATuringStartup` to read from PCI expansion ROM / RAMIN or embedded firmware resource if `NV_PROM` is unmapped.

#### Short-Term Goal `S2.1.2` — XNU OS Abstraction Layer (`os-interface-xnu.cpp`) & GSP Firmware Boot (`gsp_tu116.bin`) (Weeks 6–10)
- **How We Will Tackle It:** Implement the 141 `os_*` functions mapped in [OS_INTERFACE_MAP.md](file:///c:/Users/you/Documents/Development/opendarwin-boot/docs/OS_INTERFACE_MAP.md), compile `open-gpu-kernel-modules/src/nvidia/` (`NVRM` + `NVOC` generated headers for `TU102`/`TU116`) into an XNU kernel library, allocate physically contiguous DMA pages via `IOBufferMemoryDescriptor::inTaskWithPhysicalMask` + `IODMACommand::OutputHost64` to construct the 3-level Radix3 page table for `gsp_tu116.bin`, load `acr_ucode_load` and `booter_load-tu116` onto the SEC2 Falcon in High-Secure mode, lock WPR2 at top-of-VRAM, release the GSP RISC-V core from reset, and complete the `cmdq`/`msgq` RPC ring handshake (`NV_VGPU_MSG_EVENT_GSP_INIT_DONE`).
- **Necessary Components:** `open-gpu-kernel-modules` (`560.35.03`), signed `nvidia/tu116/gsp/` blobs from `linux-firmware`, QEMU VFIO MMIO trace harness (`M0.4`).
- **Getting It Off the Ground:** Build a userland/host compilation harness on `Ryan-i9` / `dev` (`196`) that compiles `src/nvidia/` with `-mkernel -fapple-kext` flags against mock/KDK headers so we resolve all compiler/ABI issues in seconds on `Ryan-i9` before testing inside VM `210`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* GSP firmware `booter_load` fails with a Falcon mailbox error code (`NV_PGSP_FALCON_MAILBOX0`) if WPR2 alignment or Radix3 physical addresses are misformatted.
  - *Mitigation:* Boot our Reference Linux VFIO VM (`M0.4`) on `pve` with `nvidia-open 560.35.03` and `trace:vfio_region_read/write` enabled; diff the exact sequence of BAR0 writes to `0x110000` (`NV_PGSP`) and `0x840000` (`NV_PSEC`) against our XNU kext's trace!

#### Short-Term Goal `S2.1.3` — `NVDATuringFramebuffer` (`IOFramebuffer`) & `NVDisplay 3.0` (`NVKMS`) Modesetting (Weeks 10–14)
- **How We Will Tackle It:**
  1. **Stage A (Immediate Desktop via BAR1 Linear Scanout):** Subclass `IOFramebuffer` (`NVDATuringFramebuffer`), expose the UEFI GOP / BAR1 VRAM aperture via `getApertureRange(kIOFBSystemAperture)`, and verify macOS `WindowServer` renders the Monterey desktop into GDDR6 VRAM.
  2. **Stage B (Full `NVDisplay 3.0` Modesetting):** Implement the 52 `nvkms_*` OS hooks in `nvidia-modeset-os-interface-xnu.cpp`, initialize `TURING_DISP_CORE_CHANNEL_A` (`0xc57d`), `TURING_DISP_WINDOW_CHANNEL_A` (`0xc57e`), and `TURING_DISP_CURSOR_CHANNEL_A` (`0xc57a`), and wire HDMI/DP hotplug, EDID parsing, mode switching, and `VSLDoInterruptService` VBlank interrupts.
- **Necessary Components:** `open-gpu-kernel-modules/src/nvidia-modeset/`, `apple-oss-distributions/IOGraphics` headers, `WebDriver-387` `NVDA` vtable reference.
- **Getting It Off the Ground:** Implement Stage A (`NVDATuringFramebuffer` linear BAR1 scanout) first so we get a working macOS GUI on `NVDATuring.kext` even before full `NVKMS` channel bring-up!
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* `WindowServer` crashes or loops if `IOFramebuffer` returns inconsistent pixel format strings (`IO32BitDirectPixels`) or missing `IODisplayConnect` nubs.
  - *Mitigation:* Replicate the exact `IORegistry` properties (`IOFBMemorySize`, `IODisplayPrefsKey`, `AAPL,ndrv-dev`) observed in `NVDAResmanWeb.kext` (`NVDA::start` / `NVDA::enableController`).

#### Short-Term Goal `S2.1.4` — GPFIFO Channels, DMA Copy Engine, Mesa `NVK`/`NAK` & Metal Bridge (Weeks 14–18)
- **How We Will Tackle It:** Allocate `TURING_CHANNEL_GPFIFO_A` (`0xc46f`), `TURING_DMA_COPY_A` (`0xc5b5`), `FERMI_TWOD_A` (`0x902d`), `TURING_A` (`0xc597`), and `TURING_COMPUTE_A` (`0xc5c0`) via NVRM/GSP RPC; expose `NVDATuringUserClient` (`IOUserClient`) for BO allocation, GMMU VA binding, doorbell mapping (`NV_USERMODE`), and pushbuffer submission; port Mesa's `NVK` winsys (`nvk_ws_darwin.c`) + `NAK` (`SM_75`) compiler to macOS userspace (`libvulkan_nvturing.dylib`); and layer `MoltenVK` + `NVDATuringAccelerator` (`IOGraphicsAccelerator2` + `IOSurface` zero-copy) on top.
- **Necessary Components:** `mesa/src/nouveau` (`nvk`, `nak`), `MoltenVK`, `NVDATuringUserClient`.
- **Getting It Off the Ground:** Build `nvturing-test-dma` first to submit a 16-byte `NOP` + semaphore release pushbuffer over `TURING_CHANNEL_GPFIFO_A` (`0xc46f`) and verify the GPU writes the completion value to system memory!
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Apple's private `IOAcceleratorFamily2` C++ vtables (`IOGraphicsAccelerator2`, `IOAccelDevice2`, `IOAccelShared2`) are undocumented.
  - *Mitigation:* Decouple 3D/Compute execution (`NVK` + `MoltenVK` talking directly to our own clean `NVDATuringUserClient`!) from `IOAcceleratorFamily2`, and use our `llvm-nm`/Ghidra dump of `GeForceWeb.kext` (`nvAccelerator`, `nvSharedUserClient`) to implement only the exact `IOAcceleratorFamily2` vtable slots needed for `IOSurface` sharing and `WindowServer` acceleration.

---

### Medium-Term Subplan `M2.2`: Multi-GPU Generalization (`OpenDarwinNV.kext` — Ampere, Ada, Blackwell)
**Objective:** Scale the XNU NVRM + GSP + NVKMS + NVK architecture from `TU116` to all GSP-capable NVIDIA GPUs (`TU10x`, `GA10x`, `AD10x`, `GB20x`), including **`Ryan-i9`'s RTX 5070 Ti (`10de:2c05`)**.

#### Short-Term Goal `S2.2.1` — Multi-Architecture GSP Dispatcher & `NVDisplay 4.0` Port (Weeks 16–22)
- **How We Will Tackle It:** Enable `GA102`/`GA104`/`AD102`/`AD104` HAL modules in our XNU `NVRM` build, bundle per-architecture GSP firmware (`gsp_tu10x.bin`, `gsp_ga10x.bin`, `gsp_ad10x.bin`), and enable `NVDisplay 4.0` (`0xc67d` / `0xc77d`) in `NVKMS`.
- **Necessary Components:** Upstream `open-gpu-kernel-modules` (`560+` / `570+` tags adding Blackwell `GB20x` support) and [gpu-catalog.json](file:///c:/Users/you/Documents/Development/opendarwin-boot/drivers/gpu-catalog.json).
- **Getting It Off the Ground:** Add table-driven PCI ID matching and firmware selection in `NVDATuringStartup` (renaming the multi-arch kext target to `OpenDarwinNV.kext` while keeping `NVDATuring.kext` alias).
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* `gsp_ga10x.bin` and `gsp_ad10x.bin` exceed 45–60 MB, which is too large to embed directly inside the `.kext` binary's Mach-O `__DATA` segment (`kmutil` limits kext segment sizes).
  - *Mitigation:* Stream firmware from `OSKextRequestResource` (`Contents/Resources/*.bin.lz4` compressed with LZ4 inside the kext bundle and decompressed into `IOBufferMemoryDescriptor` pages at `start()`).

#### Short-Term Goal `S2.2.2` — Multi-ISA `NVK` + `NAK` (`SM_75` → `SM_86` → `SM_89` → `SM_120`) & Metal Interposer (Weeks 20–26)
- **How We Will Tackle It:** Compile Mesa `NVK` + `NAK` on macOS with all Turing, Ampere, Ada, and Blackwell shader targets enabled, and implement `VK_EXT_metal_objects` / `IOSurface` zero-copy bridging so Metal apps and `WindowServer` render on any modern GeForce RTX card.
- **Necessary Components:** Rust compiler (for Mesa `NAK`), Meson build configuration targeting Darwin `x86_64`.
- **Getting It Off the Ground:** Cross-compile `mesa/src/nouveau/compiler` (`nak`) as a static library on `Ryan-i9` / `mac-mini-m4` and run its unit test suite against `SM_75`, `SM_86`, and `SM_89` shaders.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Mesa's build system assumes Linux `drm.h` / `libdrm` headers.
  - *Mitigation:* Provide a thin `drm_uapi_shim/` header directory and replace `nvk_ws_drm.c` with `nvk_ws_opendarwin.c` calling `IOConnectCallMethod`.

---

### Medium-Term Subplan `M2.3`: Unsupported AMD (`RDNA3`/`RDNA4` & Ryzen iGPUs) and Intel (`Arc`/`Xe`) Graphics
**Objective:** Apply the same userspace-Vulkan (`RADV` / `ANV`) + thin XNU `IOFramebuffer` / `IOUserClient` architecture to modern AMD and Intel GPUs that Apple never supported.

#### Short-Term Goal `S2.3.1` — AMD RDNA3/RDNA4 & Ryzen APU (`Phoenix`/`Granite Ridge`) Stack (Weeks 24–32)
- **How We Will Tackle It:** Port the Linux `amdgpu` DMCUB/PSP firmware loader + `DCN 3.x` display modesetting behind `IOFramebuffer`, and connect Mesa's `RADV` + `ACO` shader compiler to a thin `OpenDarwinAMDGPUUserClient` (`AMDGPU_CS` pushbuffer submission).
- **Necessary Components:** Linux `drivers/gpu/drm/amd/amdgpu` reference, `mesa/src/amd/vulkan` (`RADV`).
- **Getting It Off the Ground:** Extract the minimal PSP + SMU + GMC + GFX11 ring initialization sequence from Linux `amdgpu` into a standalone specification `docs/AMD_RDNA3_MAP.md`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* AMD's `DC` (Display Core) in Linux is large and uses floating-point math inside the kernel (`dml/`).
  - *Mitigation:* Use UEFI GOP linear scanout (`Stage A`) for immediate display + run Display Mode Library (`DML`) calculations in a privileged userspace daemon or compile the `dml` translation unit with explicit `-mno-red-zone` FP state save/restore (`fpu_kern_enter` equivalent).

#### Short-Term Goal `S2.3.2` — Intel Iris Xe & Arc (`DG2` / `Battlemage`) Stack (Weeks 30–40)
- **How We Will Tackle It:** Port Intel `Xe` GuC firmware loader + `i915`/`xe` display engine to `IOFramebuffer` and wire Mesa `ANV` (`src/intel/vulkan`) to `OpenDarwinXeUserClient`.
- **Necessary Components:** Linux `drivers/gpu/drm/xe` reference, `linux-firmware/i915` & `xe` GuC blobs, Mesa `ANV`.
- **Getting It Off the Ground:** Document Intel `Alder Lake` / `Raptor Lake` / `Arc` BAR0 MMIO + GuC boot sequence in `docs/INTEL_XE_MAP.md`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Intel integrated GPUs rely on stolen memory (`DSM` / `GMS`) configured by BIOS.
  - *Mitigation:* Read `BDSM` (`0x5C`) PCI config register directly in `IOPCIDevice::start` and map stolen memory alongside GGTT/PPGTT page tables.

---

### Medium-Term Subplan `M2.4`: Universal Peripheral, Networking, Audio & Storage Driver Suite
**Objective:** Ensure every subsystem on an Intel or AMD desktop/laptop works out of the box once booted into macOS.

#### Short-Term Goal `S2.4.1` — Modern Ethernet (2.5G/5G/10G) & Wi-Fi 6E/7 (`AX210`/`BE200`/Qualcomm/MTK) (Weeks 16–22)
- **How We Will Tackle It:** Package and extend `IONetworkController` / `IO80211Family` drivers for Intel `I225-V`/`I226-V` (`AppleIGC`), Realtek `RTL8125`/`RTL8126`, Aquantia `AQC107`/`AQC113`, and Intel `AX210`/`AX211`/`BE200` (`itlwm` + modern `802.11ax`/`802.11be` firmware loader), plus a DriverKit / `IONetworkFamily` bridge that avoids deprecated `IO80211Family` KPIs on Sonoma/Sequoia/Tahoe.
- **Necessary Components:** `OpenIntelWireless` (`itlwm`), Linux `iwlwifi` / `mt76` / `ath11k` / `ath12k` firmware & HAL references.
- **Getting It Off the Ground:** Test `Ryan-i9`'s onboard Intel CNVi Wi-Fi + Intel `I219-V` Gigabit Ethernet detection in `odb-probe` and verify automatic kext selection in `odb-solver`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Apple removed legacy `IO80211Family.kext` in newer macOS versions in favor of `IO80211FamilyLegacy` / DriverKit networking.
  - *Mitigation:* Present Wi-Fi adapters as an `IOEthernetController` virtual Ethernet interface paired with a native menu-bar WPA3/802.11ax supplicant daemon (`HeliPort`-style integrated directly into `odb-setup`), which works on **every** macOS version with zero private `IO80211` vtable breakage!

#### Short-Term Goal `S2.4.2` — Auto-Synthesized Audio (`ALC*` / AMD ACP / Intel SST) & Non-Standard NVMe Fixer (Weeks 22–28)
- **How We Will Tackle It:**
  1. **Audio:** Parse the host's HDA pin complex configuration (or ALSA `/proc/asound/card*/codec#*`) in `odb-probe` and automatically synthesize custom `AppleALC` layout/platform XML tables when a motherboard uses an unlisted codec layout, plus USB/HDMI/DP audio routing (`10de:1aeb` on our GTX 1660 Ti!).
  2. **NVMe:** Extend `NVMeFix` to intercept non-standard 4K/512e namespace formatting and broken APST power-state transitions on budget Phison/Realtek/Samsung controllers.
- **Necessary Components:** `AppleALC` layout schema, `NVMeFix`, `IONVMeFamily` symbol map.
- **Getting It Off the Ground:** Enable HDMI/DP audio (`10de:1aeb`) on the GTX 1660 Ti in VM `210` via `AppleALC` / `HDAController` pin configuration.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Laptop Intel Smart Sound Technology (`SST` / `SOF`) and AMD Audio Co-Processor (`ACP`) DMICs do not use standard Intel HDA registers.
  - *Mitigation:* Port the lightweight Linux `snd-acp` / `sof` firmware mailbox init into an `IOAudioFamily` driver for laptop internal microphones and speakers.

---

## 5. Pillar L3: Rebuilding macOS Binaries for Running Newest macOS Versions Natively on Intel/AMD

### Medium-Term Subplan `M3.1`: Automated XNU, Kext & `dyld_shared_cache` RE & Binary Diffing Farm (`Ryan-i9`)
**Objective:** Use `Ryan-i9`'s 16 threads and 32 GB RAM to systematically decompile, index, and diff Apple's kernel, kexts, and private frameworks across macOS 12 → 13 → 14 → 15 → 16+.

#### Short-Term Goal `S3.1.1` — Headless Ghidra / LLVM Symbol & Vtable Indexer on `Ryan-i9` (Weeks 2–4)
- **How We Will Tackle It:** Build `tools/re-farm/` on `Ryan-i9` (Python + LLVM `llvm-nm`/`llvm-objdump`/`llvm-cxxfilt` + headless Ghidra analyzer) to extract every `OSMetaClass` constructor, virtual table layout, size, and external KPI import from Apple KDKs and `dyld_shared_cache_x86_64` into a searchable SQLite/Parquet database (`re_symbols.db`).
- **Necessary Components:** LLVM tools on `Ryan-i9`, extracted `WebDriver-387` symbols (from `M1.2`), Monterey/Ventura/Sonoma/Sequoia KDKs.
- **Getting It Off the Ground:** Pull the extracted `WebDriver-387` symbol dumps from `dev` (`196`) onto `Ryan-i9` and build `tools/re-farm/vtable_diff.py` to compare `IOFramebuffer` and `IOAcceleratorFamily2` vtable slots across macOS 10.13, 12.7, 13.6, 14.x, and 15.x.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Full Ghidra auto-analysis on a 2 GB `dyld_shared_cache` takes hours if run monolithically.
  - *Mitigation:* Split images out of the shared cache first (`dyld-shared-cache-extractor`) and run targeted LLVM symbol/vtable/relocation passes (`<5 seconds` per binary), invoking full Ghidra decompilation only on specific functions of interest (`SkyLight`, `MTLCompiler`, `IOAcceleratorFamily2`).

---

### Medium-Term Subplan `M3.2`: Rebuilding Open-Source Darwin (`apple-oss-distributions`) & Relinking Stripped x86_64 Binaries
**Objective:** Compile Apple's open-source Darwin components natively for Intel/AMD x86_64 and reconstruct/relink closed components when Apple strips x86_64 slices or drops legacy hardware checks.

#### Short-Term Goal `S3.2.1` — Automated Darwin `xnu` + Core Kext Builder (`IOGraphics`, `IOPCIFamily`, `IOHIDFamily`) (Weeks 18–24)
- **How We Will Tackle It:** Set up a reproducible Clang/LLVM cross-compilation pipeline on `Ryan-i9` (via WSL2/Docker or `mac-mini-m4` runner) that compiles `apple-oss-distributions` (`xnu`, `IOGraphics`, `IOPCIFamily`, `IOStorageFamily`, `apfs` headers, `dyld`, `Libc`) from source with first-class support for AMD Zen (`AuthenticAMD` native topology & TSC calibration) and Intel non-Apple CPUs.
- **Necessary Components:** `apple-oss-distributions` release tags (`macOS-12.7` through `macOS-15.x`), Xcode/LLVM toolchain.
- **Getting It Off the Ground:** Compile `IOGraphics` (`IOFramebuffer.kext` / `IONDRVSupport.kext`) from `references/IOGraphics` against the Monterey KDK to verify binary-compatible kext generation.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Apple's public `xnu` tarball omits several internal `PrivateHeaders` (`CoreAnalytics`, `AppleSEPManager`, etc.).
  - *Mitigation:* Harvest missing headers from the matching Apple KDK + previous open-source Darwin drops into a curated `darwin-sdk-overlay/` repository.

#### Short-Term Goal `S3.2.2` — Mach-O Binary Relinker & Removed-Slice Transporter (Weeks 24–30)
- **How We Will Tackle It:** Build a Rust Mach-O binary surgical tool (`crates/odb-macho`) that can:
  1. Transplant `x86_64` / `x86_64h` slices from the last supported macOS build into newer universal binaries or `BootKernelExtensions.kc` / `dyld_shared_cache`,
  2. Rewrite Mach-O bind/rebase opcodes (`LC_DYLD_INFO_ONLY` / `LC_DYLD_CHAINED_FIXUPS`) and vtable offsets when a parent class in a newer macOS release adds/removes virtual methods,
  3. Re-sign modified Mach-O binaries with ad-hoc `LC_CODE_SIGNATURE` (`CodeDirectory` v20400 SHA-256 pages).
- **Necessary Components:** Rust `goblin` / `object` crates + custom Mach-O chained-fixup writer.
- **Getting It Off the Ground:** Build `crates/odb-macho` with ad-hoc `LC_CODE_SIGNATURE` signing and `LC_BUILD_VERSION` / symbol-import rewriting, and test it on a sample kext/framework on `Ryan-i9`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* `dyld` in macOS Ventura+ uses chained fixups (`LC_DYLD_CHAINED_FIXUPS`) and shared-cache relative branch islands that break if a dylib is naively extracted and modified.
  - *Mitigation:* Reconstruct proper `DYLD_CHAINED_PTR_64` fixup chains in `crates/odb-macho` or emit the patched dylib as an interposing library (`DYLD_INSERT_LIBRARIES` / `@rpath` override in unlocked SSV or `AuxKC`).

---

### Medium-Term Subplan `M3.3`: CPU Instruction Set Emulation (`#UD`), AMD MSR Virtualization & Apple Silicon Shims
**Objective:** Run newest macOS versions (Sonoma, Sequoia, Tahoe+) on CPUs lacking `AVX2`/`AVX-512` or on AMD Zen CPUs without fragile per-version hex patches, and shim Apple Silicon-only frameworks.

#### Short-Term Goal `S3.3.1` — `OpenDarwinCPU.kext`: Kernel `#UD` Instruction Emulator & AMD MSR/CPUID Handler (Weeks 22–30)
- **How We Will Tackle It:** Hook XNU's Invalid Opcode trap (`idt64` vector `0x06` `#UD` / `user_trap` & `kernel_trap` in `osfmk/i386/trap.c`) inside `OpenDarwinCPU.kext`:
  1. When a macOS binary executes an unsupported instruction (e.g., `AVX-512` `EVEX`-encoded instructions on AMD Zen 3 or Intel Alder Lake, or `AMX`/new ISA extensions), decode the instruction in-kernel and emulate it on `YMM` (`AVX2`) / `XMM` registers transparently!
  2. Intercept `#GP` (`0x0D`) faults caused by XNU reading/writing Intel-only MSRs (`MSR_IA32_PERF_CTL`, `MSR_PACKAGE_THERM_STATUS`, `MSR_IA32_MISC_ENABLE`) on AMD CPUs, translating them to AMD Zen `MSR_AMD_PSTATE` / `SMU` equivalents dynamically.
- **Necessary Components:** Fast x86_64 instruction decoder (`iced-x86` `no_std` in Rust or `Zydis` in C compiled into `OpenDarwinCPU.kext`).
- **Getting It Off the Ground:** Write a standalone userland harness on `Ryan-i9` using `Zydis` / `iced-x86` that decodes and emulates `EVEX` (`AVX-512`) instructions on `AVX2` registers with 100% bit-exactness against a reference test suite.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Trapping `#UD` on every SIMD instruction in a tight inner loop (e.g., inside `Accelerate.framework` `vDSP` / `BNNS` or `SkyLight`) adds trap-context-switch overhead.
  - *Mitigation:* Combine `#UD` trap emulation (for correctness on cold paths) with **dynamic binary patching / JIT trampoline** (`S3.2.2`): the first time a page triggers `#UD`, log the PC offset and rewrite the hot function in `Accelerate`/`SkyLight` to dispatch to its `AVX2` codepath!

#### Short-Term Goal `S3.3.2` — Apple Neural Engine (`ANE`) & Apple Silicon Feature Shims (Weeks 30–36)
- **How We Will Tackle It:** Newer macOS features (Live Text, Visual Look Up, Apple Intelligence / local CoreML models, Sonoma/Sequoia presenter overlay) query `AppleNeuralEngine.kext` (`H11ANEIn`) and Metal `MTLGPUFamilyApple7+` capabilities. Build `OpenDarwinANE.kext` + `OpenDarwinMTLShim.dylib` that report virtual ANE/Apple GPU capabilities and route `CoreML` / `MPSGraph` compute dispatches onto our GPU's Vulkan/Metal compute queues (`TURING_COMPUTE_A` `0xc5c0` / `SM_75+`).
- **Necessary Components:** Symbol/XPC interface map of `AppleNeuralEngine.framework` and `ANECompilerService` from `M3.1`.
- **Getting It Off the Ground:** Dump the IOKit user-client selectors of `H11ANEIn` from the macOS KDK / `dyld_shared_cache` using our `M3.1` RE farm.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Pre-compiled `.mlmodelc` bundles sometimes contain opaque ANE microcode (`hwx` binaries) alongside MIL/BNNS/Metal fallback graphs.
  - *Mitigation:* Return `kIOReturnNotPermitted` / `ANELoadModel` fallback flag specifically for raw `hwx` blobs while advertising `CoreML` GPU/BNNS acceleration so `CoreML.framework` automatically selects its built-in Metal/CPU execution graph without crashing the calling app.

---

### Medium-Term Subplan `M3.4`: Offline Kernel Collection (`.kc`) & `dyld_shared_cache` Rebuilder
**Objective:** Build and patch macOS 11–16+ `BootKernelExtensions.kc`, `AuxKC`, and `dyld_shared_cache` offline from Windows or Linux.

#### Short-Term Goal `S3.4.1` — Pure-Rust Kernel Collection (`.kc` MH_FILESET) Reader & Injector (`crates/odb-kc`) (Weeks 12–16)
- **How We Will Tackle It:** Parse Apple's `MH_FILESET` Mach-O format (`LC_FILESET_ENTRY` used in `BootKernelExtensions.kc` and `AuxKC`), inspect embedded kext `Info.plist` dictionaries and prelinked vtable binds, and support injecting/patching kexts offline from `Ryan-i9`.
- **Necessary Components:** Sample `BootKernelExtensions.kc` from our Monterey `BaseSystem.dmg` (`M0.2`).
- **Getting It Off the Ground:** Write `odb-kc list` in Rust on `Ryan-i9` to list all `LC_FILESET_ENTRY` kexts inside Monterey's `BootKernelExtensions.kc`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Modifying `BootKernelExtensions.kc` on the System volume requires disabling Signed System Volume (SSV) sealing (`Authenticated Root`) on Big Sur+.
  - *Mitigation:* Prefer OpenCore's in-memory `Kernel -> Add` prelink injection (which patches `BootKernelExtensions.kc` in RAM during `boot.efi` handoff without breaking the on-disk APFS seal!), and use offline `.kc` / APFS snapshot rebuilding only when replacing removed system frameworks on Sonoma/Sequoia/Tahoe+.

---

## 6. Pillar L4: Bootloader Installation, Dual-Booting & Virtual Machine Support

### Medium-Term Subplan `M4.1`: Intelligent Bootloader Manager & Non-Destructive Dual-Boot Engine (`odb-bootmgr`)
**Objective:** Allow users to dual-boot or multi-boot macOS alongside Windows 11 and Linux on a single PC with zero risk of losing access to their existing OS.

#### Short-Term Goal `S4.1.1` — Non-Destructive Partition Resizer, Multi-Boot ESP Manager & Boot-Loop Watchdog (Weeks 10–15)
- **How We Will Tackle It:**
  1. **Safe Partitioning:** Integrate Windows Volume Management (`IVdsVolumeShrink` / `Resize-Partition`) and Linux `parted`/`resize2fs`/`ntfsresize` wrappers with pre-shrink filesystem consistency checks,
  2. **Side-by-Side ESP Coexistence:** Install OpenCore to `\EFI\OpenDarwin\OpenCore.efi` (rather than overwriting `\EFI\BOOT\BOOTx64.efi` or `\EFI\Microsoft\Boot\bootmgfw.efi`), register a clean UEFI `BootXXXX` NVRAM entry via `SetFirmwareEnvironmentVariableW` / `efibootmgr`, and configure `OpenCanopy` + `BlessOverride` so Windows 11, Linux, and macOS appear side-by-side with native icons,
  3. **Watchdog & Rollback:** Keep a known-good `\EFI\OpenDarwin-Fallback` directory; before applying any new kext or `config.plist` update, set a one-shot UEFI/NVRAM boot counter that automatically reverts to `OpenDarwin-Fallback` if macOS does not clear the flag after reaching `WindowServer`.
- **Necessary Components:** Win32 `SeSystemEnvironmentPrivilege` UEFI NVRAM APIs, `crates/odb-bootmgr`.
- **Getting It Off the Ground:** Build the `odb-bootmgr` EFI backup/rollback layout and test it inside VM `210` on `pve`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Windows 11 & macOS fight over the motherboard RTC clock (Windows defaults to Local Time, macOS uses UTC), causing the clock to jump by 8 hours on reboot.
  - *Mitigation:* Automatically set `HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation\RealTimeIsUniversal = 1` on Windows during `odb-bootmgr` setup (and sync Bluetooth link keys across Windows/macOS so Bluetooth mice/keyboards stay paired across reboots!).

---

### Medium-Term Subplan `M4.2`: Turnkey Hypervisor & Virtual Machine Deployment (`Proxmox VE`, `QEMU`, `Hyper-V`)
**Objective:** Complete our Proxmox VM `210` proof-of-concept and turn that workflow into a 1-click VM exporter in `OpenDarwinBoot`.

#### Short-Term Goal `S4.2.1` — Complete Proxmox VM `210` (`macos-turing-dev`) Bring-Up & VFIO Passthrough (`M0.1`–`M0.4`) (Weeks 1–2 — Active Now)
- **How We Will Tackle It:**
  1. Let the active macOS Monterey installation on VM `210` finish writing to `Macintosh HD`,
  2. Copy `EFI` onto `Macintosh HD`'s internal ESP (`disk1s1`) so VM `210` boots directly from `virtio0` (`fast-lxc:vm-210-disk-1`) without needing `sata0`/`sata1`,
  3. Enable SSH (`Remote Login`) inside Monterey, install the Monterey `12.7.x` KDK, and take a clean ZFS snapshot (`qm snapshot 210 clean-monterey-kdk`),
  4. When ready to test hardware, run `/root/opendarwin-boot/pve-vfio-toggle.sh vfio --stop-gpu-lxc`, dump `tu116_1660ti.rom`, attach `hostpci0: 0000:01:00,pcie=1,x-vga=0`, and verify `pci10de,2182` & `pci10de,1aeb` in `ioreg -l`!
- **Necessary Components:** Already provisioned on `pve` (`VMID 210`).
- **Getting It Off the Ground:** Currently at 100% download / extracting on VM `210` (`About 37 minutes remaining`).
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* During the 2–3 installer reboots, OpenCore's boot picker must select `macOS Installer` and then `Macintosh HD` rather than `RECOVERY (dmg)`.
  - *Mitigation:* Because `RequestBootVarRouting = True` and `Timeout = 5` are configured in `config.plist`, OpenCore honors the installer's NVRAM `boot-next` variable; we can also monitor and drive the picker via QMP (`screendump` + `send-key`) until the desktop is reached.

#### Short-Term Goal `S4.2.2` — 1-Click VM Appliance Exporter (`odb-cli vm-export --proxmox / --qemu / --wsl2`) (Weeks 8–12)
- **How We Will Tackle It:** Package the exact QEMU/Proxmox synthesis pipeline we built for VM `210` into `crates/odb-vm` so any user can run `odb-cli vm-export --proxmox --host root@pve --vmid 210 --macos monterey` (or export a local QEMU/KVM launch bundle on Linux/Windows) and get a pre-configured macOS VM with zero manual command-line steps.
- **Necessary Components:** `crates/odb-synth` + `crates/odb-fetch` + `crates/odb-vm`.
- **Getting It Off the Ground:** Refactor `scripts/proxmox/provision-monterey-vm.sh` and `pve-vfio-toggle.sh` into templates inside `crates/odb-vm`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* Different Proxmox hosts use different storage pool names (`local-lvm` vs `fast-lxc` vs `local-zfs`) and CPU vendors (`GenuineIntel` vs `AuthenticAMD`).
  - *Mitigation:* Query `pvesm status` and `lscpu` automatically over SSH before generating the VM configuration.

---

### Medium-Term Subplan `M4.3`: Paravirtualized Display (`Looking Glass`) & High-Speed Host-Guest I/O
**Objective:** Give VM users near-bare-metal 120Hz GPU desktop performance in a window without needing a physical monitor or HDMI dummy plug attached to the passed-through GPU.

#### Short-Term Goal `S4.3.1` — macOS `Looking Glass` IVSHMEM Framebuffer Bridge & `VirtIO-FS` Driver (Weeks 14–20)
- **How We Will Tackle It:**
  1. Attach a QEMU `ivshmem-plain` shared-memory PCI device (`64 MB`) to VM `210`,
  2. Add an async Copy Engine (`0xc5b5`) task inside `NVDATuringFramebuffer` that DMAs each completed desktop frame (and hardware cursor position) into the `IVSHMEM` BAR2 ring buffer in Looking Glass (`KVMFR`) header format, allowing the standard open-source **Looking Glass Client** on `Ryan-i9` or Linux to stream the macOS desktop at 60–120 FPS with `<2 ms` latency!
- **Necessary Components:** Looking Glass `KVMFR` header spec (`common/KVMFR.h`), `NVDATuring.kext` Copy Engine (`M5`).
- **Getting It Off the Ground:** Implement CPU-copied BAR1 -> `IVSHMEM` KVMFR frame writer first (works as soon as `M4.1` BAR1 framebuffer is up!), then upgrade to DMA Copy Engine (`0xc5b5`) in `M5`.
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* macOS `WindowServer` suppresses VBlank updates if no physical monitor EDID is detected on the GPU's HDMI/DP ports.
  - *Mitigation:* Inject a virtual 1080p/1440p/4K 120Hz EDID block directly inside `NVDATuringFramebuffer::getDDCBlock` / `NVKMS` whenever `--virtual-display` boot-arg or `IORegistry` property is set!

---

### Medium-Term Subplan `M4.4`: Automated Hardware-in-the-Loop (HIL) CI/CD Farm
**Objective:** Prevent regressions across kexts, binary patches, and OpenCore synthesizers by testing every build automatically on real hardware/VMs.

#### Short-Term Goal `S4.4.1` — Forgejo CI + Proxmox Snapshot Verification Harness (Weeks 20–24)
- **How We Will Tackle It:** Create `.forgejo/workflows/ci.yml` that runs Rust/C++ builds and `ocvalidate` on `dev` LXC `196` and `mac-mini-m4`, and an optional hardware-in-the-loop job that reverts VM `210` on `pve` to `@clean-monterey-kdk`, SCPs the newly built `NVDATuring.kext` into the VM, loads it via `kmutil load`, captures 15 seconds of `/var/run/qemu-server/210.serial0` + `nvturing-ctl info`, and verifies zero kernel panics.
- **Necessary Components:** Forgejo runners (`ct196-host` and `m4-mac-mini` documented in [INFRASTRUCTURE.md](file:///c:/Users/you/Documents/Development/INFRASTRUCTURE.md)) + VM `210` snapshot.
- **Getting It Off the Ground:** Set up `.forgejo/workflows/ci.yml` for our Rust workspace (`odb-probe`, `odb-solver`, `odb-fetch`, `odb-synth`, `odb-macho`, `odb-kc`) on `Ryan-i9` right away so every push is tested!
- **Anticipated Hurdles & Mitigations:**
  - *Hurdle:* `mac-mini-m4` has ~16 GB free disk space.
  - *Mitigation:* Keep heavy reference corpora (`open-gpu-kernel-modules`, `WebDriver-387`, KDKs, Ghidra databases) on `Ryan-i9` and `dev`/`pve` (`/tank` has 25 TB free), and pass only lightweight headers/sources to `mac-mini-m4` when building macOS binaries.

---

## 7. Immediate Execution Queue on `Ryan-i9` (Starting Today)

While Proxmox VM `210` finishes writing macOS Monterey to `Macintosh HD`, we can immediately start building the core `OpenDarwinBoot` Rust workspace right here on `Ryan-i9`:

1. **Workspace Bootstrap (`Cargo.toml`):** Create the multi-crate Rust workspace on `Ryan-i9`:
   - `crates/odb-probe` — Native Windows/Linux hardware profiler (`CPUID`, `PCIe`, raw `ACPI` `DSDT`/`SSDT` dumper, `SMBIOS`, `EDID`)
   - `crates/odb-solver` — Compatibility & OpenCore/Driver quirk rule engine consuming `HardwareProfile.json` + [gpu-catalog.json](file:///c:/Users/you/Documents/Development/opendarwin-boot/drivers/gpu-catalog.json)
   - `crates/odb-fetch` — Zero-Mac Apple `osrecovery` + `swscan` downloader & chunklist/DMG verifier
   - `crates/odb-synth` — Programmatic ACPI AML SSDT generator + `config.plist` compiler + `ocvalidate` runner
   - `crates/odb-flash` — Rufus-inspired GPT + FAT32/HFS+ raw disk & VM `.img` writer
   - `crates/odb-macho` & `crates/odb-kc` — Mach-O binary relinker, vtable diffing & `.kc` kernel collection inspector
   - `crates/odb-cli` — Unified command-line interface tying all modules together
2. **Standalone `NVDATuring` VBIOS & Register Harness (`drivers/NVDATuring/tests/`):** Build the userland VBIOS BIT/DCB 4.1 parser and `os-interface-xnu` compile-check harness on `Ryan-i9` so `M2` and `M3` code is tested locally before deployment to VM `210`.
3. **Flexible CLI Tracker Upgrade ([scripts/track.py](file:///c:/Users/you/Documents/Development/opendarwin-boot/scripts/track.py)):** Upgrade `tasks.json` and `scripts/track.py` to track all 4 Pillars (`L1`–`L4`), 16 Medium-Term Subplans (`M1.1`–`M4.4`), and Short-Term Goals (`S*`), with dynamic timeline shifting (`track.py schedule`), task addition (`track.py add-task`), and hurdle logging (`track.py hurdle`).
