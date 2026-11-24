# macOS 27 Golden Gate (`26B131`) Intel/AMD Bring-Up & VM Architecture

## 1. Live Binary Findings (`odb-vm` + `odb-kc`)
Using remote HTTP Range extraction (`odb-cli macos27-analyze`) against Apple's live `UniversalMac_27.2.1_26B131_Restore.ipsw` (`23.84 GiB`, `1,602` ZIP entries) and pure-Rust LZFSE `IM4P` unpacking (`odb-cli unpack-im4p`):

- **Kernel Binary:** `kernelcache.release.vma2` (`IM4P krnl`, `KernelManagement_host-514.40.8`)
  - Compressed LZFSE: `23,221,293 bytes` -> Unpacked Mach-O `MH_FILESET`: `81,674,240 bytes` (`81.67 MB`)
  - Architecture: `arm64` (`arm64e`), `ncmds: 227`, `has_chained_fixups: true`, `has_build_version: true`
  - Verified Banner: `Darwin Kernel Version 27.2.0: Wed Oct 14 23:44:09 PDT 2026; root:xnu-13432.41.4~25/RELEASE_ARM64_VMAPPLE`
  - Base Kernel Entry: `com.apple.kernel` at `0xfffffe0007008000`
- **VirtualMac DeviceTree:** `DeviceTree.vma2macosap.im4p` (`IM4P dtre`, `EmbeddedDeviceTrees-12661.41.1`)
  - Compressed LZFSE: `6,525 bytes` -> Unpacked raw DeviceTree: `61,212 bytes`
  - Hardware Nodes Observed: `ARM,gicv3`, `gic,vmapple1`, `arm,pl011`, `qemu,pvpanic-mmio`, `pcie,vmapple1`, `arm-io,vmapple1`, `vmapple2-io`, `paravirtualizedgraphics,gpu` (`APV_GFX`), `paravirtualizedgraphics,iosurface` (`APV_IOSFC`)

## 2. Two-Track Bring-Up Strategy on Intel/AMD (`Ryan-i9`)

### Track A — Emulated `arm64e` VirtualMac (`vmapple`) VM on Intel/AMD
1. **Host Virtualization (`odb-vm`):** `Ryan-i9` has WSL2 Ubuntu with nested `/dev/kvm` for hardware-accelerated `x86_64` macOS VMs (Monterey 12 through Tahoe 26) and supports `qemu-system-aarch64` (`-accel tcg,thread=multi -cpu max,pauth-impdef=on`) for macOS 27 ARM64 bring-up.
2. **Remaining Emulation Milestones:**
   - Port QEMU `vmapple` machine boot flow to TCG on Linux/WSL2 (`AVPBooter` stage shim populating Apple `boot_args` and `DeviceTree.vma2macosap.raw`).
   - Trap/emulate macOS 14–27 Pointer Authentication `hvc #0` hypercalls.
   - Bridge `paravirtualizedgraphics,gpu` (`APV_GFX`) / `APV_IOSFC` to VirtIO-GPU / host Vulkan.

### Track B — Native `x86_64` macOS 27 Reconstruction (Pillar L3)
1. **Baseline KPI Diff:** Diff macOS 26 Tahoe (`25G83`, last Intel `x86_64` release) against macOS 27 Golden Gate (`26B131`, `xnu-13432.41.4~25`) across all `MH_FILESET` kexts and Darwin OSS sources.
2. **Darwin OSS `x86_64` Rebuild:** Forward-port `xnu`, `dyld`, `Libsystem`, `IOGraphics`, and `IOPCIFamily` to `x86_64` with macOS 27 syscalls/Mach traps and `LC_BUILD_VERSION` (`minos=27.0`).
3. **Userspace Slice Continuity:** Support `arm64e` -> `x86_64` lifting or macOS 26 `x86_64` framework stub shims where Apple removed Intel slices.
