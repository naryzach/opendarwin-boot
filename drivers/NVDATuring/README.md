# `NVDATuringStartup.kext` (`M2.1` Skeleton)

Minimal XNU `IOService` kernel extension matching the NVIDIA GeForce GTX 1660 Ti (`10de:2182` / `TU116`), enabling PCIe memory space & bus mastering, mapping `BAR0`/`BAR1`/`BAR3`, and verifying `NV_PMC_BOOT_0` (`0x168000a1`).

## Build (macOS with Monterey KDK)

```bash
make KDK=/Library/Developer/KDKs/KDK_12.7.6_21H1320.kdk
sudo kmutil load -p NVDATuringStartup.kext
```
