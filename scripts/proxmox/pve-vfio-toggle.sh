#!/usr/bin/env bash
set -euo pipefail

# ==============================================================================
# pve-vfio-toggle.sh
# Cleanly switches the GTX 1660 Ti (0000:01:00.0-.3) on Proxmox host `pve`
# between the host `nvidia` driver (used by LXC 201 'gpu' / Frigate) and
# `vfio-pci` (used by the macOS / Linux VFIO testbed VMs).
#
# Usage:
#   ./pve-vfio-toggle.sh status
#   ./pve-vfio-toggle.sh vfio [--stop-gpu-lxc]
#   ./pve-vfio-toggle.sh host [--start-gpu-lxc]
#   ./pve-vfio-toggle.sh dump-vbios [/tank/iso/tu116_1660ti.rom]
# ==============================================================================

GPU_BDF="0000:01:00"
GPU_FUNCS=("${GPU_BDF}.0" "${GPU_BDF}.1" "${GPU_BDF}.2" "${GPU_BDF}.3")
GPU_LXC_ID="${GPU_LXC_ID:-201}"

cmd="${1:-status}"
shift || true

show_status() {
    echo "=== LXC ${GPU_LXC_ID} (gpu) ==="
    pct status "${GPU_LXC_ID}" || true
    echo "=== PCI Device Bindings (${GPU_BDF}.*) ==="
    for dev in "${GPU_FUNCS[@]}"; do
        if [[ -e "/sys/bus/pci/devices/${dev}" ]]; then
            drv="(none)"
            if [[ -L "/sys/bus/pci/devices/${dev}/driver" ]]; then
                drv="$(basename "$(readlink -f "/sys/bus/pci/devices/${dev}/driver")")"
            fi
            id="$(cat "/sys/bus/pci/devices/${dev}/vendor" 2>/dev/null):$(cat "/sys/bus/pci/devices/${dev}/device" 2>/dev/null)"
            echo "  ${dev} [${id}] -> driver: ${drv}"
        fi
    done
}

unbind_device() {
    local dev="$1"
    if [[ -L "/sys/bus/pci/devices/${dev}/driver" ]]; then
        local drv
        drv="$(basename "$(readlink -f "/sys/bus/pci/devices/${dev}/driver")")"
        echo "  Unbinding ${dev} from ${drv}..."
        echo "${dev}" > "/sys/bus/pci/devices/${dev}/driver/unbind"
    fi
}

bind_vfio() {
    local dev="$1"
    echo "vfio-pci" > "/sys/bus/pci/devices/${dev}/driver_override"
    echo "${dev}" > /sys/bus/pci/drivers/vfio-pci/bind
}

switch_to_vfio() {
    local stop_lxc="false"
    if [[ "${1:-}" == "--stop-gpu-lxc" ]]; then
        stop_lxc="true"
    fi

    if pct status "${GPU_LXC_ID}" | grep -q "running"; then
        if [[ "${stop_lxc}" != "true" ]]; then
            echo "ERROR: LXC ${GPU_LXC_ID} ('gpu') is currently running." >&2
            echo "Re-run with: $0 vfio --stop-gpu-lxc" >&2
            exit 1
        fi
        echo "[*] Gracefully stopping GPU containers (frigate, immich-ml) inside LXC ${GPU_LXC_ID} (keeping mosquitto up)..."
        pct exec "${GPU_LXC_ID}" -- docker stop frigate immich-ml >/dev/null 2>&1 || true
        sleep 2
    fi

    echo "[*] Stopping nvidia-persistenced.service if active..."
    systemctl stop nvidia-persistenced.service >/dev/null 2>&1 || true
    sleep 1

    if command -v lsof >/dev/null 2>&1 && lsof /dev/nvidia* >/dev/null 2>&1; then
        echo "WARNING: Remaining /dev/nvidia* holders detected; stopping LXC ${GPU_LXC_ID} cleanly..."
        pct stop "${GPU_LXC_ID}"
        sleep 2
    fi

    echo "[*] Loading vfio-pci..."
    modprobe vfio
    modprobe vfio_iommu_type1
    modprobe vfio_pci

    for dev in "${GPU_FUNCS[@]}"; do
        if [[ -e "/sys/bus/pci/devices/${dev}" ]]; then
            unbind_device "${dev}"
        fi
    done

    echo "[*] Unloading host NVIDIA modules if idle..."
    for mod in nvidia_drm nvidia_modeset nvidia_uvm nvidia i2c_nvidia_gpu; do
        if lsmod | grep -q "^${mod} "; then
            rmmod "${mod}" || true
        fi
    done

    for dev in "${GPU_FUNCS[@]}"; do
        if [[ -e "/sys/bus/pci/devices/${dev}" ]]; then
            echo "  Binding ${dev} to vfio-pci..."
            bind_vfio "${dev}"
        fi
    done

    echo "[✓] GTX 1660 Ti is now bound to vfio-pci."
    show_status
}

switch_to_host() {
    local start_lxc="false"
    if [[ "${1:-}" == "--start-gpu-lxc" ]]; then
        start_lxc="true"
    fi

    for dev in "${GPU_FUNCS[@]}"; do
        if [[ -e "/sys/bus/pci/devices/${dev}" ]]; then
            unbind_device "${dev}"
            echo "" > "/sys/bus/pci/devices/${dev}/driver_override"
        fi
    done

    echo "[*] Loading host NVIDIA & PCI drivers..."
    modprobe nvidia
    modprobe nvidia_uvm
    modprobe nvidia_modeset
    modprobe nvidia_drm
    modprobe snd_hda_intel || true
    modprobe xhci_pci || true
    modprobe i2c_nvidia_gpu || true

    for dev in "${GPU_FUNCS[@]}"; do
        if [[ -e "/sys/bus/pci/devices/${dev}" && ! -L "/sys/bus/pci/devices/${dev}/driver" ]]; then
            echo "${dev}" > /sys/bus/pci/drivers_probe || true
        fi
    done

    echo "[*] Starting nvidia-persistenced.service..."
    systemctl start nvidia-persistenced.service >/dev/null 2>&1 || true

    if [[ "${start_lxc}" == "true" ]]; then
        if pct status "${GPU_LXC_ID}" | grep -q "running"; then
            echo "[*] Restarting GPU containers (frigate, immich-ml) inside LXC ${GPU_LXC_ID}..."
            pct exec "${GPU_LXC_ID}" -- docker start frigate immich-ml >/dev/null 2>&1 || true
        else
            echo "[*] Starting LXC ${GPU_LXC_ID}..."
            pct start "${GPU_LXC_ID}"
        fi
    fi

    echo "[✓] GTX 1660 Ti restored to host drivers."
    show_status
}

dump_vbios() {
    local out_rom="${1:-/tank/iso/tu116_1660ti.rom}"
    local rom_sysfs="/sys/bus/pci/devices/${GPU_BDF}.0/rom"
    if [[ ! -e "${rom_sysfs}" ]]; then
        echo "ERROR: ${rom_sysfs} not found." >&2
        exit 1
    fi
    echo "[*] Attempting PCI sysfs ROM read to ${out_rom}..."
    echo 1 > "${rom_sysfs}"
    if cat "${rom_sysfs}" > "${out_rom}"; then
        echo 0 > "${rom_sysfs}"
        local size
        size="$(stat -c%s "${out_rom}")"
        echo "[✓] Dumped ${size} bytes to ${out_rom}"
        python3 -c "
data = open('${out_rom}', 'rb').read(4)
print('Signature:', data[:2].hex(), '(expected 55aa)')
"
    else
        echo 0 > "${rom_sysfs}" || true
        echo "WARNING: Direct sysfs ROM read failed (card may be shadowed by host nvidia/EFI)." >&2
        echo "Switch to vfio-pci first or dump via nvflash / NV_PROM BAR0." >&2
        exit 1
    fi
}

case "${cmd}" in
    status) show_status ;;
    vfio) switch_to_vfio "${1:-}" ;;
    host) switch_to_host "${1:-}" ;;
    dump-vbios) dump_vbios "${1:-}" ;;
    *)
        echo "Usage: $0 {status|vfio [--stop-gpu-lxc]|host [--start-gpu-lxc]|dump-vbios [path]}" >&2
        exit 1
        ;;
esac
