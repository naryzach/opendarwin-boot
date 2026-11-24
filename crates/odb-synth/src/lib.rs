use anyhow::{bail, Context, Result};
use odb_solver::BuildPlan;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::ZipArchive;

const OPENCORE_1_0_8_URL: &str =
    "https://github.com/acidanthera/OpenCorePkg/releases/download/1.0.8/OpenCore-1.0.8-RELEASE.zip";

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

/// Synthesize SSDT-EC.aml (Fake Embedded Controller at \_SB.PCI0.LPCB.ECF_)
pub fn synthesize_ssdt_ec(lpc_scope: &str) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(b"\x10\x22\\");
    let segs: Vec<&str> = lpc_scope.split('.').collect();
    body.push(0x2F);
    body.push((segs.len() + 1) as u8);
    body.extend_from_slice(b"_SB_");
    for s in segs {
        let mut padded = [b'_'; 4];
        for (i, b) in s.bytes().take(4).enumerate() {
            padded[i] = b;
        }
        body.extend_from_slice(&padded);
    }
    body.extend_from_slice(b"\x5B\x82\x0FECF_\x08_HID\x0C\x41\xD0\x0C\x09");
    build_acpi_ssdt(b"SSDT-EC ", &body)
}

/// Synthesize SSDT-USBX.aml
pub fn synthesize_ssdt_usbx() -> Vec<u8> {
    let body = b"\x10\x18\\_SB_\x5B\x82\x10USBX\x08_ADR\x00\x14\x06_STA\x00\xA4\x0F";
    build_acpi_ssdt(b"SSDTUSBX", body)
}

/// Synthesize SSDT-PLUG.aml
pub fn synthesize_ssdt_plug() -> Vec<u8> {
    let body = b"\x10\x14\\_SB_\x5B\x82\x0CPR00\x08plugin-type\x01";
    build_acpi_ssdt(b"SSDTPLUG", body)
}

/// Synthesize SSDT-AWAC.aml
pub fn synthesize_ssdt_awac() -> Vec<u8> {
    let body = b"\x10\x10\\_SB_\x08STAS\x0A\x01";
    build_acpi_ssdt(b"SSDTAWAC", body)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenCoreCacheSummary {
    pub cache_root: String,
    pub oc_version: String,
    pub ocvalidate_path: Option<String>,
    pub files_extracted: usize,
}

fn download_bytes(url: &str) -> Result<Vec<u8>> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(15))
        .timeout_read(std::time::Duration::from_secs(120))
        .build();
    let resp = agent
        .get(url)
        .set("User-Agent", "OpenDarwinBoot/0.1")
        .call()
        .with_context(|| format!("Failed to GET {}", url))?;
    let mut reader = resp.into_reader();
    let mut out = Vec::new();
    reader.read_to_end(&mut out)?;
    Ok(out)
}

/// Ensure OpenCore 1.0.8 binaries (`OpenCore.efi`, `BOOTx64.efi`, `Drivers/`, `ocvalidate`) are cached locally.
pub fn ensure_opencore_assets(cache_dir: &Path) -> Result<OpenCoreCacheSummary> {
    let oc_dir = cache_dir.join("OpenCore-1.0.8");
    let oc_efi = oc_dir.join("X64/EFI/OC/OpenCore.efi");
    let ocvalidate_rel = if cfg!(target_os = "windows") {
        "Utilities/ocvalidate/ocvalidate.exe"
    } else if cfg!(target_os = "macos") {
        "Utilities/ocvalidate/ocvalidate"
    } else {
        "Utilities/ocvalidate/ocvalidate.linux"
    };
    let ocval_path = oc_dir.join(ocvalidate_rel);

    let mut extracted = 0usize;
    if !oc_efi.exists() || !ocval_path.exists() {
        std::fs::create_dir_all(&oc_dir)?;
        let zip_path = cache_dir.join("OpenCore-1.0.8-RELEASE.zip");
        if !zip_path.exists() {
            let bytes = download_bytes(OPENCORE_1_0_8_URL)?;
            std::fs::write(&zip_path, &bytes)?;
        }
        let file = File::open(&zip_path)?;
        let mut archive = ZipArchive::new(file)?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let Some(enclosed) = entry.enclosed_name() else {
                continue;
            };
            let rel_str = enclosed.to_string_lossy().replace('\\', "/");
            if !(rel_str.starts_with("X64/EFI/") || rel_str.starts_with("Utilities/ocvalidate/")) {
                continue;
            }
            let out_path = oc_dir.join(enclosed);
            if entry.is_dir() {
                std::fs::create_dir_all(&out_path)?;
            } else {
                if let Some(p) = out_path.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let mut out_f = File::create(&out_path)?;
                std::io::copy(&mut entry, &mut out_f)?;
                extracted += 1;
            }
        }
    }

    #[cfg(unix)]
    if ocval_path.exists() {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&ocval_path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(&ocval_path, perms);
        }
    }

    Ok(OpenCoreCacheSummary {
        cache_root: oc_dir.display().to_string(),
        oc_version: "1.0.8".to_string(),
        ocvalidate_path: if ocval_path.exists() {
            Some(ocval_path.display().to_string())
        } else {
            None
        },
        files_extracted: extracted,
    })
}

fn generate_smbios_fields(product: &str) -> (&'static str, &'static str, &'static str) {
    match product {
        "MacPro7,1" => (
            "F5KZK0ZWP7QM",
            "F5K012304J9K3F71M",
            "A47B9C10-5E21-4D88-9012-7F3E218210DE",
        ),
        _ => (
            "C02TM2ZBHX87",
            "C02717306J9JG361M",
            "007076A6-F2A2-4461-BBE5-BAD019F8025A",
        ),
    }
}

/// Generate a full OpenCore 1.0.8 schema-compliant config.plist.
pub fn generate_config_plist_xml(plan: &BuildPlan, available_kexts: &HashSet<String>) -> String {
    let mut acpi_add = String::new();
    for ssdt in &plan.required_ssdt_patches {
        acpi_add.push_str(&format!(
            "      <dict>\n        <key>Comment</key>\n        <string>{0}</string>\n        <key>Enabled</key>\n        <true/>\n        <key>Path</key>\n        <string>{0}</string>\n      </dict>\n",
            ssdt
        ));
    }

    let mut sorted_kexts: Vec<String> = plan.required_kexts.clone();
    sorted_kexts.sort_by_key(|k| match k.as_str() {
        "Lilu.kext" => (0, k.clone()),
        "VirtualSMC.kext" => (1, k.clone()),
        _ => (2, k.clone()),
    });

    let mut kext_add = String::new();
    for kext in &sorted_kexts {
        if !available_kexts.is_empty() && !available_kexts.contains(kext) {
            continue;
        }
        let exec = kext.trim_end_matches(".kext");
        kext_add.push_str(&format!(
            "      <dict>\n        <key>Arch</key>\n        <string>x86_64</string>\n        <key>BundlePath</key>\n        <string>{0}</string>\n        <key>Comment</key>\n        <string>{0}</string>\n        <key>Enabled</key>\n        <true/>\n        <key>ExecutablePath</key>\n        <string>Contents/MacOS/{1}</string>\n        <key>MaxKernel</key>\n        <string></string>\n        <key>MinKernel</key>\n        <string></string>\n        <key>PlistPath</key>\n        <string>Contents/Info.plist</string>\n      </dict>\n",
            kext, exec
        ));
    }

    let (serial, mlb, uuid) = generate_smbios_fields(&plan.recommended_smbios);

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
    <key>Delete</key>
    <array/>
    <key>Patch</key>
    <array/>
    <key>Quirks</key>
    <dict>
      <key>FadtEnableReset</key><false/>
      <key>NormalizeHeaders</key><false/>
      <key>RebaseRegions</key><false/>
      <key>ResetHwSig</key><false/>
      <key>ResetLogoStatus</key><true/>
      <key>SyncTableIds</key><false/>
    </dict>
  </dict>
  <key>Booter</key>
  <dict>
    <key>MmioWhitelist</key><array/>
    <key>Patch</key><array/>
    <key>Quirks</key>
    <dict>
      <key>AllowRelocationBlock</key><false/>
      <key>AvoidRuntimeDefrag</key><true/>
      <key>ClearTaskSwitchBit</key><false/>
      <key>DevirtualiseMmio</key><false/>
      <key>DisableSingleUser</key><false/>
      <key>DisableVariableWrite</key><false/>
      <key>DiscardHibernateMap</key><false/>
      <key>EnableSafeModeSlide</key><true/>
      <key>EnableWriteUnprotector</key><true/>
      <key>FixupAppleEfiImages</key><false/>
      <key>ForceBooterSignature</key><false/>
      <key>ForceExitBootServices</key><false/>
      <key>ProtectMemoryRegions</key><false/>
      <key>ProtectSecureBoot</key><false/>
      <key>ProtectUefiServices</key><false/>
      <key>ProvideCustomSlide</key><true/>
      <key>ProvideMaxSlide</key><integer>0</integer>
      <key>RebuildAppleMemoryMap</key><false/>
      <key>ResizeAppleGpuBars</key><integer>-1</integer>
      <key>SetupVirtualMap</key><true/>
      <key>SignalAppleOS</key><false/>
      <key>SyncRuntimePermissions</key><false/>
    </dict>
  </dict>
  <key>DeviceProperties</key>
  <dict>
    <key>Add</key><dict/>
    <key>Delete</key><dict/>
  </dict>
  <key>Kernel</key>
  <dict>
    <key>Add</key>
    <array>
{kext_add}    </array>
    <key>Block</key><array/>
    <key>Emulate</key>
    <dict>
      <key>Cpuid1Data</key><data></data>
      <key>Cpuid1Mask</key><data></data>
      <key>DummyPowerManagement</key><false/>
      <key>MaxKernel</key><string></string>
      <key>MinKernel</key><string></string>
    </dict>
    <key>Force</key><array/>
    <key>Patch</key><array/>
    <key>Quirks</key>
    <dict>
      <key>AppleCpuPmCfgLock</key><false/>
      <key>AppleXcpmCfgLock</key><true/>
      <key>AppleXcpmExtraMsrs</key><false/>
      <key>AppleXcpmForceBoost</key><false/>
      <key>CustomPciSerialDevice</key><false/>
      <key>CustomSMBIOSGuid</key><false/>
      <key>DisableIoMapper</key><false/>
      <key>DisableIoMapperMapping</key><false/>
      <key>DisableLinkeditJettison</key><true/>
      <key>DisableRtcChecksum</key><false/>
      <key>ExtendBTFeatureFlags</key><false/>
      <key>ExternalDiskIcons</key><false/>
      <key>ForceAquantiaEthernet</key><false/>
      <key>ForceSecureBootScheme</key><false/>
      <key>IncreasePciBarSize</key><false/>
      <key>LapicKernelPanic</key><false/>
      <key>LegacyCommpage</key><false/>
      <key>PanicNoKextDump</key><false/>
      <key>PowerTimeoutKernelPanic</key><false/>
      <key>ProvideCurrentCpuInfo</key><true/>
      <key>SetApfsTrimTimeout</key><integer>0</integer>
      <key>ThirdPartyDrives</key><false/>
      <key>XhciPortLimit</key><false/>
    </dict>
    <key>Scheme</key>
    <dict>
      <key>CustomKernel</key><false/>
      <key>FuzzyMatch</key><true/>
      <key>KernelArch</key><string>Auto</string>
      <key>KernelCache</key><string>Auto</string>
    </dict>
  </dict>
  <key>Misc</key>
  <dict>
    <key>BlessOverride</key><array/>
    <key>Boot</key>
    <dict>
      <key>ConsoleAttributes</key><integer>0</integer>
      <key>HibernateMode</key><string>None</string>
      <key>HibernateSkipsPicker</key><false/>
      <key>HideAuxiliary</key><false/>
      <key>InstanceIdentifier</key><string></string>
      <key>LauncherOption</key><string>Disabled</string>
      <key>LauncherPath</key><string>Default</string>
      <key>PickerAttributes</key><integer>17</integer>
      <key>PickerAudioAssist</key><false/>
      <key>PickerMode</key><string>Builtin</string>
      <key>PickerVariant</key><string>Auto</string>
      <key>PollAppleHotKeys</key><false/>
      <key>ShowPicker</key><true/>
      <key>TakeoffDelay</key><integer>0</integer>
      <key>Timeout</key><integer>5</integer>
    </dict>
    <key>Debug</key>
    <dict>
      <key>AppleDebug</key><true/>
      <key>ApplePanic</key><true/>
      <key>DisableWatchDog</key><false/>
      <key>DisplayDelay</key><integer>0</integer>
      <key>DisplayLevel</key><integer>2147483650</integer>
      <key>LogModules</key><string>*</string>
      <key>SysReport</key><false/>
      <key>Target</key><integer>19</integer>
    </dict>
    <key>Entries</key><array/>
    <key>Security</key>
    <dict>
      <key>AllowSetDefault</key><true/>
      <key>ApECID</key><integer>0</integer>
      <key>AuthRestart</key><false/>
      <key>BlacklistAppleUpdate</key><true/>
      <key>DmgLoading</key><string>Signed</string>
      <key>EnablePassword</key><false/>
      <key>ExposeSensitiveData</key><integer>6</integer>
      <key>HaltLevel</key><integer>2147483648</integer>
      <key>PasswordHash</key><data></data>
      <key>PasswordSalt</key><data></data>
      <key>ScanPolicy</key><integer>0</integer>
      <key>SecureBootModel</key><string>Disabled</string>
      <key>Vault</key><string>Optional</string>
    </dict>
    <key>Serial</key>
    <dict>
      <key>Custom</key>
      <dict>
        <key>BaudRate</key><integer>115200</integer>
        <key>ClockRate</key><integer>1843200</integer>
        <key>DetectCable</key><false/>
        <key>ExtendedTxFifoSize</key><integer>64</integer>
        <key>FifoControl</key><integer>7</integer>
        <key>LineControl</key><integer>3</integer>
        <key>PciDeviceInfo</key><data>/w==</data>
        <key>RegisterAccessWidth</key><integer>8</integer>
        <key>RegisterBase</key><integer>1016</integer>
        <key>RegisterStride</key><integer>1</integer>
        <key>UseHardwareFlowControl</key><false/>
        <key>UseMmio</key><false/>
      </dict>
      <key>Init</key><false/>
      <key>Override</key><false/>
    </dict>
    <key>Tools</key><array/>
  </dict>
  <key>NVRAM</key>
  <dict>
    <key>Add</key>
    <dict>
      <key>4D1EDE05-38C7-4A6A-9CC6-4BCCA8B38C14</key>
      <dict>
        <key>DefaultBackgroundColor</key><data>AAAAAA==</data>
      </dict>
      <key>7C436110-AB2A-4BBB-A880-FE41995C9F82</key>
      <dict>
        <key>boot-args</key><string>{boot_args}</string>
        <key>csr-active-config</key><data>7w8AAA==</data>
        <key>prev-lang:kbd</key><string>en-US:0</string>
        <key>run-efi-updater</key><string>No</string>
      </dict>
    </dict>
    <key>Delete</key>
    <dict>
      <key>7C436110-AB2A-4BBB-A880-FE41995C9F82</key>
      <array>
        <string>boot-args</string>
        <string>csr-active-config</string>
      </array>
    </dict>
    <key>LegacyOverwrite</key><false/>
    <key>LegacySchema</key><dict/>
    <key>WriteFlash</key><true/>
  </dict>
  <key>PlatformInfo</key>
  <dict>
    <key>Automatic</key><true/>
    <key>CustomMemory</key><false/>
    <key>Generic</key>
    <dict>
      <key>AdviseFeatures</key><false/>
      <key>MaxBIOSVersion</key><false/>
      <key>MLB</key><string>{mlb}</string>
      <key>ProcessorType</key><integer>0</integer>
      <key>ROM</key><data>ESIzRFVm</data>
      <key>SpoofVendor</key><true/>
      <key>SystemMemoryStatus</key><string>Auto</string>
      <key>SystemProductName</key><string>{smbios}</string>
      <key>SystemSerialNumber</key><string>{serial}</string>
      <key>SystemUUID</key><string>{uuid}</string>
    </dict>
    <key>UpdateDataHub</key><true/>
    <key>UpdateNVRAM</key><true/>
    <key>UpdateSMBIOS</key><true/>
    <key>UpdateSMBIOSMode</key><string>Create</string>
    <key>UseRawUuidEncoding</key><false/>
  </dict>
  <key>UEFI</key>
  <dict>
    <key>APFS</key>
    <dict>
      <key>EnableJumpstart</key><true/>
      <key>GlobalConnect</key><true/>
      <key>HideVerbose</key><true/>
      <key>JumpstartHotPlug</key><false/>
      <key>MinDate</key><integer>-1</integer>
      <key>MinVersion</key><integer>-1</integer>
    </dict>
    <key>AppleInput</key>
    <dict>
      <key>AppleEvent</key><string>Builtin</string>
      <key>CustomDelays</key><false/>
      <key>GraphicsInputMirroring</key><true/>
      <key>KeyInitialDelay</key><integer>50</integer>
      <key>KeySubsequentDelay</key><integer>5</integer>
      <key>PointerDwellClickTimeout</key><integer>0</integer>
      <key>PointerDwellDoubleClickTimeout</key><integer>0</integer>
      <key>PointerDwellRadius</key><integer>0</integer>
      <key>PointerPollMask</key><integer>-1</integer>
      <key>PointerPollMin</key><integer>10</integer>
      <key>PointerPollMax</key><integer>80</integer>
      <key>PointerSpeedDiv</key><integer>1</integer>
      <key>PointerSpeedMul</key><integer>1</integer>
    </dict>
    <key>Audio</key>
    <dict>
      <key>AudioCodec</key><integer>0</integer>
      <key>AudioDevice</key><string>PciRoot(0x0)/Pci(0x1b,0x0)</string>
      <key>AudioOutMask</key><integer>1</integer>
      <key>AudioSupport</key><false/>
      <key>DisconnectHda</key><false/>
      <key>MaximumGain</key><integer>-15</integer>
      <key>MinimumAssistGain</key><integer>-30</integer>
      <key>MinimumAudibleGain</key><integer>-55</integer>
      <key>PlayChime</key><string>Auto</string>
      <key>ResetTrafficClass</key><false/>
      <key>SetupDelay</key><integer>0</integer>
    </dict>
    <key>ConnectDrivers</key><true/>
    <key>Drivers</key>
    <array>
      <dict>
        <key>Arguments</key><string></string>
        <key>Comment</key><string>OpenRuntime.efi</string>
        <key>Enabled</key><true/>
        <key>HideVerbose</key><false/>
        <key>LoadEarly</key><false/>
        <key>Path</key><string>OpenRuntime.efi</string>
      </dict>
      <dict>
        <key>Arguments</key><string></string>
        <key>Comment</key><string>ResetNvramEntry.efi</string>
        <key>Enabled</key><true/>
        <key>HideVerbose</key><false/>
        <key>LoadEarly</key><false/>
        <key>Path</key><string>ResetNvramEntry.efi</string>
      </dict>
    </array>
    <key>Input</key>
    <dict>
      <key>KeyFiltering</key><false/>
      <key>KeyForgetThreshold</key><integer>5</integer>
      <key>KeySupport</key><true/>
      <key>KeySupportMode</key><string>Auto</string>
      <key>KeySwap</key><false/>
      <key>PointerSupport</key><false/>
      <key>PointerSupportMode</key><string>ASUS</string>
      <key>TimerResolution</key><integer>50000</integer>
    </dict>
    <key>Output</key>
    <dict>
      <key>ClearScreenOnModeSwitch</key><false/>
      <key>ConsoleFont</key><string></string>
      <key>ConsoleMode</key><string></string>
      <key>DirectGopRendering</key><false/>
      <key>ForceResolution</key><false/>
      <key>GopBurstMode</key><false/>
      <key>GopPassThrough</key><string>Disabled</string>
      <key>IgnoreTextInGraphics</key><false/>
      <key>InitialMode</key><string>Auto</string>
      <key>ProvideConsoleGop</key><true/>
      <key>ReconnectGraphicsOnConnect</key><false/>
      <key>ReconnectOnResChange</key><false/>
      <key>ReplaceTabWithSpace</key><false/>
      <key>Resolution</key><string>Max</string>
      <key>SanitiseClearScreen</key><false/>
      <key>TextRenderer</key><string>BuiltinGraphics</string>
      <key>UgaPassThrough</key><false/>
      <key>UIScale</key><integer>0</integer>
    </dict>
    <key>ProtocolOverrides</key>
    <dict>
      <key>AppleAudio</key><false/>
      <key>AppleBootPolicy</key><false/>
      <key>AppleDebugLog</key><false/>
      <key>AppleEg2Info</key><false/>
      <key>AppleFramebufferInfo</key><false/>
      <key>AppleImageConversion</key><false/>
      <key>AppleImg4Verification</key><false/>
      <key>AppleKeyMap</key><false/>
      <key>AppleRtcRam</key><false/>
      <key>AppleSecureBoot</key><false/>
      <key>AppleSmcIo</key><false/>
      <key>AppleUserInterfaceTheme</key><false/>
      <key>DataHub</key><false/>
      <key>DeviceProperties</key><false/>
      <key>FirmwareVolume</key><false/>
      <key>HashServices</key><false/>
      <key>OSInfo</key><false/>
      <key>PciIo</key><false/>
      <key>UnicodeCollation</key><false/>
    </dict>
    <key>Quirks</key>
    <dict>
      <key>ActivateHpetSupport</key><false/>
      <key>DisableSecurityPolicy</key><false/>
      <key>EnableVectorAcceleration</key><true/>
      <key>EnableVmx</key><false/>
      <key>ExitBootServicesDelay</key><integer>0</integer>
      <key>ForceOcWriteFlash</key><false/>
      <key>ForgeUefiSupport</key><false/>
      <key>IgnoreInvalidFlexRatio</key><false/>
      <key>ReleaseUsbOwnership</key><false/>
      <key>ReloadOptionRoms</key><false/>
      <key>RequestBootVarRouting</key><true/>
      <key>ResizeGpuBars</key><integer>-1</integer>
      <key>ResizeUsePciRbIo</key><false/>
      <key>ShimRetainProtocol</key><false/>
      <key>TscSyncTimeout</key><integer>0</integer>
      <key>UnblockFsConnect</key><false/>
    </dict>
    <key>ReservedMemory</key><array/>
    <key>Unload</key><array/>
  </dict>
</dict>
</plist>
"#,
        acpi_add = acpi_add,
        kext_add = kext_add,
        boot_args = plan.boot_args,
        smbios = plan.recommended_smbios,
        serial = serial,
        mlb = mlb,
        uuid = uuid,
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SynthSummary {
    pub efi_root: String,
    pub config_plist_path: String,
    pub generated_acpi_tables: Vec<String>,
    pub opencore_binaries_bundled: bool,
    pub ocvalidate_passed: Option<bool>,
    pub ocvalidate_output: Option<String>,
}

pub fn synthesize_efi_bundle(
    plan: &BuildPlan,
    lpc_scope: Option<&str>,
    out_dir: &Path,
    opencore_cache_dir: Option<&Path>,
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

    // Collect any kexts already staged in EFI/OC/Kexts so config.plist only enables present bundles
    let mut available_kexts = HashSet::new();
    if let Ok(entries) = std::fs::read_dir(&kexts_dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".kext") {
                available_kexts.insert(name);
            }
        }
    }

    let mut oc_bundled = false;
    let mut ocval_bin: Option<PathBuf> = None;
    if let Some(cache) = opencore_cache_dir {
        let cache_info = ensure_opencore_assets(cache)?;
        let src_base = PathBuf::from(&cache_info.cache_root).join("X64/EFI");
        if src_base.join("BOOT/BOOTx64.efi").exists() && src_base.join("OC/OpenCore.efi").exists() {
            std::fs::copy(src_base.join("BOOT/BOOTx64.efi"), boot_dir.join("BOOTx64.efi"))?;
            std::fs::copy(src_base.join("OC/OpenCore.efi"), oc_dir.join("OpenCore.efi"))?;
            for drv in ["OpenRuntime.efi", "ResetNvramEntry.efi"] {
                let src = src_base.join("OC/Drivers").join(drv);
                if src.exists() {
                    std::fs::copy(&src, drivers_dir.join(drv))?;
                }
            }
            oc_bundled = true;
        }
        ocval_bin = cache_info.ocvalidate_path.map(PathBuf::from);
    }

    let cfg_xml = generate_config_plist_xml(plan, &available_kexts);
    let cfg_path = oc_dir.join("config.plist");
    std::fs::write(&cfg_path, cfg_xml)?;

    let (ocvalidate_passed, ocvalidate_output) = if let Some(val_bin) = ocval_bin {
        if val_bin.exists() {
            let mut cmd = Command::new(&val_bin);
            cmd.arg(&cfg_path).stdin(std::process::Stdio::null());
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let out = cmd.output()?;
            let combined = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            (Some(out.status.success()), Some(combined.trim().to_string()))
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    if ocvalidate_passed == Some(false) {
        bail!(
            "ocvalidate failed on {}: {}",
            cfg_path.display(),
            ocvalidate_output.as_deref().unwrap_or("")
        );
    }

    Ok(SynthSummary {
        efi_root: efi_root.display().to_string(),
        config_plist_path: cfg_path.display().to_string(),
        generated_acpi_tables: generated_acpi,
        opencore_binaries_bundled: oc_bundled,
        ocvalidate_passed,
        ocvalidate_output,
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
