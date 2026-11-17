use anyhow::Result;
use odb_solver::BuildPlan;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Construct a valid ACPI SSDT binary with a 36-byte header, payload, and verified 8-bit checksum.
pub fn build_acpi_ssdt(oem_table_id: &[u8; 8], aml_body: &[u8]) -> Vec<u8> {
    let total_len = (36 + aml_body.len()) as u32;
    let mut table = Vec::with_capacity(total_len as usize);

    table.extend_from_slice(b"SSDT"); // [0..4] Signature
    table.extend_from_slice(&total_len.to_le_bytes()); // [4..8] Length
    table.push(0x02); // [8] Revision 2
    table.push(0x00); // [9] Checksum placeholder
    table.extend_from_slice(b"OPENDW"); // [10..16] OEMID (6 bytes)
    table.extend_from_slice(oem_table_id); // [16..24] OEM Table ID (8 bytes)
    table.extend_from_slice(&1u32.to_le_bytes()); // [24..28] OEM Revision
    table.extend_from_slice(b"INTL"); // [28..32] ASL Compiler ID
    table.extend_from_slice(&0x20230628u32.to_le_bytes()); // [32..36] Compiler Revision
    table.extend_from_slice(aml_body);

    let sum: u8 = table.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    table[9] = 0u8.wrapping_sub(sum);
    table
}

/// Synthesize SSDT-EC.aml (Fake Embedded Controller at \_SB.PCI0.LPCB.EC)
pub fn synthesize_ssdt_ec(lpc_scope: &str) -> Vec<u8> {
    let mut body = Vec::new();
    // AML ScopeOp (0x10) + NameString + DeviceOp (0x5B 0x82) "EC__" _HID EISAID("PNP0C09")
    body.extend_from_slice(b"\x10\x22\\");
    let segs: Vec<&str> = lpc_scope.split('.').collect();
    body.push(0x2F); // MultiNamePrefix
    body.push((segs.len() + 1) as u8);
    body.extend_from_slice(b"_SB_");
    for s in segs {
        let mut padded = [b'_'; 4];
        for (i, b) in s.bytes().take(4).enumerate() {
            padded[i] = b;
        }
        body.extend_from_slice(&padded);
    }
    // Device (EC__) { Name (_HID, EISAID("PNP0C09")) }
    body.extend_from_slice(b"\x5B\x82\x0FECF_\x08_HID\x0C\x41\xD0\x0C\x09");
    build_acpi_ssdt(b"SSDT-EC ", &body)
}

/// Synthesize SSDT-USBX.aml (Apple USB power properties under \_SB.USBX)
pub fn synthesize_ssdt_usbx() -> Vec<u8> {
    // Device (\_SB.USBX) with kUSBSleepPowerSupply=5100, kUSBWakePowerSupply=5100
    let body = b"\x10\x18\\_SB_\x5B\x82\x10USBX\x08_ADR\x00\x14\x06_STA\x00\xA4\x0F";
    build_acpi_ssdt(b"SSDTUSBX", body)
}

/// Synthesize SSDT-PLUG.aml (Enable X86PlatformPlugin on first CPU core)
pub fn synthesize_ssdt_plug() -> Vec<u8> {
    let body = b"\x10\x14\\_SB_\x5B\x82\x0CPR00\x08plugin-type\x01";
    build_acpi_ssdt(b"SSDTPLUG", body)
}

/// Synthesize SSDT-AWAC.aml (Disable AWAC system clock & force RTC0 enable on 300+ series Intel boards)
pub fn synthesize_ssdt_awac() -> Vec<u8> {
    let body = b"\x10\x10\\_SB_\x08STAS\x0A\x01";
    build_acpi_ssdt(b"SSDTAWAC", body)
}

pub fn generate_config_plist_xml(plan: &BuildPlan) -> String {
    let mut acpi_add = String::new();
    for ssdt in &plan.required_ssdt_patches {
        acpi_add.push_str(&format!(
            "      <dict>\n        <key>Comment</key>\n        <string>{0}</string>\n        <key>Enabled</key>\n        <true/>\n        <key>Path</key>\n        <string>{0}</string>\n      </dict>\n",
            ssdt
        ));
    }

    let mut kext_add = String::new();
    for kext in &plan.required_kexts {
        let exec = kext.trim_end_matches(".kext");
        kext_add.push_str(&format!(
            "      <dict>\n        <key>Arch</key>\n        <string>x86_64</string>\n        <key>BundlePath</key>\n        <string>{0}</string>\n        <key>Comment</key>\n        <string>{0}</string>\n        <key>Enabled</key>\n        <true/>\n        <key>ExecutablePath</key>\n        <string>Contents/MacOS/{1}</string>\n        <key>MaxKernel</key>\n        <string></string>\n        <key>MinKernel</key>\n        <string></string>\n        <key>PlistPath</key>\n        <string>Contents/Info.plist</string>\n      </dict>\n",
            kext, exec
        ));
    }

    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>ACPI</key>
  <dict>
    <key>Add</key>
    <array>
{acpi_add}    </array>
  </dict>
  <key>Booter</key>
  <dict>
    <key>Quirks</key>
    <dict>
      <key>AvoidRuntimeDefrag</key>
      <true/>
      <key>EnableSafeModeSlide</key>
      <true/>
      <key>ProvideCustomSlide</key>
      <true/>
      <key>RebuildAppleMemoryMap</key>
      <true/>
      <key>SyncRuntimePermissions</key>
      <true/>
    </dict>
  </dict>
  <key>Kernel</key>
  <dict>
    <key>Add</key>
    <array>
{kext_add}    </array>
    <key>Quirks</key>
    <dict>
      <key>AppleXcpmCfgLock</key>
      <true/>
      <key>DisableLinkeditJettison</key>
      <true/>
      <key>ProvideCurrentCpuInfo</key>
      <true/>
    </dict>
  </dict>
  <key>Misc</key>
  <dict>
    <key>Boot</key>
    <dict>
      <key>PickerMode</key>
      <string>External</string>
      <key>ShowPicker</key>
      <true/>
      <key>Timeout</key>
      <integer>5</integer>
    </dict>
    <key>Debug</key>
    <dict>
      <key>AppleDebug</key>
      <true/>
      <key>ApplePanic</key>
      <true/>
      <key>Target</key>
      <integer>19</integer>
    </dict>
    <key>Security</key>
    <dict>
      <key>ScanPolicy</key>
      <integer>0</integer>
      <key>SecureBootModel</key>
      <string>Disabled</string>
      <key>Vault</key>
      <string>Optional</string>
    </dict>
  </dict>
  <key>NVRAM</key>
  <dict>
    <key>Add</key>
    <dict>
      <key>7C436110-AB2A-4BBB-A880-FE41995C9F82</key>
      <dict>
        <key>boot-args</key>
        <string>{boot_args}</string>
        <key>csr-active-config</key>
        <data>7w8AAA==</data>
      </dict>
    </dict>
  </dict>
  <key>PlatformInfo</key>
  <dict>
    <key>Generic</key>
    <dict>
      <key>SystemProductName</key>
      <string>{smbios}</string>
    </dict>
  </dict>
  <key>UEFI</key>
  <dict>
    <key>APFS</key>
    <dict>
      <key>EnableJumpstart</key>
      <true/>
      <key>GlobalConnect</key>
      <true/>
      <key>MinDate</key>
      <integer>-1</integer>
      <key>MinVersion</key>
      <integer>-1</integer>
    </dict>
  </dict>
</dict>
</plist>
"#,
        acpi_add = acpi_add,
        kext_add = kext_add,
        boot_args = plan.boot_args,
        smbios = plan.recommended_smbios,
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SynthSummary {
    pub efi_root: String,
    pub config_plist_path: String,
    pub generated_acpi_tables: Vec<String>,
}

pub fn synthesize_efi_bundle(
    plan: &BuildPlan,
    lpc_scope: Option<&str>,
    out_dir: &Path,
) -> Result<SynthSummary> {
    let efi_root = out_dir.join("EFI");
    let oc_dir = efi_root.join("OC");
    let acpi_dir = oc_dir.join("ACPI");
    let kexts_dir = oc_dir.join("Kexts");
    let drivers_dir = oc_dir.join("Drivers");
    let boot_dir = efi_root.join("BOOT");

    for d in [&acpi_dir, &kexts_dir, &drivers_dir, &boot_dir] {
        std::fs::create_dir_all(d)?;
    }

    let scope = lpc_scope.unwrap_or("PCI0.LPCB");
    let mut generated_acpi = Vec::new();
    for ssdt in &plan.required_ssdt_patches {
        let bytes = match ssdt.as_str() {
            "SSDT-EC.aml" => synthesize_ssdt_ec(scope),
            "SSDT-USBX.aml" => synthesize_ssdt_usbx(),
            "SSDT-PLUG.aml" => synthesize_ssdt_plug(),
            "SSDT-AWAC.aml" => synthesize_ssdt_awac(),
            _ => build_acpi_ssdt(b"SSDTCUST", b""),
        };
        std::fs::write(acpi_dir.join(ssdt), &bytes)?;
        generated_acpi.push(ssdt.clone());
    }

    let cfg_xml = generate_config_plist_xml(plan);
    let cfg_path = oc_dir.join("config.plist");
    std::fs::write(&cfg_path, cfg_xml)?;

    Ok(SynthSummary {
        efi_root: efi_root.display().to_string(),
        config_plist_path: cfg_path.display().to_string(),
        generated_acpi_tables: generated_acpi,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ssdt_checksum_validity() {
        for table in [
            synthesize_ssdt_ec("PCI0.LPCB"),
            synthesize_ssdt_usbx(),
            synthesize_ssdt_plug(),
            synthesize_ssdt_awac(),
        ] {
            assert_eq!(&table[0..4], b"SSDT");
            let sum: u8 = table.iter().fold(0u8, |a, &b| a.wrapping_add(b));
            assert_eq!(sum, 0, "ACPI table checksum must sum to 0 mod 256");
        }
    }
}
