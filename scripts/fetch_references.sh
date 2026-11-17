#!/usr/bin/env bash
set -euo pipefail

# ==============================================================================
# fetch_references.sh
# Shallow-clones the upstream reference corpus required for opendarwin-boot into
# ./references/ (git-ignored). Run this on a workstation/server with >=12 GB free.
# ==============================================================================

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REF_DIR="${ROOT_DIR}/references"

mkdir -p "${REF_DIR}"
echo "[*] Fetching reference corpus into ${REF_DIR} ..."

# 1. NVIDIA open-gpu-kernel-modules (Turing+ NVRM & NVKMS source)
if [ ! -d "${REF_DIR}/open-gpu-kernel-modules" ]; then
    echo "[+] Cloning NVIDIA/open-gpu-kernel-modules (tag 560.35.03)..."
    git clone --depth 1 --branch 560.35.03 \
        https://github.com/NVIDIA/open-gpu-kernel-modules.git \
        "${REF_DIR}/open-gpu-kernel-modules"
else
    echo "[=] open-gpu-kernel-modules already present."
fi

# 2. NVIDIA open-gpu-doc (Turing register specs, VBIOS BIT/DCB, Falcon/GSP)
if [ ! -d "${REF_DIR}/open-gpu-doc" ]; then
    echo "[+] Cloning NVIDIA/open-gpu-doc..."
    git clone --depth 1 \
        https://github.com/NVIDIA/open-gpu-doc.git \
        "${REF_DIR}/open-gpu-doc"
else
    echo "[=] open-gpu-doc already present."
fi

# 3. Apple IOGraphics (IOFramebuffer / IONDRVFramebuffer headers)
if [ ! -d "${REF_DIR}/IOGraphics" ]; then
    echo "[+] Cloning apple-oss-distributions/IOGraphics..."
    git clone --depth 1 \
        https://github.com/apple-oss-distributions/IOGraphics.git \
        "${REF_DIR}/IOGraphics"
else
    echo "[=] IOGraphics already present."
fi

# 4. Apple IOPCIFamily (IOPCIDevice headers)
if [ ! -d "${REF_DIR}/IOPCIFamily" ]; then
    echo "[+] Cloning apple-oss-distributions/IOPCIFamily..."
    git clone --depth 1 \
        https://github.com/apple-oss-distributions/IOPCIFamily.git \
        "${REF_DIR}/IOPCIFamily"
else
    echo "[=] IOPCIFamily already present."
fi

# 5. Mesa Nouveau/NVK sparse checkout (Turing class headers, NVK, NAK compiler)
if [ ! -d "${REF_DIR}/mesa-nouveau" ]; then
    echo "[+] Fetching Mesa src/nouveau (sparse checkout)..."
    git clone --depth 1 --filter=blob:none --sparse \
        https://gitlab.freedesktop.org/mesa/mesa.git \
        "${REF_DIR}/mesa-nouveau"
    (
        cd "${REF_DIR}/mesa-nouveau"
        git sparse-checkout set src/nouveau
    )
else
    echo "[=] mesa-nouveau already present."
fi

# 6. Acidanthera OpenCorePkg (macrecovery.py, ocvalidate, EFI bootloader reference)
if [ ! -d "${REF_DIR}/OpenCorePkg" ]; then
    echo "[+] Cloning acidanthera/OpenCorePkg..."
    git clone --depth 1 \
        https://github.com/acidanthera/OpenCorePkg.git \
        "${REF_DIR}/OpenCorePkg"
else
    echo "[=] OpenCorePkg already present."
fi

# 7. NVIDIA macOS High Sierra Web Driver 387.10.10.10.40.140 (XNU IOKit ABI reference)
WEBDRV_PKG="${REF_DIR}/WebDriver-387.10.10.10.40.140.pkg"
if [ ! -f "${WEBDRV_PKG}" ]; then
    echo "[+] Downloading NVIDIA WebDriver-387.10.10.10.40.140.pkg..."
    curl -fL -o "${WEBDRV_PKG}" \
        "https://images.nvidia.com/mac/pkg/387/WebDriver-387.10.10.10.40.140.pkg" || \
        echo "[!] WebDriver download failed — check mirror/URL manually."
else
    echo "[=] WebDriver-387.10.10.10.40.140.pkg already present."
fi

echo "[✓] Reference corpus ready in ${REF_DIR}"
