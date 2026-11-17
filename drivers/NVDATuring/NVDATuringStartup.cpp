#include "NVDATuringStartup.hpp"
#include <IOKit/IOLib.h>

#define super IOService
OSDefineMetaClassAndStructors(NVDATuringStartup, IOService)

IOService *NVDATuringStartup::probe(IOService *provider, SInt32 *score) {
    IOService *matched = super::probe(provider, score);
    if (!matched) {
        return nullptr;
    }

    auto *pci = OSDynamicCast(IOPCIDevice, provider);
    if (!pci) {
        return nullptr;
    }

    const UInt16 vendorId = pci->extendedConfigRead16(kIOPCIConfigVendorID);
    const UInt16 deviceId = pci->extendedConfigRead16(kIOPCIConfigDeviceID);
    IOLog("NVDATuringStartup::probe: candidate PCI %04x:%04x\n", vendorId, deviceId);

    if (vendorId != 0x10de || deviceId != 0x2182) {
        return nullptr;
    }

    if (score) {
        *score = 60000;
    }
    return this;
}

bool NVDATuringStartup::start(IOService *provider) {
    if (!super::start(provider)) {
        return false;
    }

    pciDevice_ = OSDynamicCast(IOPCIDevice, provider);
    if (!pciDevice_) {
        IOLog("NVDATuringStartup::start: provider is not IOPCIDevice\n");
        return false;
    }
    pciDevice_->retain();

    /* Enable PCIe Memory Space and Bus Mastering before touching MMIO */
    pciDevice_->setMemoryEnable(true);
    pciDevice_->setBusMasterEnable(true);

    if (!mapPciBars()) {
        IOLog("NVDATuringStartup::start: failed to map PCIe BARs\n");
        releasePciBars();
        return false;
    }

    if (!verifyTuringSilicon()) {
        IOLog("NVDATuringStartup::start: unsupported silicon PMC_BOOT_0=0x%08x\n", pmcBoot0_);
        releasePciBars();
        return false;
    }

    setProperty("NVChipBoot0", pmcBoot0_, 32);
    setProperty("NVArch", "TU116");
    registerService();
    IOLog("NVDATuringStartup::start: TU116 bring-up skeleton ready (PMC_BOOT_0=0x%08x)\n", pmcBoot0_);
    return true;
}

void NVDATuringStartup::stop(IOService *provider) {
    releasePciBars();
    super::stop(provider);
}

void NVDATuringStartup::free() {
    OSSafeReleaseNULL(pciDevice_);
    super::free();
}

bool NVDATuringStartup::mapPciBars() {
    /* BAR0 (0x10): 16 MB Non-Prefetchable MMIO */
    bar0Map_ = pciDevice_->mapDeviceMemoryWithRegister(kIOPCIConfigBaseAddress0, kIOMapInhibitCache);
    if (!bar0Map_) {
        IOLog("NVDATuringStartup: BAR0 map failed\n");
        return false;
    }
    bar0Virt_ = reinterpret_cast<volatile UInt8 *>(bar0Map_->getVirtualAddress());
    IOLog("NVDATuringStartup: BAR0 mapped phys=0x%llx len=0x%llx\n",
          bar0Map_->getPhysicalAddress(),
          static_cast<unsigned long long>(bar0Map_->getLength()));

    /* BAR1 (0x14/0x18): 64-bit Prefetchable VRAM aperture */
    bar1Map_ = pciDevice_->mapDeviceMemoryWithRegister(kIOPCIConfigBaseAddress1, kIOMapWriteCombineCache);
    if (bar1Map_) {
        IOLog("NVDATuringStartup: BAR1 VRAM mapped phys=0x%llx len=0x%llx\n",
              bar1Map_->getPhysicalAddress(),
              static_cast<unsigned long long>(bar1Map_->getLength()));
    } else {
        IOLog("NVDATuringStartup: warning — BAR1 map unavailable (check Resizable BAR / 64-bit decode)\n");
    }

    /* BAR3 (0x1C/0x20): 64-bit Prefetchable RAMIN instance memory */
    bar3Map_ = pciDevice_->mapDeviceMemoryWithRegister(kIOPCIConfigBaseAddress3, kIOMapWriteCombineCache);
    if (bar3Map_) {
        IOLog("NVDATuringStartup: BAR3 RAMIN mapped phys=0x%llx len=0x%llx\n",
              bar3Map_->getPhysicalAddress(),
              static_cast<unsigned long long>(bar3Map_->getLength()));
    }

    return bar0Virt_ != nullptr;
}

void NVDATuringStartup::releasePciBars() {
    bar0Virt_ = nullptr;
    OSSafeReleaseNULL(bar3Map_);
    OSSafeReleaseNULL(bar1Map_);
    OSSafeReleaseNULL(bar0Map_);
}

bool NVDATuringStartup::verifyTuringSilicon() {
    pmcBoot0_ = readBar0(kNV_PMC_BOOT_0);
    const UInt32 arch = (pmcBoot0_ >> 20) & 0x1ff;
    const UInt32 pmcEnable = readBar0(kNV_PMC_ENABLE);
    const UInt32 straps = readBar0(kNV_PEXTDEV_BOOT_0);

    IOLog("NVDATuringStartup: NV_PMC_BOOT_0=0x%08x (arch=0x%03x) NV_PMC_ENABLE=0x%08x STRAPS=0x%08x\n",
          pmcBoot0_, arch, pmcEnable, straps);

    return arch == kTU116_CHIP_ARCH;
}

UInt32 NVDATuringStartup::readBar0(UInt32 offset) const {
    if (!bar0Virt_ || offset >= bar0Map_->getLength()) {
        return 0xffffffffu;
    }
    return *reinterpret_cast<const volatile UInt32 *>(bar0Virt_ + offset);
}

void NVDATuringStartup::writeBar0(UInt32 offset, UInt32 value) const {
    if (!bar0Virt_ || offset >= bar0Map_->getLength()) {
        return;
    }
    *reinterpret_cast<volatile UInt32 *>(bar0Virt_ + offset) = value;
}
