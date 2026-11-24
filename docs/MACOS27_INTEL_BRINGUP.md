# macOS 27 Golden Gate (`26B131`) Intel/AMD Bring-Up & VM Architecture

## 1. Live Binary & Kernel Diff Findings (`odb-vm` + `odb-kc`)
Using remote HTTP Range extraction (`odb-cli macos27-analyze`) and pure-Rust LZFSE `IM4P` unpacking (`odb-cli unpack-im4p`):

| Metric | `macOS 26.6.2 Tahoe` (`25G83`, Last Intel Baseline) | `macOS 27.2.1 Golden Gate` (`26B131`, ARM64e Only) |
| :--- | :--- | :--- |
| **IPSW** | `UniversalMac_26.6.2_25G83_Restore.ipsw` | `UniversalMac_27.2.1_26B131_Restore.ipsw` (`23.84 GiB`, `1,602` entries) |
| **IM4P Container** | `KernelManagement_host-487.100.11` (`22.35 MB` LZFSE) | `KernelManagement_host-514.40.8` (`23.22 MB` LZFSE) |
| **Unpacked `MH_FILESET`** | `78,413,824 bytes` (`78.41 MB`), `219` fileset entries | `81,674,240 bytes` (`81.67 MB`), `216` fileset entries |
| **XNU Kernel Banner** | `Darwin Kernel Version 25.6.0: root:xnu-12377.161.14~5/RELEASE_ARM64_VMAPPLE` | `Darwin Kernel Version 27.2.0: root:xnu-13432.41.4~25/RELEASE_ARM64_VMAPPLE` |
| **Entry PC (`LC_UNIXTHREAD`)** | `arm64e` | `0xfffffe0009ed0480` (`com.apple.kernel` at `0xfffffe0007008000`, `LC_BUILD_VERSION` `minos=27.2.0`) |

### `MH_FILESET` Kext Delta (`macOS 26.6.2` -> `macOS 27.2.1`)
- **Common Kexts:** **`213` of `216` (98.6% structural continuity!)**
- **Added in `macOS 27.2.1` (`+3`):**
  - `com.apple.driver.AFKHIDTBDevice`
  - `com.apple.driver.AppleFirmwareKit`
  - `com.apple.security.Image4`
- **Removed from Kernel Collection in `macOS 27.2.1` (`-6`, retired or migrated to userspace FSKit):**
  - `com.apple.filesystems.afpfs`
  - `com.apple.filesystems.exfat`
  - `com.apple.filesystems.hfs.encodings.kext`
  - `com.apple.filesystems.msdosfs`
  - `com.apple.nke.asp_tcp`
  - `com.apple.security.SecureRemotePassword`

### `VirtualMac2,1` (`VMA2MACOSAP`) DeviceTree MMIO Map (`DeviceTree.vma2macosap.raw`, `61,212 bytes`)
- `gic` (`gic,vmapple1`, `ARM,gicv3`): `0x0+0x10000`, `0x10000+0x400000`, `0xfff0000+0x10000`
- `uart0` (`arm,pl011`): `0x10010000+0x10000`
- `pl031-rtc`: `0x10050000+0x1000`, `pl061-buttons`: `0x10060000+0x1000`, `pvpanic` (`qemu,pvpanic-mmio`): `0x10070000+0x10000`
- `gfx` (`paravirtualizedgraphics,gpu` / `APV_GFX`): `0x20200000+0x10000`, `iosurface-mapper` (`APV_IOSFC`): `0x20210000+0x10000`
- `aes` (`aes,s8000`): `0x20220000+0x4000`, `0x20230000+0x4000`
- `avp-rtc`: `0x20240000+0x1000`, `avp-ctrr`: `0x20260000+0x10000`, `avp-sealed-registers`: `0x20270000+0x10000`
- `pcie` (`pcie,vmapple1`): `0x30000000+0x10000000`
- `cpu0` (`ARM,v8`): `timebase-frequency = 0x16e3600` (`24 MHz`)

## 2. Two-Track Bring-Up Architecture on Intel/AMD (`Ryan-i9`)

### Track A — Running `macOS 27.2.1 Golden Gate` VM on Intel `x86_64` (WSL2 `vmapple` TCG + `Ambrosia 0.1.3`)
Installed into `/opt/opendarwin-vmapple/` on `Ryan-i9` WSL2 Ubuntu:
1. **`qemu-system-aarch64` (`QEMU 11.1.90`, `steelbrain/qemu-reims-vgpu`)**: Built with `vmapple` machine + multi-threaded TCG (`-accel tcg,thread=multi`), 24 MHz ARM generic timer, SME disabled on `max` CPU, `avp-rtc` MMIO, DMA config doorbell, and secondary CPU PAC key sync.
2. **`Ambrosia 0.1.3` (`ambrosia-0.1.3.bin`, SHA-256 verified)**: Open-source arm64 boot firmware replacing Apple's `AVPBooter`/`iBoot`, patching PAC `hvc #0` hypercalls, injecting LocalPolicy anchor overrides (`config.cpio`), and booting macOS 27 with SIP enabled.
3. **`reims-restore`**: Zero-Mac IPSW-to-disk restorer writing GPT + 3 APFS containers (`iBootSystemContainer`, `Container`, `RecoveryOSContainer`), requesting Apple TSS tickets, executing EACS first boot, and sealing the bootable Data volume via `reims-restore finish-eacs`.
4. **Graphics Note (WSL2 vs Native Linux/Windows):** Running full accelerated WindowServer (`reims-vgpu` Vulkan Metal-to-Vulkan) on Linux requires `/dev/udmabuf` and Linux `>= 6.13` with host Vulkan DMA-BUF; WSL2's `6.6.87` kernel lacks `/dev/udmabuf`, so inside WSL2 macOS 27 runs headless with live UART serial console + SSH (`localhost:10022`). Full GUI Metal acceleration requires native Linux `>= 6.13` or extending `reims-vgpu` Windows WHPX/Section-RAM support to `aarch64-softmmu`.

### Track B — Native `x86_64` macOS 27 Reconstruction (Pillar L3)
1. **Darwin OSS `x86_64` Forward-Port:** With 98.6% `MH_FILESET` kext continuity between `xnu-12377` (`macOS 26.6.2`) and `xnu-13432` (`macOS 27.2.1`), forward-port `xnu`, `dyld`, `Libsystem`, `IOGraphics`, and `IOPCIFamily` to `x86_64` with macOS 27 syscalls/Mach traps and `LC_BUILD_VERSION` (`minos=27.0`).
2. **Userspace Slice Continuity:** Pair the `x86_64` XNU kernel with `arm64e` -> `x86_64` binary lifting or `macOS 26` `x86_64` framework slice shims where Apple removed Intel slices.
