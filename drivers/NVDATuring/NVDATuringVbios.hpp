#ifndef NVDA_TURING_VBIOS_HPP
#define NVDA_TURING_VBIOS_HPP

#include <stdint.h>
#include <stddef.h>

/*
 * Clean-room NVIDIA VBIOS ROM, BIT (BIOS Information Table), and
 * DCB 4.1 (Device Control Block) parser for Turing (TU116 / GTX 1660 Ti).
 * Compiles in both XNU kernel mode (-mkernel) and userspace test harnesses.
 */

struct NVTuringDcbConnector {
    uint8_t index;
    uint8_t type;          /* 0x00=VGA, 0x02=DVI-D, 0x46=DP, 0x47=eDP, 0x61=HDMI, 0x70=USB-C */
    uint8_t location;
    uint8_t hotplug_gpio;
};

struct NVTuringVbiosSummary {
    bool valid_rom_signature;
    uint16_t pci_vendor_id;
    uint16_t pci_device_id;
    uint32_t bit_offset;
    uint32_t dcb_offset;
    uint8_t dcb_version;   /* Expected 0x41 for DCB 4.1 on Turing */
    uint8_t connector_count;
    NVTuringDcbConnector connectors[16];
};

bool NVDATuringParseVbiosImage(
    const uint8_t *rom,
    size_t rom_len,
    NVTuringVbiosSummary *out_summary
);

const char *NVDATuringDcbConnectorTypeName(uint8_t type);

#endif /* NVDA_TURING_VBIOS_HPP */
