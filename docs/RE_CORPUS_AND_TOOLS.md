# Reference Corpus & Reverse-Engineering Workflows

Because the full source trees (`open-gpu-kernel-modules`, `open-gpu-doc`, `mesa`, Apple `xnu` / `IOGraphics`, and extracted Web Driver binaries) require ~8–12 GB of disk space during builds and Ghidra indexing, we keep the git repository lightweight and fetch the reference corpus onto high-capacity build hosts (`dev` LXC on `pve`, `ryan-i9`, or a dedicated build disk) using `scripts/fetch_references.sh`.

---

## 1. Upstream Open-Source Reference Repositories

| Repository | URL | Target Branch / Tag | Purpose in `nv-turing-macos` |
| :--- | :--- | :--- | :--- |
| **`open-gpu-kernel-modules`** | `https://github.com/NVIDIA/open-gpu-kernel-modules.git` | `560.35.03` | Production C/C++ source for `NVRM` (`src/nvidia/`) and `NVKMS` (`src/nvidia-modeset/`) supporting `TU116` + GSP |
| **`open-gpu-doc`** | `https://github.com/NVIDIA/open-gpu-doc.git` | `master` | Hardware manuals for `turing/tu102`, VBIOS BIT/DCB 4.1 specifications, Falcon/RISC-V GSP boot docs |
| **`mesa` (NVK + NAK)** | `https://gitlab.freedesktop.org/mesa/mesa.git` | `main` (`src/nouveau/`) | Clean userspace Turing GPFIFO builder, `0xc597` 3D & `0xc5c0` compute headers, and `nak` SM_75 shader compiler |
| **`linux-firmware` (NVIDIA)** | `https://git.kernel.org/pub/scm/linux/kernel/git/firmware/linux-firmware.git` | `main` (`nvidia/tu116/`) | Signed GSP/SEC2/ACR microcode blobs (`gsp_tu116.bin`, `booter_load`, `acr_ucode_load`) |
| **`xnu` & `IOGraphics`** | `https://github.com/apple-oss-distributions/IOGraphics.git` | `main` | Apple `IOFramebuffer`, `IONDRVFramebuffer`, `IOGraphicsTypes.h` class definitions |

---

## 2. macOS Pascal Web Driver Reference (`387.10.10.10.40.140`)

NVIDIA's final macOS Web Driver package (`WebDriver-387.10.10.10.40.140.pkg` for macOS High Sierra 10.13.6) contains the XNU kernel extensions and userspace Metal/GL bundles for Pascal (`GP10x`).

### 2.1 Extracting the Web Driver Package on Linux or macOS
```bash
# Download & unpack inside references/webdriver-387/
curl -LO https://images.nvidia.com/mac/pkg/387/WebDriver-387.10.10.10.40.140.pkg
pkgutil --expand-full WebDriver-387.10.10.10.40.140.pkg references/webdriver-387/extracted
```

### 2.2 Key Binaries to Analyze
Located under `NVDAStartupWeb.pkg/Payload/System/Library/Extensions/`:
1. **`NVDAStartupWeb.kext`:**
   - Thin `IOService` probe kext (`NVDAStartupWeb::probe(IOService*, SInt32*)`) that inspects `PMC_BOOT_0` on `IOPCIDevice` and attaches the matching architecture HAL (`NVDAGP100HalWeb`).
2. **`NVDAResmanWeb.kext`:**
   - The compiled macOS build of `NVRM`!
   - Contains the exact XNU implementation of `os-interface.h` (`osAllocMem`, `osFreeMem`, `osAllocPages`, `osMapKernelSpace`, `osAcquireSpinLock`, `osSchedule`, etc.).
   - Extracting symbols via `nm -m NVDAResmanWeb | grep " _os"` gives a checklist of every XNU kernel primitive used by NVIDIA's own macOS team.
3. **`NVDA` (`IOFramebuffer` subclass inside `NVDAResmanWeb.kext`):**
   - Implements `IOFramebuffer` methods (`getApertureRange`, `setDisplayMode`, `setCursorImage`, `getPixelInformation`, `handleEvent`) on top of NVRM display APIs.
4. **`GeForceWeb.kext`:**
   - Implements `nvAccelerator` (subclass of `IOGraphicsAccelerator2`), `nvSharedUserClient`, `nvDevice`, and `nvChannel` (`IOAccelChannel2`).
5. **`GeForceMTLDriverWeb.bundle`:**
   - Userspace Metal driver (`MTLIGAccelDevice` / `NVMTLDevice`) that translates Metal command buffers into NVIDIA GPFIFO pushbuffers and submits them via `IOConnectCallMethod` to `GeForceWeb.kext`.

### 2.3 Dumping IOKit Vtables with `iometa` / `nm`
```bash
# List all OSMetaClass registrations and virtual tables in NVDAResmanWeb & GeForceWeb:
nm -m references/webdriver-387/extracted/**/NVDAResmanWeb | c++filt | grep "vtable for"
nm -m references/webdriver-387/extracted/**/GeForceWeb | c++filt | grep "vtable for"
```
