param(
    [ValidateSet("start", "stop", "status", "logs")]
    [string]$Action = "status",
    [int]$MemoryMB = 6144,
    [int]$Cores = 4,
    [int]$SshPort = 10022
)

$ErrorActionPreference = "Stop"
$vmDir = "/opt/opendarwin-vmapple/vms/macos27-goldengate"

switch ($Action) {
    "start" {
        $cmd = @"
set -euo pipefail
VM_DIR="$vmDir"
QEMU="/opt/opendarwin-vmapple/bin/qemu-system-aarch64"
AMBROSIA="/opt/opendarwin-vmapple/bin/ambrosia-0.1.3.bin"
ECID="`$(cat "`$VM_DIR/ecid")"
if pgrep -x qemu-system-aar >/dev/null 2>&1; then
  echo "[!] macOS 27.2.1 Golden Gate VM is already running (PID `$(pgrep -x qemu-system-aar))."
  exit 0
fi
rm -f "`$VM_DIR/serial.log"
systemctl reset-failed opendarwin-macos27.service >/dev/null 2>&1 || true
systemd-run --unit=opendarwin-macos27 --description="OpenDarwinBoot macOS 27.2.1 Golden Gate VM" \
  "`$QEMU" \
  -accel tcg,thread=multi \
  -M "vmapple,uuid=`$ECID" \
  -m "${MemoryMB}M" \
  -smp "$Cores" \
  -bios "`$AMBROSIA" \
  -drive "file=`$VM_DIR/aux.img.trimmed,if=pflash,format=raw" \
  -drive "file=`$VM_DIR/disk.img,if=pflash,format=raw" \
  -drive "file=`$VM_DIR/aux.img.trimmed,if=none,id=aux,format=raw" \
  -drive "file=`$VM_DIR/disk.img,if=none,id=root,format=raw" \
  -device vmapple-virtio-blk-pci,variant=aux,drive=aux \
  -device vmapple-virtio-blk-pci,variant=root,drive=root \
  -netdev "user,id=net0,ipv6=off,hostfwd=tcp:127.0.0.1:${SshPort}-:22" \
  -device virtio-net-pci,netdev=net0,romfile= \
  -device "loader,file=`$VM_DIR/config.cpio,addr=0x120000000,force-raw=on" \
  -display none \
  -serial "file:`$VM_DIR/serial.log"
sleep 5
ps -o pid,pcpu,pmem,etime,comm -C qemu-system-aarch64
echo "[✓] macOS 27.2.1 Golden Gate VM started persistently (ECID=`$ECID, SSH localhost:${SshPort})."
"@ -replace "`r`n", "`n"
        $cmd | wsl -d Ubuntu -u root -- bash -s
    }
    "stop" {
        wsl -d Ubuntu -u root -- bash -c "systemctl stop opendarwin-macos27.service >/dev/null 2>&1 || pkill -x qemu-system-aarch64 || true; echo '[✓] Stopped Golden Gate VM.'"
    }
    "logs" {
        wsl -d Ubuntu -u root -- bash -c "tail -n 60 $vmDir/serial.log 2>/dev/null | tr -cd '\11\12\40-\176' || echo '(no serial.log yet)'"
    }
    "status" {
        wsl -d Ubuntu -u root -- bash -c "echo '=== PROCESS ==='; ps -o pid,pcpu,pmem,etime,comm -C qemu-system-aarch64 2>/dev/null || echo '(stopped)'; echo '=== SERIAL TAIL ==='; tail -n 25 $vmDir/serial.log 2>/dev/null | tr -cd '\11\12\40-\176' || echo '(no serial.log)'"
    }
}
