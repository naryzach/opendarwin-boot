# `odb-probe` — OpenDarwinBoot Hardware Telemetry Collector (`M8`)

`odb-probe` profiles a target Windows or Linux computer and outputs a canonical `HardwareProfile.json` describing CPUID, PCIe devices (GPUs, NICs, audio, USB, NVMe), SMBIOS/UEFI info, ACPI tables, and recommended OpenCore/OpenDarwinBoot driver bindings.

## Quickstart

```bash
# Print HardwareProfile JSON to stdout
python3 tools/odb-probe/odb_probe.py

# Save to file
python3 tools/odb-probe/odb_probe.py -o hardware_profile.json
```
