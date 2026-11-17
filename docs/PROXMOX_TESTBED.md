# Proxmox VE Testbed & VFIO Kernel Debugging Runbook (`pve`)

This runbook documents the exact steps to configure the Proxmox VE host (`pve` at `100.64.0.124`, AMD Ryzen 5 5500 + NVIDIA GeForce GTX 1660 Ti) for macOS kernel driver development and hardware MMIO tracing.

---

## 1. Proxmox Host IOMMU & Dynamic VFIO Setup (`pve`)

On `pve`, IOMMU (`AMD-Vi`) is active and IOMMU Group 9 cleanly isolates all 4 PCI functions of the GTX 1660 Ti (`0000:01:00.0`–`.3`). Because LXC `201` (`gpu`) uses the host `nvidia` driver for Frigate during normal homelab operation, we use `scripts/proxmox/pve-vfio-toggle.sh` to switch cleanly between host mode and VFIO passthrough mode without requiring permanent host blacklisting or losing LXC `201` when not testing:

```bash
# Check current GPU driver binding and LXC 201 status:
./scripts/proxmox/pve-vfio-toggle.sh status

# Switch GTX 1660 Ti to vfio-pci (stops LXC 201, unloads nvidia_*, binds 01:00.0-.3):
./scripts/proxmox/pve-vfio-toggle.sh vfio --stop-gpu-lxc

# Dump clean VBIOS ROM for QEMU romfile= passthrough:
./scripts/proxmox/pve-vfio-toggle.sh dump-vbios /tank/iso/tu116_1660ti.rom

# Restore GTX 1660 Ti to host nvidia driver & restart LXC 201:
./scripts/proxmox/pve-vfio-toggle.sh host --start-gpu-lxc
```

### Permanent VFIO Reference (Optional Dedicated Mode)

### 1.1 Enable AMD-Vi / IOMMU
On `pve` (`root@100.64.0.124`), inspect `/etc/default/grub` (or `/etc/kernel/cmdline` if using ZFS systemd-boot):

```bash
# In /etc/default/grub:
GRUB_CMDLINE_LINUX_DEFAULT="quiet amd_iommu=on iommu=pt video=efifb:off,vesafb:off"

update-grub
```

### 1.2 Ensure VFIO Modules Load at Boot
Add to `/etc/modules`:
```text
vfio
vfio_iommu_type1
vfio_pci
vfio_virqfd
```

### 1.3 Bind the GTX 1660 Ti (`10de:2182`) to `vfio-pci`
Find all PCI functions belonging to the GTX 1660 Ti:
```bash
lspci -nn | grep -i 10de
# Expected functions:
# XX:00.0 VGA compatible controller [0300]: NVIDIA Corporation TU116 [GeForce GTX 1660 Ti] [10de:2182] (rev a1)
# XX:00.1 Audio device [0403]: NVIDIA Corporation TU116 High Definition Audio Controller [10de:1aeb] (rev a1)
# XX:00.2 USB controller [0c03]: NVIDIA Corporation TU116 USB 3.1 Host Controller [10de:1aec] (rev a1)
# XX:00.3 Serial bus controller [0c80]: NVIDIA Corporation TU116 USB-C UCSI Controller [10de:1aed] (rev a1)
```

Create `/etc/modprobe.d/vfio-nvidia.conf`:
```text
blacklist nouveau
blacklist nvidia
blacklist nvidiafb
blacklist nvidia_drm
blacklist nvidia_modeset
options vfio-pci ids=10de:2182,10de:1aeb,10de:1aec,10de:1aed disable_vga=1
```
Run `update-initramfs -u -k all` and reboot `pve`.

---

## 2. macOS Monterey (`12.7.x`) VM Configuration (`/etc/pve/qemu-server/<VMID>.conf`)

Use `scripts/proxmox/provision-monterey-vm.sh` (targeting `VMID=210`, `fast-lxc` ZFS storage, and `/tank/iso/template/iso/`). macOS Monterey recovery payloads (`Monterey-Recovery.img`) are fetched directly from Apple's CDN using `OpenCorePkg/Utilities/macrecovery/macrecovery.py`—no existing Mac required.

To ensure we never lose console access when `NVDATuring.kext` reconfigures the 1660 Ti's display pipes or triggers a kernel panic, we use a **Dual-Display + Serial Socket** layout:
- **Primary Rescue Console (`vga: vmware`):** Accessible via Proxmox noVNC at all times.
- **Passed-through GPU (`hostpci0`):** GeForce GTX 1660 Ti (`x-vga=0` so it attaches as a secondary PCIe root port device initially, or `x-vga=1` when testing primary GOP boot).
- **Serial Console (`serial0: socket`):** Captures every XNU `kprintf` / `IOLog` line directly to a file/socket on `pve`.

### Reference `<VMID>.conf` for AMD Ryzen 5 5500 Host

```ini
agent: 1
args: -device isa-applesmc,osk="ourhardworkbythesewordsguardedpleasedontsteal(c)AppleComputerInc" -smbios type=2 -device usb-kbd,bus=ehci.0,port=2 -global nec-usb-xhci.msi=off -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off -cpu Cascadelake-Server,vendor=GenuineIntel,+invtsc,-pcid,-hle,-rtm,+avx2,+fma,+bmi1,+bmi2,+aes,+ssse3,+sse4.2,+popcnt,vmware-cpuid-freq=on
bios: ovmf
boot: order=virtio0;ide2
cores: 8
cpu: host
efidisk0: local-lvm:vm-105-disk-0,efitype=4m,pre-enrolled-keys=0,size=4M
hostpci0: 0000:01:00,pcie=1,x-vga=0
ide2: local:iso/OpenCore-v21.iso,cache=unsafe,size=150M
machine: q35
memory: 16384
meta: creation-qemu=8.1.5
name: macos-turing-dev
net0: virtio=BC:24:11:AA:BB:CC,bridge=vmbr0
numa: 0
ostype: other
scsihw: virtio-scsi-pci
serial0: socket
smbios1: uuid=7b34a620-8f41-4a75-9d88-1660218210de
sockets: 1
vga: vmware
virtio0: local-lvm:vm-105-disk-1,cache=unsafe,discard=on,iothread=1,size=128G
```

---

## 3. OpenCore & XNU Kernel Debugging Configuration

Inside the macOS VM's EFI partition (`EFI/OC/config.plist`), configure the following under `NVRAM -> Add -> 7C436110-AB2A-4BBB-A880-FE41995C9F82`:

| Key | Type | Value | Purpose |
| :--- | :--- | :--- | :--- |
| `boot-args` | String | `-v keepsyms=1 debug=0x14e serial=3 kext-dev-mode=1 amfi_get_out_of_my_way=1` | Verbose boot, panic symbolication, serial console output (`serial=3`), and unsigned kext loading |
| `csr-active-config` | Data | `EF0F0000` | Disables SIP including kext signing & filesystem protections |

### Reading Live Kernel Logs from Proxmox Host (`pve`)
From an SSH session on `pve`:
```bash
# Attach to the VM's serial console (COM1):
qm terminal <VMID>

# Or stream serial output to a timestamped log file during kext load:
socat UNIX-CONNECT:/var/run/qemu-server/<VMID>.serial0 - | tee -a /root/nvturing-kernel.log
```

---

## 4. Reference Linux VFIO VM for MMIO Trace Comparison

One of our strongest reverse-engineering techniques is **differential MMIO tracing**:
1. Create a lightweight Ubuntu/Debian VM on `pve` (`VMID 106`) sharing the same `hostpci0` (`10de:2182`) assignment (only one VM runs at a time).
2. Install NVIDIA's official Linux open kernel driver (`nvidia-open` 560.35.03) in VM 106.
3. Enable QEMU VFIO tracing when booting VM 106 to record the exact sequence of BAR0 register reads/writes during GSP boot and modesetting:
   ```bash
   # On pve, enable dynamic trace events on the running QEMU PID:
   virsh qemu-monitor-command <VMID> --hmp "trace-event vfio_region_read on"
   virsh qemu-monitor-command <VMID> --hmp "trace-event vfio_region_write on"
   ```
4. Compare the Linux `nvidia.ko` BAR0 trace directly against our macOS `NVDATuring.kext` BAR0 trace!
