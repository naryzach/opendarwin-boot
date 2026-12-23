# macOS Gemini Handoff — `Ryan-i9` Bare-Metal Bring-Up & RTX 5070 Ti (`GB203`) Driver R&D

**Generated:** 2026-11-28 (from Windows host agent, repo tag `v0.4.3+`)  
**Repository:** `https://git.naryzach.com/user/opendarwin-boot` (Tailnet push: `http://<forgejo-tailnet-ip>:3000/user/opendarwin-boot.git`)

---

## 1. Exact Hardware Profile (`Ryan-i9`)

| Component | Exact Hardware | PCI / USB Location | Current macOS Status |
|---|---|---|---|
| **CPU** | Intel Core i9-9900K (8C/16T Coffee Lake) | Gen 9 (`0x3e30`) | **Working** (`XCPM` native, `VirtualSMC` + `SMCProcessor` + `SMCSuperIO`) |
| **Motherboard** | Gigabyte Z390 AORUS PRO WIFI (BIOS F13) | LPC `8086:a305`, PMC `8086:a324` | **Working** (`SSDT-PMC`, `SSDT-AWAC`, `SSDT-PLUG-DRTNIA`, `SSDT-EC-USBX-DESKTOP`) |
| **Primary macOS GPU** | Intel UHD Graphics 630 (iGPU, HDMI out) | `PciRoot(0x0)/Pci(0x2,0x0)` (`8086:3e98`) | **Working** (`Macmini8,1` SMBIOS, `07009B3E`, BusID `01/02/04` HDMI, Metal 3D active) |
| **Discrete GPU (Target)** | **NVIDIA GeForce RTX 5070 Ti (Blackwell GB203, 16 GB GDDR7)** | **`PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)`** (`10de:2c05`, subsys `1043:89f7`) | **Intentionally hidden** via `DeviceProperties` spoof + `-wegnoegpu` until Phase 3 below |
| **Wi-Fi** | Intel Wireless-AC 9560 160MHz | `8086:a370` | **Configured** via OS-matched `AirportItlwm.kext` (native macOS Wi-Fi) |
| **Bluetooth** | Intel Wireless Bluetooth (CNVi) | Root USB Port 14 (`HS14`, `8087:0aaa`) | **Configured** via `IntelBluetoothFirmware.kext` + `IntelBluetoothInjector.kext` (10.15/11) or `IntelBTPatcher` + `BlueToolFixup` (12+) |
| **Ethernet** | Intel Ethernet Connection (7) I219-V | `8086:15bc` | **Configured** via `IntelMausi.kext` (cable currently unplugged) |
| **USB Peripherals** | Z390 xHCI (`8086:a36d`) | Root Ports `4` (Webcam), `11` (Hub: mouse dongle `04d9:a088`, keyboard `0c45:7603`, HyperX `0951:170f`), `12` (RGB), `13` (Hub), `14` (BT) | **Configured** via `USBToolBox.kext` + auto-generated 15-port `UTBMap.kext` (`HS01–HS14` + `SS01`) + `ReleaseUsbOwnership=true` |
| **Onboard Audio** | Intel 300-Series HD Audio / Realtek ALC1220-VB | `8086:a348` (subsys `1458:a0c3`) | **Configured** via `AppleALC.kext` + `alcid=11` |
| **PCIe Sound Card** | ASUS Essence STX II (C-Media CMI8788) | `13f6:8788` | No macOS driver (use onboard ALC1220-VB or USB audio) |
| **macOS Drive** | **ADATA SU800NS38 (128 GB SATA)** | GPT P1 = 200 MB FAT32 ESP, P2 = APFS (`Macintosh M2` 10.15.6 + `Macintosh M2 - Data`) | **Active macOS boot disk** |
| **Windows Drive** | **WD_BLACK SN770 (2 TB NVMe)** | `15b7:5017` (`NVMeFix.kext` loaded) | **DO NOT MODIFY OR FORMAT THIS DRIVE!** |

### Safety Backups Already Verified on Windows
- Original **Clover EFI** backup (288 files, 12.93 MB): `%LOCALAPPDATA%\org.opendarwinboot.studio\workspace\backups\efi\efi-adata-su800ns38-1795580279`
- macOS **User Data** backup (2,663 files, 2.25 GB): `%LOCALAPPDATA%\org.opendarwinboot.studio\workspace\backups\macos\macos-user_data-adata-su800ns38-1795580296`

---

## 2. Phase A — First-Boot Diagnostic Checklist (Run Inside macOS)

Once logged into macOS (`Macintosh M2`), run these read-only checks first and report results:

```bash
# 1. Confirm OS, SMBIOS, OpenCore version, and loaded kexts
sw_vers
sysctl hw.model machdep.cpu.brand_string
nvram 4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102:opencore-version
kextstat | grep -iE "Lilu|VirtualSMC|WhateverGreen|AppleALC|Mausi|Itlwm|Bluetooth|USBToolBox|NVMe"

# 2. Confirm UHD 630 Metal acceleration + display resolution
system_profiler SPDisplaysDataType

# 3. Confirm USB mapped ports, mouse/keyboard/Bluetooth, and Wi-Fi
ioreg -p IOUSB -w0 -l | grep -E "USB Product Name|port\"|UsbConnector" | head -n 40
networksetup -listallhardwareports
ifconfig en0 en1

# 4. Confirm audio output devices (Realtek ALC1220-VB alcid=11)
system_profiler SPAudioDataType
```

### Installing OpenDarwinBoot Studio Inside macOS (for In-OS EFI Repair)
- Forgejo Releases (`v0.4.3+`) publishes a **Universal macOS `.dmg` (`arm64` + `x86_64`)** that runs natively on this Intel machine and uses `diskutil mount` / `diskutil unmount` to edit, back up, restore, and repair your OpenCore EFI directly from inside macOS!

---

## 3. Phase B — Recommended macOS Upgrade Path (Before Deep Driver Work)

Current OS is **macOS 10.15.6 Catalina** (limited modern Xcode/KDK tooling). Recommended upgrade order:
1. Verify all peripherals (USB, Wi-Fi, Bluetooth, Audio, UHD 630 Metal, Sleep) on **10.15.6** first.
2. Back up EFI again (`OpenDarwinBoot Studio` → **Mac Drives → Backup Bootloader**).
3. Upgrade to **macOS Sonoma 14** or **macOS Sequoia 15** (native `Macmini8,1` SMBIOS support — no SMBIOS change needed!):
   - Before starting the macOS installer, regenerate the OpenCore EFI for the target OS in OpenDarwinBoot Studio so **`AirportItlwm.kext`** (for Sonoma 14) or **`itlwm.kext`** (for Sequoia 15) and **`BlueToolFixup.kext` + `IntelBTPatcher.kext`** (replacing Catalina's `IntelBluetoothInjector.kext`) are staged cleanly.
   - `USBToolBox.kext` + `UTBMap.kext` require **zero changes** across 10.15 → 15 → 26!
4. Optional later step: **macOS 26 Tahoe** (final official Intel x86_64 macOS, tested in `crates/odb-x86port`).

---

## 4. Phase C — Bare-Metal RTX 5070 Ti (`GB203`, `10de:2c05`) Driver Bring-Up Plan

**Why this machine is ideal for NVIDIA Blackwell macOS driver R&D:**
Your **Intel UHD 630** drives the macOS desktop over motherboard HDMI, so you can un-hide the **RTX 5070 Ti** on PCIe and load/unload/debug our bare-metal kext without ever losing your screen!

### Step C1: Un-Hide the RTX 5070 Ti on PCIe (Keep UHD 630 as Primary Display!)
1. Mount the ESP (`diskutil list` → `sudo diskutil mount /dev/diskXs1`) and back up `EFI/OC/config.plist`.
2. In `EFI/OC/config.plist`:
   - Remove the **`PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)`** disable dictionary from `DeviceProperties → Add`.
   - Remove **`-wegnoegpu`** from `NVRAM → Add → 7C436110-... → boot-args`.
   - Keep **BIOS Initial Display Output = IGFX** and monitor plugged into motherboard HDMI!
3. Reboot into macOS and verify the RTX 5070 Ti appears in `ioreg`:
   ```bash
   ioreg -r -c IOPCIDevice -l | grep -B2 -A20 "052c0000"
   ```
   *(Little-endian `0x2c05` appears as `<052c0000>` in `ioreg`!)*

### Step C2: Build & Load `drivers/OpenDarwinNV/` (M2.1 Silicon & GSP-RM Probe)
The unified Turing/Ampere/Ada/**Blackwell `GB203`** XNU bring-up kext is already prepared in this repo at **`drivers/OpenDarwinNV/`**:
- Maps `BAR0` (16 MB MMIO), `BAR1` (VRAM aperture), and `BAR3` (RAMIN)
- Reads **`NV_PMC_BOOT_42` (`0x000a00`)** to identify Blackwell `GB203` (`arch=0x1b`)
- Reads **`NV_PFB_PRI_MMU_LOCAL_MEMORY_RANGE` (`0x100ce0`)** (verifies 16 GB GDDR7 VRAM)
- Probes **`WPR2_LO / WPR2_HI`** (`0x1fa824/0x1fa828`) and **GSP RISC-V (`NV_PGSP_RISCV_CPUCTL` `0x111388`, `BR_RETCODE` `0x11165c`)**

```bash
cd opendarwin-boot/drivers/OpenDarwinNV
make KDK=/Library/Developer/KDKs/KDK_<matching>.kdk
make load
log show --last 2m --predicate 'eventMessage CONTAINS "OpenDarwinNV"'
```

### Step C3: Next Engineering Milestones for `OpenDarwinNV.kext` (After M2.1 Passes)
1. **M2.2 — GSP-RM Firmware Boot (`fmc-gb20x` + `gsp_gb20x.bin`):**
   - Port the clean MIT-licensed Blackwell FMC + GSP-RM bootstrap and RPC queue (`libos` / `NV_PGSP_QUEUE_HEAD/TAIL`) from `NVIDIA/open-gpu-kernel-modules` (kernel-agnostic core in `src/nvidia/src/kernel/gpu/gsp/`).
   - Establish live RPC communication (`NV_VGPU_MSG_FUNCTION_GSP_INIT_DONE`) between XNU and the RTX 5070 Ti's RISC-V GSP processor.
2. **M2.3 — Display Engine (`0xca7d` Blackwell Display) + `IOFramebuffer`:**
   - Query DCB/DisplayPort/HDMI connectors via GSP-RM RPC, bring up a linear VRAM scanout mode on `BAR1`, and expose a macOS `IOFramebuffer` so DisplayPort/HDMI plugged directly into the RTX 5070 Ti drives macOS natively.
3. **M2.4 — Command Submission & Open Metal/Vulkan Userspace:**
   - Wire `IOAcceleratorFamily2` / `AGX`-style user client + Vulkan/MoltenVK or Mesa NAK (`SM_120`) shader translation for hardware-accelerated 3D/Metal on bare metal.
4. **EFI Auto-Injection Integration:**
   - Once `OpenDarwinNV.kext` reaches M2.3+ display stability, flip `odb-solver` / `odb-synth` to bundle `OpenDarwinNV.kext` + `gsp_gb20x.bin` directly into `EFI/OC/Kexts/` before first boot and automatically omit the dGPU disable spoof!

---

## 5. Key Files in This Repo
- **Hardware Prober (Windows + macOS + Linux):** `crates/odb-probe/src/lib.rs`
- **Generalized EFI/Driver/USB Solver:** `crates/odb-solver/src/lib.rs`
- **Real Kext/SSDT/UTBMap Synthesizer:** `crates/odb-synth/src/lib.rs`
- **APFS Explorer, ESP Manager & Backups:** `crates/odb-flash/src/{apfs.rs,efi_manager.rs,backup.rs}`
- **Unified NVIDIA Blackwell/Turing Kext:** `drivers/OpenDarwinNV/`
- **macOS 27 → x86_64 Forward-Port Kit:** `crates/odb-x86port/` & `drivers/xnu-27-x86/`
