#ifndef OPENDARWIN_NV_HPP
#define OPENDARWIN_NV_HPP

#include <IOKit/IODeviceMemory.h>
#include <IOKit/IOService.h>
#include <IOKit/pci/IOPCIDevice.h>

/*
 * NVIDIA Open-GPU Hardware Register Offsets
 * Reference: NVIDIA/open-gpu-kernel-modules (MIT) — Turing (TU10x/TU116),
 * Ampere (GA10x), Ada (AD10x), and Blackwell (GB20x / RTX 5070 Ti 10de:2c05).
 */
static constexpr UInt32 kNV_PMC_BOOT_0                  = 0x000000;
static constexpr UInt32 kNV_PMC_ENABLE                  = 0x000200;
static constexpr UInt32 kNV_PMC_BOOT_42                 = 0x000a00; /* Architecture/Impl/Rev on Ampere/Ada/Blackwell */
static constexpr UInt32 kNV_PBUS_BAR0_WINDOW            = 0x001700;
static constexpr UInt32 kNV_THERM_TEMP                  = 0x020400;
static constexpr UInt32 kNV_PFB_LOCAL_MEMORY_RANGE      = 0x100ce0; /* VRAM size (Ampere/Ada/Blackwell) */
static constexpr UInt32 kNV_PEXTDEV_BOOT_0              = 0x101000;
static constexpr UInt32 kNV_PGSP_FALCON_HWCFG2          = 0x1100f4;
static constexpr UInt32 kNV_PGSP_FALCON_CPUCTL          = 0x110100;
static constexpr UInt32 kNV_PGSP_RISCV_CPUCTL           = 0x111388;
static constexpr UInt32 kNV_PGSP_RISCV_BR_RETCODE       = 0x11165c;
static constexpr UInt32 kNV_PFB_PRI_MMU_WPR2_ADDR_LO    = 0x1fa824;
static constexpr UInt32 kNV_PFB_PRI_MMU_WPR2_ADDR_HI    = 0x1fa828;
static constexpr UInt32 kNV_PROM_BASE                   = 0x300000;

enum class NVArchFamily : UInt32 {
    Unknown   = 0,
    Turing    = 0x16, /* TU10x / TU11x */
    Ampere    = 0x17, /* GA10x */
    Ada       = 0x19, /* AD10x */
    Blackwell = 0x1b, /* GB20x (RTX 5070 Ti = GB203) */
};

class OpenDarwinNV : public IOService {
    OSDeclareDefaultStructors(OpenDarwinNV)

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
    UInt16 vendorId_   {0};
    UInt16 deviceId_   {0};
    UInt32 pmcBoot0_   {0};
    UInt32 pmcBoot42_  {0};
    NVArchFamily arch_ {NVArchFamily::Unknown};

    bool mapPciBars();
    void releasePciBars();
    bool identifySilicon();
    void probeGspAndVramState();
    static const char *archName(NVArchFamily f);
};

#endif /* OPENDARWIN_NV_HPP */
