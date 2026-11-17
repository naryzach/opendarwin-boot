#!/usr/bin/env bash
set -euo pipefail

# ==============================================================================
# provision-monterey-vm.sh
# Proxmox VE provisioning helper for macOS Monterey (12.7.x) testbed VM
# (`macos-turing-dev`) with dual-display (vmware VGA + VFIO GTX 1660 Ti),
# serial console debugging, and zero-Mac macrecovery acquisition.
# ==============================================================================

VMID="${VMID:-210}"
VM_NAME="${VM_NAME:-macos-turing-dev}"
STORAGE="${STORAGE:-fast-lxc}"
ISO_DIR="${ISO_DIR:-/tank/iso/template/iso}"
DISK_SIZE="${DISK_SIZE:-128G}"
MEMORY_MB="${MEMORY_MB:-16384}"
CORES="${CORES:-8}"
BRIDGE="${BRIDGE:-vmbr0}"
GPU_PCI="${GPU_PCI:-0000:01:00}"

OPENCORE_IMG="${OPENCORE_IMG:-${ISO_DIR}/OpenCore-Monterey.img}"
RECOVERY_IMG="${RECOVERY_IMG:-${ISO_DIR}/Monterey-Recovery.img}"

echo "[*] Checking prerequisites in ${ISO_DIR}..."
if [[ ! -f "${OPENCORE_IMG}" ]]; then
    echo "Missing ${OPENCORE_IMG}. Build or upload OpenCore EFI image first." >&2
    exit 1
fi
if [[ ! -f "${RECOVERY_IMG}" ]]; then
    echo "Missing ${RECOVERY_IMG}. Run macrecovery.py (Mac-E43C1C25D4880AD6 / 00000000000000000) for Monterey." >&2
    exit 1
fi

if qm status "${VMID}" >/dev/null 2>&1; then
    echo "VM ${VMID} already exists. Refusing to overwrite." >&2
    exit 1
fi

echo "[*] Creating VM ${VMID} (${VM_NAME}) on ${STORAGE}..."
qm create "${VMID}" \
    --name "${VM_NAME}" \
    --machine q35 \
    --bios ovmf \
    --ostype other \
    --cpu host \
    --sockets 1 \
    --cores "${CORES}" \
    --memory "${MEMORY_MB}" \
    --balloon 0 \
    --scsihw virtio-scsi-single \
    --net0 "virtio,bridge=${BRIDGE}" \
    --vga vmware \
    --serial0 socket \
    --agent 1

qm set "${VMID}" --efidisk0 "${STORAGE}:1,efitype=4m,pre-enrolled-keys=0"
qm set "${VMID}" --virtio0 "${STORAGE}:128,cache=unsafe,discard=on,iothread=1"

# Import OpenCore EFI & macOS Monterey Recovery (fetched via macrecovery, no Mac required)
qm importdisk "${VMID}" "${OPENCORE_IMG}" "${STORAGE}"
qm importdisk "${VMID}" "${RECOVERY_IMG}" "${STORAGE}"
qm set "${VMID}" --sata0 "${STORAGE}:vm-${VMID}-disk-2,cache=unsafe,ssd=1"
qm set "${VMID}" --sata1 "${STORAGE}:vm-${VMID}-disk-3,cache=unsafe,ssd=1"
qm set "${VMID}" --boot "order=sata0;virtio0"

qm set "${VMID}" --args '-device isa-applesmc,osk="ourhardworkbythesewordsguardedpleasedontsteal(c)AppleComputerInc" -smbios type=2 -device usb-kbd,bus=ehci.0,port=2 -global nec-usb-xhci.msi=off -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off -cpu Cascadelake-Server,vendor=GenuineIntel,+invtsc,-pcid,-hle,-rtm,+avx2,+fma,+bmi1,+bmi2,+aes,+ssse3,+sse4.2,+popcnt,vmware-cpuid-freq=on'

echo "[*] VM ${VMID} created without hostpci0 attached yet (safe to install Monterey over noVNC)."
echo "[*] Once Monterey is installed & pve-vfio-toggle.sh vfio --stop-gpu-lxc has been run, attach GPU with:"
echo "    qm set ${VMID} --hostpci0 ${GPU_PCI},pcie=1,x-vga=0"
