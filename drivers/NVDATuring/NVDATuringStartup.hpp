#ifndef NVDA_TURING_STARTUP_HPP
#define NVDA_TURING_STARTUP_HPP

#include <IOKit/IOService.h>
#include <IOKit/IODeviceMemory.h>
#include <IOKit/pci/IOPCIDevice.h>

/* Turing TU116 register offsets (open-gpu-doc / open-gpu-kernel-modules) */
static constexpr UInt32 kNV_PMC_BOOT_0        = 0x000000;
static constexpr UInt32 kNV_PMC_ENABLE        = 0x000200;
static constexpr UInt32 kNV_PBUS_BAR0_WINDOW  = 0x001700;
static constexpr UInt32 kNV_THERM_TEMP        = 0x020400;
static constexpr UInt32 kNV_PEXTDEV_BOOT_0    = 0x101000;
static constexpr UInt32 kNV_PROM_BASE         = 0x300000;
static constexpr UInt32 kNV_PROM_SIZE         = 0x100000;

/* Expected GTX 1660 Ti TU116 silicon architecture bits [28:20] */
static constexpr UInt32 kTU116_CHIP_ARCH      = 0x168;

class NVDATuringStartup : public IOService {
    OSDeclareDefaultStructors(NVDATuringStartup)

public:
    IOService *probe(IOService *provider, SInt32 *score) override;
    bool start(IOService *provider) override;
    void stop(IOService *provider) override;
    void free() override;

    UInt32 readBar0(UInt32 offset) const;
    void writeBar0(UInt32 offset, UInt32 value) const;

private:
    IOPCIDevice *pciDevice_ {nullptr};
    IOMemoryMap *bar0Map_   {nullptr};
    IOMemoryMap *bar1Map_   {nullptr};
    IOMemoryMap *bar3Map_   {nullptr};

    volatile UInt8 *bar0Virt_ {nullptr};
    UInt32 pmcBoot0_ {0};

    bool mapPciBars();
    void releasePciBars();
    bool verifyTuringSilicon();
};

#endif /* NVDA_TURING_STARTUP_HPP */
