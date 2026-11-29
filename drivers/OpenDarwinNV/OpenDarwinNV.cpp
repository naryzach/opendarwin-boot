#include "OpenDarwinNV.hpp"
#include <IOKit/IOLib.h>

#define super IOService
OSDefineMetaClassAndStructors(OpenDarwinNV, IOService)

const char *OpenDarwinNV::archName(NVArchFamily f) {
    switch (f) {
        case NVArchFamily::Turing:    return "Turing (TU10x/TU11x)";
        case NVArchFamily::Ampere:    return "Ampere (GA10x)";
        case NVArchFamily::Ada:       return "Ada Lovelace (AD10x)";
        case NVArchFamily::Blackwell: return "Blackwell (GB20x)";
        default:                      return "Unknown";
    }
}

IOService *OpenDarwinNV::probe(IOService *provider, SInt32 *score) {
    IOService *matched = super::probe(provider, score);
    if (!matched) {
        return nullptr;
    }

    auto *pci = OSDynamicCast(IOPCIDevice, provider);
    if (!pci) {
        return nullptr;
    }

    const UInt16 vid = pci->extendedConfigRead16(kIOPCIConfigVendorID);
    const UInt16 did = pci->extendedConfigRead16(kIOPCIConfigDeviceID);
    const UInt32 classCode = pci->extendedConfigRead32(kIOPCIConfigRevisionID) >> 8;

    IOLog("OpenDarwinNV::probe: PCI %04x:%04x class=0x%06x\n", vid, did, classCode);

    /* Match NVIDIA VGA/3D Display controllers only (class 0x03xxxx) */
    if (vid != 0x10de || ((classCode >> 16) & 0xff) != 0x03) {
        return nullptr;
    }

    if (score) {
        *score = 65000;
    }
    return this;
}

bool OpenDarwinNV::start(IOService *provider) {
    if (!super::start(provider)) {
        return false;
    }

    pciDevice_ = OSDynamicCast(IOPCIDevice, provider);
    if (!pciDevice_) {
        IOLog("OpenDarwinNV::start: provider is not IOPCIDevice\n");
        return false;
    }
    pciDevice_->retain();

    vendorId_ = pciDevice_->extendedConfigRead16(kIOPCIConfigVendorID);
    deviceId_ = pciDevice_->extendedConfigRead16(kIOPCIConfigDeviceID);
    const UInt16 subVen = pciDevice_->extendedConfigRead16(kIOPCIConfigSubSystemVendorID);
    const UInt16 subDev = pciDevice_->extendedConfigRead16(kIOPCIConfigSubSystemID);

    IOLog("OpenDarwinNV::start: bringing up NVIDIA PCI %04x:%04x (subsys %04x:%04x)\n",
          vendorId_, deviceId_, subVen, subDev);

    pciDevice_->setMemoryEnable(true);
    pciDevice_->setBusMasterEnable(true);

    if (!mapPciBars()) {
        IOLog("OpenDarwinNV::start: failed to map BAR0 MMIO\n");
        releasePciBars();
        return false;
    }

    if (!identifySilicon()) {
        IOLog("OpenDarwinNV::start: unrecognized NVIDIA silicon (BOOT_0=0x%08x BOOT_42=0x%08x)\n",
              pmcBoot0_, pmcBoot42_);
        releasePciBars();
        return false;
    }

    probeGspAndVramState();

    setProperty("NVVendorId", vendorId_, 16);
    setProperty("NVDeviceId", deviceId_, 16);
    setProperty("NVArchFamily", archName(arch_));
    setProperty("NVBoot0", pmcBoot0_, 32);
    setProperty("NVBoot42", pmcBoot42_, 32);
    setProperty("OpenDarwinNVStage", "M2.1-PCIe-GSP-Probe");

    registerService();
    IOLog("OpenDarwinNV::start: %s (%04x:%04x) registered cleanly — ready for M2.2 FWSEC/GSP-RM boot\n",
          archName(arch_), vendorId_, deviceId_);
    return true;
}

void OpenDarwinNV::stop(IOService *provider) {
    releasePciBars();
    super::stop(provider);
}

void OpenDarwinNV::free() {
    OSSafeReleaseNULL(pciDevice_);
    super::free();
}

bool OpenDarwinNV::mapPciBars() {
    /* BAR0 (0x10): 16 MB Non-Prefetchable MMIO Register Space */
    bar0Map_ = pciDevice_->mapDeviceMemoryWithRegister(kIOPCIConfigBaseAddress0, kIOMapInhibitCache);
    if (!bar0Map_) {
        IOLog("OpenDarwinNV: BAR0 map failed\n");
        return false;
    }
    bar0Virt_ = reinterpret_cast<volatile UInt8 *>(bar0Map_->getVirtualAddress());
    IOLog("OpenDarwinNV: BAR0 MMIO phys=0x%llx len=0x%llx\n",
          bar0Map_->getPhysicalAddress(),
          static_cast<unsigned long long>(bar0Map_->getLength()));

    /* BAR1 (0x14/0x18): 64-bit Prefetchable VRAM Aperture (may be 256MB or 16GB with ReBAR) */
    bar1Map_ = pciDevice_->mapDeviceMemoryWithRegister(kIOPCIConfigBaseAddress1, kIOMapWriteCombineCache);
    if (bar1Map_) {
        IOLog("OpenDarwinNV: BAR1 VRAM phys=0x%llx len=0x%llx\n",
              bar1Map_->getPhysicalAddress(),
              static_cast<unsigned long long>(bar1Map_->getLength()));
    } else {
        IOLog("OpenDarwinNV: note — BAR1 map skipped/unavailable (normal if ReBAR > 4GB without ResizeAppleGpuBars)\n");
    }

    /* BAR3 (0x1C/0x20): 64-bit Prefetchable RAMIN / Instance Memory */
    bar3Map_ = pciDevice_->mapDeviceMemoryWithRegister(kIOPCIConfigBaseAddress3, kIOMapWriteCombineCache);
    if (bar3Map_) {
        IOLog("OpenDarwinNV: BAR3 RAMIN phys=0x%llx len=0x%llx\n",
              bar3Map_->getPhysicalAddress(),
              static_cast<unsigned long long>(bar3Map_->getLength()));
    }

    return bar0Virt_ != nullptr;
}

void OpenDarwinNV::releasePciBars() {
    bar0Virt_ = nullptr;
    OSSafeReleaseNULL(bar3Map_);
    OSSafeReleaseNULL(bar1Map_);
    OSSafeReleaseNULL(bar0Map_);
}

bool OpenDarwinNV::identifySilicon() {
    pmcBoot0_  = readBar0(kNV_PMC_BOOT_0);
    pmcBoot42_ = readBar0(kNV_PMC_BOOT_42);

    if (pmcBoot0_ == 0xffffffffu && pmcBoot42_ == 0xffffffffu) {
        IOLog("OpenDarwinNV: BAR0 reads all-1s (GPU fallen off bus or disabled by BIOS/PCIe power)\n");
        return false;
    }

    /* On Ampere/Ada/Blackwell, architecture is in NV_PMC_BOOT_42[28:24], impl in [23:20] */
    const UInt32 boot42Arch = (pmcBoot42_ >> 24) & 0x1fu;
    const UInt32 boot42Impl = (pmcBoot42_ >> 20) & 0x0fu;
    const UInt32 boot0Arch  = (pmcBoot0_  >> 24) & 0x1fu;
    const UInt32 boot0Impl  = (pmcBoot0_  >> 20) & 0x0fu;

    UInt32 detectedArch = (boot42Arch != 0) ? boot42Arch : boot0Arch;
    UInt32 detectedImpl = (boot42Arch != 0) ? boot42Impl : boot0Impl;

    switch (detectedArch) {
        case 0x16: arch_ = NVArchFamily::Turing; break;
        case 0x17: arch_ = NVArchFamily::Ampere; break;
        case 0x19: arch_ = NVArchFamily::Ada; break;
        case 0x1b: arch_ = NVArchFamily::Blackwell; break;
        default:   arch_ = NVArchFamily::Unknown; break;
    }

    IOLog("OpenDarwinNV: BOOT_0=0x%08x BOOT_42=0x%08x -> arch=0x%02x impl=0x%x (%s)\n",
          pmcBoot0_, pmcBoot42_, detectedArch, detectedImpl, archName(arch_));
    return arch_ != NVArchFamily::Unknown;
}

void OpenDarwinNV::probeGspAndVramState() {
    const UInt32 localMemRange = readBar0(kNV_PFB_LOCAL_MEMORY_RANGE);
    const UInt32 wpr2Lo        = readBar0(kNV_PFB_PRI_MMU_WPR2_ADDR_LO);
    const UInt32 wpr2Hi        = readBar0(kNV_PFB_PRI_MMU_WPR2_ADDR_HI);
    const UInt32 gspHwCfg2     = readBar0(kNV_PGSP_FALCON_HWCFG2);
    const UInt32 gspRiscvCtl   = readBar0(kNV_PGSP_RISCV_CPUCTL);
    const UInt32 gspBrRet      = readBar0(kNV_PGSP_RISCV_BR_RETCODE);

    /* Compute approximate VRAM size from NV_PFB_PRI_MMU_LOCAL_MEMORY_RANGE (Ampere/Ada/Blackwell) */
    const UInt32 lowerMag   = (localMemRange >> 4) & 0x3fu;
    const UInt32 lowerScale = localMemRange & 0x0fu;
    const UInt64 vramBytes  = (static_cast<UInt64>(lowerMag) << (lowerScale + 20));

    IOLog("OpenDarwinNV: LOCAL_MEM_RANGE=0x%08x (~%llu MB VRAM)\n",
          localMemRange, static_cast<unsigned long long>(vramBytes / (1024ULL * 1024ULL)));
    IOLog("OpenDarwinNV: WPR2_LO=0x%08x WPR2_HI=0x%08x (WPR2 active=%s)\n",
          wpr2Lo, wpr2Hi, (wpr2Hi > wpr2Lo) ? "YES" : "NO");
    IOLog("OpenDarwinNV: GSP HWCFG2=0x%08x RISCV_CPUCTL=0x%08x BR_RETCODE=0x%08x\n",
          gspHwCfg2, gspRiscvCtl, gspBrRet);

    setProperty("NVVramMB", static_cast<UInt64>(vramBytes / (1024ULL * 1024ULL)), 64);
    setProperty("NVWpr2Lo", wpr2Lo, 32);
    setProperty("NVWpr2Hi", wpr2Hi, 32);
    setProperty("NVGspRiscvCpuctl", gspRiscvCtl, 32);
}

UInt32 OpenDarwinNV::readBar0(UInt32 offset) const {
    if (!bar0Virt_ || offset + 4 > bar0Map_->getLength()) {
        return 0xffffffffu;
    }
    return *reinterpret_cast<const volatile UInt32 *>(bar0Virt_ + offset);
}

void OpenDarwinNV::writeBar0(UInt32 offset, UInt32 value) const {
    if (!bar0Virt_ || offset + 4 > bar0Map_->getLength()) {
        return;
    }
    *reinterpret_cast<volatile UInt32 *>(bar0Virt_ + offset) = value;
}
