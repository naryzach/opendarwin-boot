#include "NVDATuringVbios.hpp"

static inline uint16_t read_le16(const uint8_t *p) {
    return static_cast<uint16_t>(p[0]) | (static_cast<uint16_t>(p[1]) << 8);
}

static inline uint32_t read_le32(const uint8_t *p) {
    return static_cast<uint32_t>(p[0]) |
           (static_cast<uint32_t>(p[1]) << 8) |
           (static_cast<uint32_t>(p[2]) << 16) |
           (static_cast<uint32_t>(p[3]) << 24);
}

bool NVDATuringParseVbiosImage(
    const uint8_t *rom,
    size_t rom_len,
    NVTuringVbiosSummary *out
) {
    if (!rom || !out || rom_len < 0x100) {
        return false;
    }

    *out = NVTuringVbiosSummary{};

    /* 1. Locate valid PCI Option ROM image (skip UEFI/x86 wrapper images if needed) */
    size_t img_base = 0;
    bool found_nv_rom = false;
    while (img_base + 0x40 < rom_len) {
        if (rom[img_base] != 0x55 || rom[img_base + 1] != 0xAA) {
            break;
        }
        const uint16_t pcir_off = read_le16(rom + img_base + 0x18);
        if (img_base + pcir_off + 0x18 > rom_len) {
            break;
        }
        const uint8_t *pcir = rom + img_base + pcir_off;
        if (pcir[0] == 'P' && pcir[1] == 'C' && pcir[2] == 'I' && pcir[3] == 'R') {
            out->valid_rom_signature = true;
            out->pci_vendor_id = read_le16(pcir + 4);
            out->pci_device_id = read_le16(pcir + 6);
            const uint8_t code_type = pcir[0x14];
            if (code_type == 0x00) { /* x86/PC-AT image containing BIT & DCB */
                found_nv_rom = true;
                break;
            }
            const uint16_t img_blocks = read_le16(pcir + 0x10);
            const uint8_t indicator = pcir[0x15];
            if ((indicator & 0x80) != 0 || img_blocks == 0) {
                break;
            }
            img_base += static_cast<size_t>(img_blocks) * 512u;
        } else {
            break;
        }
    }

    if (!out->valid_rom_signature) {
        return false;
    }
    if (!found_nv_rom) {
        img_base = 0;
    }

    /* 2. Scan for BIT header: 0xFF 0xB8 "BIT\0" */
    for (size_t i = img_base; i + 12 < rom_len; ++i) {
        if (rom[i] == 0xFF && rom[i + 1] == 0xB8 &&
            rom[i + 2] == 'B' && rom[i + 3] == 'I' &&
            rom[i + 4] == 'T' && rom[i + 5] == 0x00) {
            out->bit_offset = static_cast<uint32_t>(i);
            break;
        }
    }

    /* 3. Read DCB pointer at image_base + 0x36 and verify signature 0x4EDCBDCB */
    if (img_base + 0x38 <= rom_len) {
        const uint16_t dcb_rel = read_le16(rom + img_base + 0x36);
        const size_t dcb_abs = img_base + dcb_rel;
        if (dcb_rel != 0 && dcb_abs + 0x18 <= rom_len) {
            const uint32_t dcb_sig = read_le32(rom + dcb_abs + 4);
            if (dcb_sig == 0x4EDCBDCBu) {
                out->dcb_offset = static_cast<uint32_t>(dcb_abs);
                out->dcb_version = rom[dcb_abs];
                const uint16_t conn_rel = read_le16(rom + dcb_abs + 0x14);
                const size_t conn_abs = img_base + conn_rel;
                if (conn_rel != 0 && conn_abs + 6 <= rom_len) {
                    const uint8_t hdr_size = rom[conn_abs + 1];
                    const uint8_t entry_count = rom[conn_abs + 2];
                    const uint8_t entry_size = rom[conn_abs + 3];
                    size_t cur = conn_abs + hdr_size;
                    for (uint8_t idx = 0; idx < entry_count && out->connector_count < 16; ++idx) {
                        if (cur + entry_size > rom_len || entry_size < 4) {
                            break;
                        }
                        const uint8_t ctype = rom[cur];
                        if (ctype != 0xFF) {
                            auto &slot = out->connectors[out->connector_count++];
                            slot.index = idx;
                            slot.type = ctype;
                            slot.location = rom[cur + 1] & 0x0F;
                            slot.hotplug_gpio = rom[cur + 2];
                        }
                        cur += entry_size;
                    }
                }
            }
        }
    }

    return true;
}

const char *NVDATuringDcbConnectorTypeName(uint8_t type) {
    switch (type) {
        case 0x00: return "VGA";
        case 0x02: return "DVI-D";
        case 0x46: return "DisplayPort";
        case 0x47: return "eDP";
        case 0x61: return "HDMI-A";
        case 0x70: return "USB-C / VirtualLink";
        default:   return "Unknown";
    }
}
