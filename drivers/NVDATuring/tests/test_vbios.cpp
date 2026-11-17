#include "../NVDATuringVbios.hpp"
#include <assert.h>
#include <stdio.h>
#include <string.h>

int main() {
    uint8_t mock_rom[1024];
    memset(mock_rom, 0, sizeof(mock_rom));

    /* 1. Standard PCI Option ROM Header (0x55AA) */
    mock_rom[0x00] = 0x55;
    mock_rom[0x01] = 0xAA;
    mock_rom[0x18] = 0x40; /* PCIR offset = 0x0040 */
    mock_rom[0x36] = 0x00; /* DCB offset = 0x0100 */
    mock_rom[0x37] = 0x01;

    /* 2. PCIR Header at 0x0040 (NVIDIA 10de:2182 TU116) */
    memcpy(mock_rom + 0x40, "PCIR", 4);
    mock_rom[0x44] = 0xDE;
    mock_rom[0x45] = 0x10;
    mock_rom[0x46] = 0x82;
    mock_rom[0x47] = 0x21;
    mock_rom[0x54] = 0x00; /* Code type 0 = x86/PC-AT */
    mock_rom[0x55] = 0x80; /* Last image indicator */

    /* 3. BIT Header at 0x0080 (0xFF 0xB8 "BIT\0") */
    mock_rom[0x80] = 0xFF;
    mock_rom[0x81] = 0xB8;
    memcpy(mock_rom + 0x82, "BIT\0", 4);

    /* 4. DCB 4.1 Header at 0x0100 (signature 0x4EDCBDCB at +4) */
    mock_rom[0x100] = 0x41; /* DCB v4.1 */
    mock_rom[0x104] = 0xCB;
    mock_rom[0x105] = 0xBD;
    mock_rom[0x106] = 0xDC;
    mock_rom[0x107] = 0x4E;
    mock_rom[0x114] = 0x40; /* Connector table at 0x0140 */
    mock_rom[0x115] = 0x01;

    /* 5. DCB Connector Table at 0x0140 (3 DisplayPort + 1 HDMI-A on MSI 1660 Ti) */
    mock_rom[0x140] = 0x40;
    mock_rom[0x141] = 0x06; /* Header size = 6 */
    mock_rom[0x142] = 0x04; /* 4 connectors */
    mock_rom[0x143] = 0x04; /* 4 bytes per entry */

    const uint8_t types[4] = {0x46, 0x46, 0x46, 0x61}; /* 3x DP, 1x HDMI-A */
    for (int i = 0; i < 4; ++i) {
        size_t off = 0x146 + i * 4;
        mock_rom[off + 0] = types[i];
        mock_rom[off + 1] = static_cast<uint8_t>(i);
        mock_rom[off + 2] = static_cast<uint8_t>(0x08 + i);
    }

    NVTuringVbiosSummary summary{};
    bool ok = NVDATuringParseVbiosImage(mock_rom, sizeof(mock_rom), &summary);
    assert(ok);
    assert(summary.valid_rom_signature);
    assert(summary.pci_vendor_id == 0x10de);
    assert(summary.pci_device_id == 0x2182);
    assert(summary.bit_offset == 0x80);
    assert(summary.dcb_offset == 0x100);
    assert(summary.dcb_version == 0x41);
    assert(summary.connector_count == 4);
    assert(strcmp(NVDATuringDcbConnectorTypeName(summary.connectors[0].type), "DisplayPort") == 0);
    assert(strcmp(NVDATuringDcbConnectorTypeName(summary.connectors[3].type), "HDMI-A") == 0);

    printf("[✓] NVDATuringVbios BIT/DCB 4.1 parser unit test passed (PCI %04x:%04x, %u connectors)\n",
           summary.pci_vendor_id, summary.pci_device_id, summary.connector_count);
    return 0;
}
