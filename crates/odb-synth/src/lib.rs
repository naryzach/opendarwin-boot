use anyhow::{bail, Context, Result};
use odb_fetch::download::{download_checked, Source};
use odb_solver::BuildPlan;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use zip::ZipArchive;

pub mod identity;
pub use identity::Identity;

/// Longest wait for one of the small tools that come with OpenCore.
pub(crate) const TOOL_LIMIT: Duration = Duration::from_secs(60);

const OPENCORE_1_0_8_URL: &str =
    "https://github.com/acidanthera/OpenCorePkg/releases/download/1.0.8/OpenCore-1.0.8-RELEASE.zip";
// Files without a release are pinned to a commit, so a change upstream can't alter what gets booted.
const HFSPLUS_EFI_URL: &str =
    "https://github.com/acidanthera/OcBinaryData/raw/c97da35bc2e0f3905c70a99c9e0ff22435cbf0a7/Drivers/HfsPlus.efi";

fn dortania_ssdt_url(name: &str) -> Option<&'static str> {
    match name {
        "SSDT-EC-USBX-DESKTOP.aml" | "SSDT-EC.aml" | "SSDT-USBX.aml" => Some(
            "https://github.com/dortania/Getting-Started-With-ACPI/raw/60029d4fff6d56e210e5f682f6dd6508c4bb3343/extra-files/compiled/SSDT-EC-USBX-DESKTOP.aml",
        ),
        "SSDT-PLUG-DRTNIA.aml" | "SSDT-PLUG.aml" => Some(
            "https://github.com/dortania/Getting-Started-With-ACPI/raw/60029d4fff6d56e210e5f682f6dd6508c4bb3343/extra-files/compiled/SSDT-PLUG-DRTNIA.aml",
        ),
        "SSDT-AWAC.aml" => Some(
            "https://github.com/dortania/Getting-Started-With-ACPI/raw/60029d4fff6d56e210e5f682f6dd6508c4bb3343/extra-files/compiled/SSDT-AWAC.aml",
        ),
        "SSDT-PMC.aml" => Some(
            "https://github.com/dortania/Getting-Started-With-ACPI/raw/60029d4fff6d56e210e5f682f6dd6508c4bb3343/extra-files/compiled/SSDT-PMC.aml",
        ),
        _ => None,
    }
}

/// Verified GitHub release URLs for real OpenCore kext packages.
/// Supports kernel-version-gated AirportItlwm_<OS>.kext bundles for seamless in-place macOS upgrades.
fn kext_download_spec(kext_name: &str, target_macos: &str) -> Option<(&'static str, &'static str, &'static str)> {
    // Returns (cache_zip_filename, url, inner_kext_name_in_zip)
    match kext_name {
        "AirportItlwm_Catalina.kext" => Some((
            "AirportItlwm_v2.3.0_stable_Catalina.kext.zip",
            "https://github.com/OpenIntelWireless/itlwm/releases/download/v2.3.0/AirportItlwm_v2.3.0_stable_Catalina.kext.zip",
            "AirportItlwm.kext",
        )),
        "AirportItlwm_BigSur.kext" => Some((
            "AirportItlwm_v2.3.0_stable_BigSur.kext.zip",
            "https://github.com/OpenIntelWireless/itlwm/releases/download/v2.3.0/AirportItlwm_v2.3.0_stable_BigSur.kext.zip",
            "AirportItlwm.kext",
        )),
        "AirportItlwm_Monterey.kext" => Some((
            "AirportItlwm_v2.3.0_stable_Monterey.kext.zip",
            "https://github.com/OpenIntelWireless/itlwm/releases/download/v2.3.0/AirportItlwm_v2.3.0_stable_Monterey.kext.zip",
            "AirportItlwm.kext",
        )),
        "AirportItlwm_Ventura.kext" => Some((
            "AirportItlwm_v2.3.0_stable_Ventura.kext.zip",
            "https://github.com/OpenIntelWireless/itlwm/releases/download/v2.3.0/AirportItlwm_v2.3.0_stable_Ventura.kext.zip",
            "AirportItlwm.kext",
        )),
        "AirportItlwm_Sonoma.kext" => Some((
            "AirportItlwm_v2.3.0_stable_Sonoma14.4.kext.zip",
            "https://github.com/OpenIntelWireless/itlwm/releases/download/v2.3.0/AirportItlwm_v2.3.0_stable_Sonoma14.4.kext.zip",
            "AirportItlwm.kext",
        )),
        "AirportItlwm.kext" => {
            let t = target_macos.to_lowercase();
            if t.contains("catalina") || t.contains("10.15") {
                kext_download_spec("AirportItlwm_Catalina.kext", target_macos)
            } else if t.contains("bigsur") || t.contains("11") {
                kext_download_spec("AirportItlwm_BigSur.kext", target_macos)
            } else if t.contains("monterey") || t.contains("12") {
                kext_download_spec("AirportItlwm_Monterey.kext", target_macos)
            } else if t.contains("ventura") || t.contains("13") {
                kext_download_spec("AirportItlwm_Ventura.kext", target_macos)
            } else {
                kext_download_spec("AirportItlwm_Sonoma.kext", target_macos)
            }
        }
        "Lilu.kext" => Some((
            "Lilu-1.7.0-RELEASE.zip",
            "https://github.com/acidanthera/Lilu/releases/download/1.7.0/Lilu-1.7.0-RELEASE.zip",
            "Lilu.kext",
        )),
        "VirtualSMC.kext" => Some((
            "VirtualSMC-1.3.4-RELEASE.zip",
            "https://github.com/acidanthera/VirtualSMC/releases/download/1.3.4/VirtualSMC-1.3.4-RELEASE.zip",
            "VirtualSMC.kext",
        )),
        "SMCProcessor.kext" => Some((
            "VirtualSMC-1.3.4-RELEASE.zip",
            "https://github.com/acidanthera/VirtualSMC/releases/download/1.3.4/VirtualSMC-1.3.4-RELEASE.zip",
            "SMCProcessor.kext",
        )),
        "SMCSuperIO.kext" => Some((
            "VirtualSMC-1.3.4-RELEASE.zip",
            "https://github.com/acidanthera/VirtualSMC/releases/download/1.3.4/VirtualSMC-1.3.4-RELEASE.zip",
            "SMCSuperIO.kext",
        )),
        "WhateverGreen.kext" => Some((
            "WhateverGreen-1.6.9-RELEASE.zip",
            "https://github.com/acidanthera/WhateverGreen/releases/download/1.6.9/WhateverGreen-1.6.9-RELEASE.zip",
            "WhateverGreen.kext",
        )),
        "AppleALC.kext" => Some((
            "AppleALC-1.9.3-RELEASE.zip",
            "https://github.com/acidanthera/AppleALC/releases/download/1.9.3/AppleALC-1.9.3-RELEASE.zip",
            "AppleALC.kext",
        )),
        "IntelMausi.kext" => Some((
            "IntelMausi-1.0.8-RELEASE.zip",
            "https://github.com/acidanthera/IntelMausi/releases/download/1.0.8/IntelMausi-1.0.8-RELEASE.zip",
            "IntelMausi.kext",
        )),
        "AppleIGC.kext" => Some((
            "AppleIGC-1.9.zip",
            "https://github.com/SongXiaoXi/AppleIGC/releases/download/v1.9/AppleIGC.kext.zip",
            "AppleIGC.kext",
        )),
        "RealtekRTL8111.kext" => Some((
            "RealtekRTL8111-V2.4.2.zip",
            "https://github.com/Mieze/RTL8111_driver_for_OS_X/releases/download/2.4.2/RealtekRTL8111-V2.4.2.zip",
            "RealtekRTL8111.kext",
        )),
        "LucyRTL8125Ethernet.kext" => Some((
            "LucyRTL8125Ethernet-V1.1.0.zip",
            "https://github.com/Mieze/LucyRTL8125Ethernet/releases/download/1.1.0/LucyRTL8125Ethernet-V1.1.0.zip",
            "LucyRTL8125Ethernet.kext",
        )),
        "NVMeFix.kext" => Some((
            "NVMeFix-1.1.2-RELEASE.zip",
            "https://github.com/acidanthera/NVMeFix/releases/download/1.1.2/NVMeFix-1.1.2-RELEASE.zip",
            "NVMeFix.kext",
        )),
        "RestrictEvents.kext" => Some((
            "RestrictEvents-1.1.5-RELEASE.zip",
            "https://github.com/acidanthera/RestrictEvents/releases/download/1.1.5/RestrictEvents-1.1.5-RELEASE.zip",
            "RestrictEvents.kext",
        )),
        "itlwm.kext" => Some((
            "itlwm_v2.3.0_stable.kext.zip",
            "https://github.com/OpenIntelWireless/itlwm/releases/download/v2.3.0/itlwm_v2.3.0_stable.kext.zip",
            "itlwm.kext",
        )),
        "IntelBluetoothFirmware.kext" => Some((
            "IntelBluetooth-v2.4.0.zip",
            "https://github.com/OpenIntelWireless/IntelBluetoothFirmware/releases/download/v2.4.0/IntelBluetooth-v2.4.0.zip",
            "IntelBluetoothFirmware.kext",
        )),
        "IntelBTPatcher.kext" => Some((
            "IntelBluetooth-v2.4.0.zip",
            "https://github.com/OpenIntelWireless/IntelBluetoothFirmware/releases/download/v2.4.0/IntelBluetooth-v2.4.0.zip",
            "IntelBTPatcher.kext",
        )),
        "IntelBluetoothInjector.kext" => Some((
            "IntelBluetooth-v2.4.0.zip",
            "https://github.com/OpenIntelWireless/IntelBluetoothFirmware/releases/download/v2.4.0/IntelBluetooth-v2.4.0.zip",
            "IntelBluetoothInjector.kext",
        )),
        "BlueToolFixup.kext" => Some((
            "BrcmPatchRAM-2.6.9-RELEASE.zip",
            "https://github.com/acidanthera/BrcmPatchRAM/releases/download/2.6.9/BrcmPatchRAM-2.6.9-RELEASE.zip",
            "BlueToolFixup.kext",
        )),
        "USBInjectAll.kext" => Some((
            "USBInjectAll-0.7.6-RELEASE.zip",
            "https://github.com/Sniki/OS-X-USB-Inject-All/releases/download/v0.7.6/USBInjectAll-0.7.6-RELEASE.zip",
            "USBInjectAll.kext",
        )),
        "USBToolBox.kext" => Some((
            "USBToolBox-1.1.1-RELEASE.zip",
            "https://github.com/USBToolBox/kext/releases/download/1.1.1/USBToolBox-1.1.1-RELEASE.zip",
            "USBToolBox.kext",
        )),
        _ => None,
    }
}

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenCoreCacheSummary {
    pub cache_root: String,
    pub oc_version: String,
    pub ocvalidate_path: Option<String>,
    #[serde(default)]
    pub macserial_path: Option<String>,
    pub files_extracted: usize,
}

/// How a download is checked. The strongest check its publisher makes possible is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Checksum {
    Sha256(&'static str),
    /// Git's own ID for the contents of a file in a repository.
    Git(&'static str),
    /// The publisher gives no checksum. The exact size, together with the checksums inside every ZIP
    /// file, still catches a damaged or incomplete download, but not a deliberately changed one.
    Size(u64),
}

/// What GitHub published for each file this program downloads, by file name.
const CHECKSUMS: &[(&str, Checksum)] = &[
    ("OpenCore-1.0.8-RELEASE.zip", Checksum::Sha256("2011e8b7216ecb2645d97ea710df965947edd406846e92050b9bc4190be6d27b")),
    ("AppleIGC.kext.zip", Checksum::Sha256("3398c5cf609b26be9485445c4f10fe2ef2c43554db1c25f406d8bc955c399466")),
    ("HfsPlus.efi", Checksum::Git("af9c51b69f53b108a3739ebc5db54e4376f39d5b")),
    ("SSDT-AWAC.aml", Checksum::Git("5189bf4d2c072f8fd62d0fd33953e073c0d4598b")),
    ("SSDT-EC-USBX-DESKTOP.aml", Checksum::Git("fc27e3a3b380d75eea917fde35a364422ff4f096")),
    ("SSDT-PLUG-DRTNIA.aml", Checksum::Git("baafa9c0c4c8fbe03a9821fb97c17366dd40a9b8")),
    ("SSDT-PMC.aml", Checksum::Git("c0eb2a92bf436eea0c89d6b4f8a387d9be4e2f2a")),
    ("AirportItlwm_v2.3.0_stable_BigSur.kext.zip", Checksum::Size(15_112_575)),
    ("AirportItlwm_v2.3.0_stable_Catalina.kext.zip", Checksum::Size(15_112_618)),
    ("AirportItlwm_v2.3.0_stable_Monterey.kext.zip", Checksum::Size(15_112_645)),
    ("AirportItlwm_v2.3.0_stable_Sonoma14.4.kext.zip", Checksum::Size(15_120_597)),
    ("AirportItlwm_v2.3.0_stable_Ventura.kext.zip", Checksum::Size(15_110_181)),
    ("AppleALC-1.9.3-RELEASE.zip", Checksum::Size(3_711_684)),
    ("BrcmPatchRAM-2.6.9-RELEASE.zip", Checksum::Size(5_422_353)),
    ("IntelBluetooth-v2.4.0.zip", Checksum::Size(11_440_164)),
    ("IntelMausi-1.0.8-RELEASE.zip", Checksum::Size(869_695)),
    ("Lilu-1.7.0-RELEASE.zip", Checksum::Size(781_849)),
    ("LucyRTL8125Ethernet-V1.1.0.zip", Checksum::Size(141_676)),
    ("NVMeFix-1.1.2-RELEASE.zip", Checksum::Size(108_132)),
    ("RealtekRTL8111-V2.4.2.zip", Checksum::Size(301_740)),
    ("RestrictEvents-1.1.5-RELEASE.zip", Checksum::Size(106_640)),
    ("USBInjectAll-0.7.6-RELEASE.zip", Checksum::Size(72_062)),
    ("USBToolBox-1.1.1-RELEASE.zip", Checksum::Size(58_429)),
    ("VirtualSMC-1.3.4-RELEASE.zip", Checksum::Size(1_310_887)),
    ("WhateverGreen-1.6.9-RELEASE.zip", Checksum::Size(571_699)),
    ("itlwm_v2.3.0_stable.kext.zip", Checksum::Size(15_094_333)),
];

fn checksum_for(url: &str) -> Option<Checksum> {
    let name = url.rsplit('/').next()?;
    CHECKSUMS.iter().find(|(file, _)| *file == name).map(|(_, sum)| *sum)
}

fn check_download(path: &Path, expected: Checksum) -> Result<()> {
    let bytes = std::fs::read(path)?;
    let hex = |digest: &[u8]| digest.iter().map(|b| format!("{:02x}", b)).collect::<String>();
    let matches = match expected {
        Checksum::Sha256(sum) => hex(&Sha256::digest(&bytes)) == sum,
        Checksum::Git(id) => {
            let mut hasher = Sha1::new();
            hasher.update(format!("blob {}\0", bytes.len()));
            hasher.update(&bytes);
            hex(&hasher.finalize()) == id
        }
        Checksum::Size(size) => bytes.len() as u64 == size,
    };
    if !matches {
        bail!("The downloaded file isn't the one that was published. It may be damaged or have been changed");
    }
    Ok(())
}

/// Make sure `dest` holds the file from `url`, downloading it if it's missing or damaged.
fn ensure_download(url: &str, dest: &Path) -> Result<()> {
    let expected = checksum_for(url).with_context(|| format!("There is no checksum on record for {}", url))?;
    if check_download(dest, expected).is_ok() {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut partial = dest.as_os_str().to_os_string();
    partial.push(".partial");
    let source = Source { url, headers: &[("User-Agent", "OpenDarwinBoot")] };
    download_checked(source, Path::new(&partial), dest, |path| check_download(path, expected), &mut |_, _| {})
}

/// Run `use_zip` on a downloaded archive. If the saved copy is damaged, download it once more.
fn with_zip<T>(url: &str, zip_path: &Path, use_zip: impl Fn(&Path) -> Result<T>) -> Result<T> {
    ensure_download(url, zip_path)?;
    use_zip(zip_path).or_else(|_| {
        std::fs::remove_file(zip_path)?;
        ensure_download(url, zip_path)?;
        use_zip(zip_path)
    })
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
    let macserial_path = oc_dir.join(ocvalidate_rel.replace("ocvalidate", "macserial"));

    let mut extracted = 0usize;
    if !oc_efi.exists() || !ocval_path.exists() || !macserial_path.exists() {
        std::fs::create_dir_all(&oc_dir)?;
        let zip_path = cache_dir.join("OpenCore-1.0.8-RELEASE.zip");
        extracted = with_zip(OPENCORE_1_0_8_URL, &zip_path, |zip| extract_opencore(zip, &oc_dir))
            .context("Couldn't get OpenCore. Check your internet connection and try again")?;
    }

    #[cfg(unix)]
    for tool in [&ocval_path, &macserial_path] {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(tool) {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(tool, perms);
        }
    }

    let existing = |p: &Path| p.exists().then(|| p.display().to_string());
    Ok(OpenCoreCacheSummary {
        cache_root: oc_dir.display().to_string(),
        oc_version: "1.0.8".to_string(),
        ocvalidate_path: existing(&ocval_path),
        macserial_path: existing(&macserial_path),
        files_extracted: extracted,
    })
}

fn extract_opencore(zip_path: &Path, oc_dir: &Path) -> Result<usize> {
    let mut extracted = 0usize;
    {
        let file = File::open(zip_path)?;
        let mut archive = ZipArchive::new(file)?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let Some(enclosed) = entry.enclosed_name() else {
                continue;
            };
            let rel_str = enclosed.to_string_lossy().replace('\\', "/");
            if !(rel_str.starts_with("X64/EFI/") || rel_str.starts_with("Utilities/ocvalidate/")
                || rel_str.starts_with("Utilities/macserial/"))
            {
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

    Ok(extracted)
}

/// Extract a named `.kext` bundle (`inner_kext_name`) from a cached release zip into `kexts_dir/<dest_kext_name>`.
/// Skips `__MACOSX/` and `Debug/` directories when a `Release/` or top-level bundle exists.
fn extract_kext_from_zip(
    zip_path: &Path,
    inner_kext_name: &str,
    dest_kext_name: &str,
    dest_kexts_dir: &Path,
) -> Result<bool> {
    let file = File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)?;
    let needle = format!("{}/", inner_kext_name);

    // Find best matching prefix for `<kext_name>/` inside the zip (prefer Release/ or shortest path, ignore __MACOSX and Debug)
    let mut best_prefix: Option<String> = None;
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let raw_name = entry.name().replace('\\', "/");
        if raw_name.starts_with("__MACOSX/") || raw_name.contains("/__MACOSX/") {
            continue;
        }
        if let Some(pos) = raw_name.find(&needle) {
            // Ensure kext_name is a full path segment (start of string or preceded by '/')
            if pos > 0 && !raw_name[..pos].ends_with('/') {
                continue;
            }
            // Skip nested PlugIns copies when searching for top-level kext
            let before = &raw_name[..pos];
            if before.contains(".kext/") {
                continue;
            }
            let cand_prefix = format!("{}{}", before, needle);
            let is_debug = before.to_lowercase().contains("debug");
            let is_release = before.to_lowercase().contains("release");
            match &best_prefix {
                None => best_prefix = Some(cand_prefix),
                Some(cur) => {
                    let cur_debug = cur.to_lowercase().contains("debug");
                    let cur_release = cur.to_lowercase().contains("release");
                    if (cur_debug && !is_debug)
                        || (!cur_release && is_release)
                        || (cur_debug == is_debug && cur_release == is_release && cand_prefix.len() < cur.len())
                    {
                        best_prefix = Some(cand_prefix);
                    }
                }
            }
        }
    }

    let Some(prefix) = best_prefix else {
        return Ok(false);
    };

    let target_root = dest_kexts_dir.join(dest_kext_name);
    if target_root.exists() {
        let _ = std::fs::remove_dir_all(&target_root);
    }
    std::fs::create_dir_all(&target_root)?;

    let mut extracted_files = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let raw_name = entry.name().replace('\\', "/");
        if !raw_name.starts_with(&prefix) {
            continue;
        }
        let rel = &raw_name[prefix.len()..];
        if rel.is_empty() || rel.contains("..") {
            continue;
        }
        let out_path = target_root.join(rel);
        if entry.is_dir() || raw_name.ends_with('/') {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out_f = File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out_f)?;
            extracted_files += 1;
        }
    }
    Ok(extracted_files > 0)
}

fn b64_encode_u32_le(v: u32) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b = v.to_le_bytes();
    let mut out = String::with_capacity(8);
    out.push(TABLE[(b[0] >> 2) as usize] as char);
    out.push(TABLE[(((b[0] & 0x03) << 4) | (b[1] >> 4)) as usize] as char);
    out.push(TABLE[(((b[1] & 0x0F) << 2) | (b[2] >> 6)) as usize] as char);
    out.push(TABLE[(b[2] & 0x3F) as usize] as char);
    out.push(TABLE[(b[3] >> 2) as usize] as char);
    out.push(TABLE[((b[3] & 0x03) << 4) as usize] as char);
    out.push('=');
    out.push('=');
    out
}

/// Generate a spec-compliant codeless `UTBMap.kext/Contents/Info.plist` for `USBToolBox.kext`
/// mapping the exact live/standard USB ports (<= 15 ports) for this machine across all macOS versions.
fn generate_utbmap_kext(plan: &BuildPlan, kexts_dir: &Path) -> Result<()> {
    if plan.usb_port_map.is_empty() {
        return Ok(());
    }
    let contents_dir = kexts_dir.join("UTBMap.kext").join("Contents");
    std::fs::create_dir_all(&contents_dir)?;

    let max_port = plan
        .usb_port_map
        .iter()
        .map(|p| p.port_number)
        .max()
        .unwrap_or(15);
    let port_count_b64 = b64_encode_u32_le(max_port);

    let mut ports_xml = String::new();
    for p in &plan.usb_port_map {
        let port_b64 = b64_encode_u32_le(p.port_number);
        let safe_comment = p.comment.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        ports_xml.push_str(&format!(
            "\t\t\t\t\t<key>{name}</key>\n\t\t\t\t\t<dict>\n\t\t\t\t\t\t<key>Comment</key>\n\t\t\t\t\t\t<string>{comment}</string>\n\t\t\t\t\t\t<key>UsbConnector</key>\n\t\t\t\t\t\t<integer>{conn}</integer>\n\t\t\t\t\t\t<key>port</key>\n\t\t\t\t\t\t<data>{port_b64}</data>\n\t\t\t\t\t</dict>\n",
            name = p.name,
            comment = safe_comment,
            conn = p.usb_connector,
            port_b64 = port_b64,
        ));
    }

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>English</string>
	<key>CFBundleGetInfoString</key>
	<string>OpenDarwinBoot Auto-Generated USB Map</string>
	<key>CFBundleIdentifier</key>
	<string>com.dhinakg.USBToolBox.map</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>UTBMap</string>
	<key>CFBundlePackageType</key>
	<string>KEXT</string>
	<key>CFBundleShortVersionString</key>
	<string>1.1</string>
	<key>CFBundleSignature</key>
	<string>????</string>
	<key>CFBundleVersion</key>
	<string>1.1</string>
	<key>IOKitPersonalities</key>
	<dict>
		<key>XHC1</key>
		<dict>
			<key>CFBundleIdentifier</key>
			<string>com.dhinakg.USBToolBox.kext</string>
			<key>IOClass</key>
			<string>USBToolBox</string>
			<key>IOMatchCategory</key>
			<string>USBToolBox</string>
			<key>IOPCIClassMatch</key>
			<string>0x0c030000&amp;0xffff0000</string>
			<key>IOProviderClass</key>
			<string>IOPCIDevice</string>
			<key>IOProviderMergeProperties</key>
			<dict>
				<key>port-count</key>
				<data>{port_count_b64}</data>
				<key>ports</key>
				<dict>
{ports_xml}				</dict>
			</dict>
		</dict>
	</dict>
	<key>OSBundleLibraries</key>
	<dict>
		<key>com.dhinakg.USBToolBox.kext</key>
		<string>1.0.0</string>
	</dict>
	<key>OSBundleRequired</key>
	<string>Root</string>
</dict>
</plist>
"#,
        port_count_b64 = port_count_b64,
        ports_xml = ports_xml,
    );

    std::fs::write(contents_dir.join("Info.plist"), plist)?;
    Ok(())
}

/// Download (if not cached) and unpack all required kexts into `kexts_dir`.
/// Returns the ones that couldn't be added, with the reason for each.
fn ensure_and_stage_kexts(
    required_kexts: &[String],
    target_macos: &str,
    cache_dir: &Path,
    kexts_dir: &Path,
) -> Vec<MissingPart> {
    let kext_cache = cache_dir.join("kexts");
    let mut missing = Vec::new();
    for kext in required_kexts {
        if kext == "UTBMap.kext" {
            continue; // Generated locally from live host USB port map
        }
        let mut skip = |reason: String| missing.push(MissingPart { name: kext.clone(), reason });
        let Some((zip_name, url, inner_name)) = kext_download_spec(kext, target_macos) else {
            skip("there is no public download for it, so it has to be added by hand".to_string());
            continue;
        };
        match with_zip(url, &kext_cache.join(zip_name), |zip| {
            extract_kext_from_zip(zip, inner_name, kext, kexts_dir)
        }) {
            Ok(true) => {}
            Ok(false) => skip(format!("{} doesn't contain it", zip_name)),
            Err(e) => skip(format!("{:#}", e)),
        }
    }
    missing
}

/// Inspect a staged `.kext` directory to find its actual `ExecutablePath` (or empty string for plist-only injectors).
fn detect_kext_executable_path(kext_dir: &Path, kext_name: &str) -> String {
    let macos_dir = kext_dir.join("Contents/MacOS");
    if !macos_dir.exists() {
        return String::new();
    }
    let stem = kext_name.trim_end_matches(".kext");
    if macos_dir.join(stem).is_file() {
        return format!("Contents/MacOS/{}", stem);
    }
    if let Ok(rd) = std::fs::read_dir(&macos_dir) {
        for e in rd.flatten() {
            if e.path().is_file() {
                return format!("Contents/MacOS/{}", e.file_name().to_string_lossy());
            }
        }
    }
    String::new()
}

/// The identity every build used to share. Only used when a unique one can't be made.
fn shared_identity(product: &str) -> Identity {
    let (serial, mlb, uuid) = match product {
        "MacPro7,1" => ("F5KZK0ZWP7QM", "F5K012304J9K3F71M", "A47B9C10-5E21-4D88-9012-7F3E218210DE"),
        "Macmini8,1" => ("C07YW0ZDJYVX", "C07924101J9KXPG1M", "8A1F4D20-7C11-4E9B-8120-5F3B2E9A8101"),
        "iMac19,1" => ("C02YW0ZDJV3Q", "C02924101CDLNV91M", "6B8E3A91-4C22-4B7A-9F11-3D28C1A41901"),
        "iMac20,1" => ("C02D40ZBPN5T", "C02031201J9PHC11M", "9D41C2B0-8E11-4F32-A192-5E10B9D72001"),
        _ => ("C02TM2ZBHX87", "C02717306J9JG361M", "007076A6-F2A2-4461-BBE5-BAD019F8025A"),
    };
    Identity {
        serial: serial.to_string(),
        mlb: mlb.to_string(),
        uuid: uuid.to_string(),
        rom: "ESIzRFVm".to_string(),
    }
}

/// Turn eight hex digits, as written in `BuildPlan::csr_active_config_hex`, into plist base64.
fn csr_base64(hex: &str) -> Result<String> {
    let bytes = (hex.len() == 8)
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
        .with_context(|| format!("'{}' isn't a valid csr-active-config value", hex))?;
    Ok(b64_encode_u32_le(bytes.swap_bytes()))
}

fn plist_bool(v: bool) -> &'static str {
    if v { "<true/>" } else { "<false/>" }
}

fn kext_kernel_bounds(kext: &str) -> (&'static str, &'static str) {
    // Returns (MinKernel, MaxKernel) so dual-kernel upgrade EFIs seamlessly span Catalina -> Ventura/Sonoma/Sequoia!
    match kext {
        "AirportItlwm_Catalina.kext" => ("19.0.0", "19.99.99"),
        "AirportItlwm_BigSur.kext" => ("20.0.0", "20.99.99"),
        "AirportItlwm_Monterey.kext" => ("21.0.0", "21.99.99"),
        "AirportItlwm_Ventura.kext" => ("22.0.0", "22.99.99"),
        "AirportItlwm_Sonoma.kext" => ("23.0.0", "23.99.99"),
        "IntelBluetoothInjector.kext" => ("19.0.0", "20.99.99"),
        "BlueToolFixup.kext" | "IntelBTPatcher.kext" => ("21.0.0", ""),
        _ => ("", ""),
    }
}

/// Generate a full OpenCore 1.0.8 schema-compliant config.plist.
pub fn generate_config_plist_xml(
    plan: &BuildPlan,
    available_kexts: &HashSet<String>,
    kext_exec_paths: &HashMap<String, String>,
    available_drivers: &HashSet<String>,
    available_ssdts: &HashSet<String>,
    identity: &Identity,
) -> Result<String> {
    let mut acpi_add = String::new();
    for ssdt in plan.required_ssdt_patches.iter().filter(|s| available_ssdts.contains(*s)) {
        acpi_add.push_str(&format!(
            "      <dict>\n        <key>Comment</key>\n        <string>{0}</string>\n        <key>Enabled</key>\n        <true/>\n        <key>Path</key>\n        <string>{0}</string>\n      </dict>\n",
            ssdt
        ));
    }

    // Strict OpenCore load order: Lilu -> VirtualSMC -> SMC plugins -> WhateverGreen/AppleALC/RestrictEvents -> Rest
    let mut sorted_kexts: Vec<String> = plan.required_kexts.clone();
    sorted_kexts.sort_by_key(|k| match k.as_str() {
        "Lilu.kext" => (0, k.clone()),
        "VirtualSMC.kext" => (1, k.clone()),
        "SMCProcessor.kext" | "SMCSuperIO.kext" => (2, k.clone()),
        "WhateverGreen.kext" | "AppleALC.kext" | "RestrictEvents.kext" => (3, k.clone()),
        "BlueToolFixup.kext" => (4, k.clone()),
        "IntelBluetoothFirmware.kext" => (5, k.clone()),
        "IntelBTPatcher.kext" | "IntelBluetoothInjector.kext" => (6, k.clone()),
        "USBToolBox.kext" => (7, k.clone()),
        "UTBMap.kext" => (8, k.clone()),
        _ => (9, k.clone()),
    });

    let mut kext_add = String::new();
    for kext in &sorted_kexts {
        // Only emit kext entries that actually exist in EFI/OC/Kexts (prevents OpenCore boot crash!)
        if !available_kexts.contains(kext) {
            continue;
        }
        let exec_path = kext_exec_paths
            .get(kext)
            .cloned()
            .unwrap_or_else(|| format!("Contents/MacOS/{}", kext.trim_end_matches(".kext")));
        let (min_kern, max_kern) = kext_kernel_bounds(kext);
        kext_add.push_str(&format!(
            "      <dict>\n        <key>Arch</key>\n        <string>x86_64</string>\n        <key>BundlePath</key>\n        <string>{0}</string>\n        <key>Comment</key>\n        <string>{0}</string>\n        <key>Enabled</key>\n        <true/>\n        <key>ExecutablePath</key>\n        <string>{1}</string>\n        <key>MaxKernel</key>\n        <string>{3}</string>\n        <key>MinKernel</key>\n        <string>{2}</string>\n        <key>PlistPath</key>\n        <string>Contents/Info.plist</string>\n      </dict>\n",
            kext, exec_path, min_kern, max_kern
        ));
    }

    let mut dev_props_xml = String::new();
    if plan.device_properties.is_empty() {
        dev_props_xml.push_str("    <key>Add</key><dict/>\n");
    } else {
        dev_props_xml.push_str("    <key>Add</key>\n    <dict>\n");
        for blk in &plan.device_properties {
            dev_props_xml.push_str(&format!("      <key>{}</key>\n      <dict>\n", blk.pci_path));
            for prop in &blk.properties {
                let tag = match prop.value_type.as_str() {
                    "data" => "data",
                    "integer" => "integer",
                    _ => "string",
                };
                dev_props_xml.push_str(&format!(
                    "        <key>{}</key><{}>{}</{}>\n",
                    prop.key, tag, prop.value, tag
                ));
            }
            dev_props_xml.push_str("      </dict>\n");
        }
        dev_props_xml.push_str("    </dict>\n");
    }

    let mut drivers_xml = String::new();
    for drv in ["OpenRuntime.efi", "HfsPlus.efi", "ResetNvramEntry.efi"] {
        if available_drivers.is_empty() || available_drivers.contains(drv) {
            drivers_xml.push_str(&format!(
                "      <dict>\n        <key>Arguments</key><string></string>\n        <key>Comment</key><string>{0}</string>\n        <key>Enabled</key><true/>\n        <key>HideVerbose</key><false/>\n        <key>LoadEarly</key><false/>\n        <key>Path</key><string>{0}</string>\n      </dict>\n",
                drv
            ));
        }
    }

    let has_airport_itlwm = available_kexts.contains("AirportItlwm_Catalina.kext")
        || available_kexts.contains("AirportItlwm.kext");
    // Always keep SecureBootModel=Disabled to prevent UEFI NVRAM bootstrap halts on Z390/desktop boards
    // ("Failed to bootstrap SB NVRAM values - Invalid Parameter"); rely on Kernel->Force for IO80211Family!
    let secure_boot_model = "Disabled";

    // On macOS 10.15 Catalina (and Recovery/prelinkedkernel boots), AirportItlwm.kext requires
    // IONetworkingFamily, corecapture, and IO80211Family to be force-loaded from /S/L/E so the
    // native Apple Wi-Fi stack initializes cleanly for any Intel Wi-Fi card (AC-9560, AX200/201/210, etc.).
    let kernel_force_xml = if has_airport_itlwm {
        r#"    <key>Force</key>
    <array>
      <dict>
        <key>Arch</key><string>x86_64</string>
        <key>BundlePath</key><string>System/Library/Extensions/IONetworkingFamily.kext</string>
        <key>Comment</key><string>Force-load IONetworkingFamily for AirportItlwm on Catalina</string>
        <key>Enabled</key><true/>
        <key>ExecutablePath</key><string>Contents/MacOS/IONetworkingFamily</string>
        <key>Identifier</key><string>com.apple.iokit.IONetworkingFamily</string>
        <key>MaxKernel</key><string>19.99.99</string>
        <key>MinKernel</key><string>19.0.0</string>
        <key>PlistPath</key><string>Contents/Info.plist</string>
      </dict>
      <dict>
        <key>Arch</key><string>x86_64</string>
        <key>BundlePath</key><string>System/Library/Extensions/corecapture.kext</string>
        <key>Comment</key><string>Force-load corecapture for IO80211Family / AirportItlwm on Catalina</string>
        <key>Enabled</key><true/>
        <key>ExecutablePath</key><string>Contents/MacOS/corecapture</string>
        <key>Identifier</key><string>com.apple.driver.corecapture</string>
        <key>MaxKernel</key><string>19.99.99</string>
        <key>MinKernel</key><string>19.0.0</string>
        <key>PlistPath</key><string>Contents/Info.plist</string>
      </dict>
      <dict>
        <key>Arch</key><string>x86_64</string>
        <key>BundlePath</key><string>System/Library/Extensions/IO80211Family.kext</string>
        <key>Comment</key><string>Force-load IO80211Family for native Intel Wi-Fi (AirportItlwm) on Catalina</string>
        <key>Enabled</key><true/>
        <key>ExecutablePath</key><string>Contents/MacOS/IO80211Family</string>
        <key>Identifier</key><string>com.apple.iokit.IO80211Family</string>
        <key>MaxKernel</key><string>19.99.99</string>
        <key>MinKernel</key><string>19.0.0</string>
        <key>PlistPath</key><string>Contents/Info.plist</string>
      </dict>
    </array>"#
    } else {
        "    <key>Force</key><array/>"
    };

    // Presents an 11th-generation or newer processor as Comet Lake (CPUID leaf 1, EAX = 0x000A0655)
    let (cpuid_data, cpuid_mask) = if plan.spoof_comet_lake_cpuid {
        ("VQYKAAAAAAAAAAAAAAAAAA==", "/////wAAAAAAAAAAAAAAAA==")
    } else {
        ("", "")
    };
    let csr = csr_base64(&plan.csr_active_config_hex)?;
    let bq = &plan.booter_quirks;
    let kq = &plan.kernel_quirks;

    Ok(format!(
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
      <key>DevirtualiseMmio</key>{bq_devirt}
      <key>DisableSingleUser</key><false/>
      <key>DisableVariableWrite</key><false/>
      <key>DiscardHibernateMap</key><false/>
      <key>EnableSafeModeSlide</key><true/>
      <key>EnableWriteUnprotector</key>{bq_write_unprot}
      <key>FixupAppleEfiImages</key><false/>
      <key>ForceBooterSignature</key><false/>
      <key>ForceExitBootServices</key><false/>
      <key>ProtectMemoryRegions</key><false/>
      <key>ProtectSecureBoot</key><false/>
      <key>ProtectUefiServices</key>{bq_prot_uefi}
      <key>ProvideCustomSlide</key><true/>
      <key>ProvideMaxSlide</key><integer>0</integer>
      <key>RebuildAppleMemoryMap</key>{bq_rebuild_mm}
      <key>ResizeAppleGpuBars</key><integer>-1</integer>
      <key>SetupVirtualMap</key>{bq_setup_vm}
      <key>SignalAppleOS</key><false/>
      <key>SyncRuntimePermissions</key>{bq_sync_rt}
    </dict>
  </dict>
  <key>DeviceProperties</key>
  <dict>
{dev_props_xml}    <key>Delete</key><dict/>
  </dict>
  <key>Kernel</key>
  <dict>
    <key>Add</key>
    <array>
{kext_add}    </array>
    <key>Block</key><array/>
    <key>Emulate</key>
    <dict>
      <key>Cpuid1Data</key><data>{cpuid_data}</data>
      <key>Cpuid1Mask</key><data>{cpuid_mask}</data>
      <key>DummyPowerManagement</key><false/>
      <key>MaxKernel</key><string></string>
      <key>MinKernel</key><string></string>
    </dict>
{kernel_force_xml}
    <key>Patch</key><array/>
    <key>Quirks</key>
    <dict>
      <key>AppleCpuPmCfgLock</key><false/>
      <key>AppleXcpmCfgLock</key>{kq_xcpm}
      <key>AppleXcpmExtraMsrs</key><false/>
      <key>AppleXcpmForceBoost</key><false/>
      <key>CustomPciSerialDevice</key><false/>
      <key>CustomSMBIOSGuid</key><false/>
      <key>DisableIoMapper</key>{kq_iomapper}
      <key>DisableIoMapperMapping</key><false/>
      <key>DisableLinkeditJettison</key><true/>
      <key>DisableRtcChecksum</key><false/>
      <key>ExtendBTFeatureFlags</key><false/>
      <key>ExternalDiskIcons</key><false/>
      <key>ForceAquantiaEthernet</key>{kq_aquantia}
      <key>ForceSecureBootScheme</key><false/>
      <key>IncreasePciBarSize</key><false/>
      <key>LapicKernelPanic</key><false/>
      <key>LegacyCommpage</key><false/>
      <key>PanicNoKextDump</key>{kq_panic}
      <key>PowerTimeoutKernelPanic</key>{kq_power_timeout}
      <key>ProvideCurrentCpuInfo</key><true/>
      <key>SetApfsTrimTimeout</key><integer>0</integer>
      <key>ThirdPartyDrives</key>{kq_third_party}
      <key>XhciPortLimit</key>{kq_xhci}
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
      <key>Timeout</key><integer>8</integer>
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
      <key>Target</key><integer>67</integer>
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
      <key>SecureBootModel</key><string>{secure_boot_model}</string>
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
        <key>csr-active-config</key><data>{csr}</data>
        <key>prev-lang:kbd</key><string>en-US:0</string>
        <key>run-efi-updater</key><string>No</string>
      </dict>
    </dict>
    <key>Delete</key>
    <dict>
      <key>4D1EDE05-38C7-4A6A-9CC6-4BCCA8B38C14</key>
      <array>
        <string>DefaultBackgroundColor</string>
        <string>BridgeOSHardwareModel</string>
      </array>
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
      <key>AdviseFeatures</key><true/>
      <key>MaxBIOSVersion</key><false/>
      <key>MLB</key><string>{mlb}</string>
      <key>ProcessorType</key><integer>0</integer>
      <key>ROM</key><data>{rom}</data>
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
{drivers_xml}    </array>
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
      <key>ReleaseUsbOwnership</key><true/>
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
        bq_devirt = plist_bool(bq.devirtualise_mmio),
        bq_write_unprot = plist_bool(bq.enable_write_unprotector),
        bq_prot_uefi = plist_bool(bq.protect_uefi_services),
        bq_rebuild_mm = plist_bool(bq.rebuild_apple_memory_map),
        bq_setup_vm = plist_bool(bq.setup_virtual_map),
        bq_sync_rt = plist_bool(bq.sync_runtime_permissions),
        dev_props_xml = dev_props_xml,
        kext_add = kext_add,
        kernel_force_xml = kernel_force_xml,
        kq_xcpm = plist_bool(kq.apple_xcpm_cfg_lock),
        kq_iomapper = plist_bool(kq.disable_io_mapper),
        kq_aquantia = plist_bool(kq.force_aquantia_ethernet),
        kq_panic = plist_bool(kq.panic_no_kext_dump),
        kq_power_timeout = plist_bool(kq.power_timeout_kernel_panic),
        kq_third_party = plist_bool(kq.third_party_drives),
        kq_xhci = plist_bool(kq.xhci_port_limit),
        secure_boot_model = secure_boot_model,
        drivers_xml = drivers_xml,
        boot_args = plan.boot_args,
        smbios = plan.recommended_smbios,
        cpuid_data = cpuid_data,
        cpuid_mask = cpuid_mask,
        csr = csr,
        serial = identity.serial,
        mlb = identity.mlb,
        uuid = identity.uuid,
        rom = identity.rom,
    ))
}

/// Something the plan asked for that isn't in the finished EFI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingPart {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SynthSummary {
    pub efi_root: String,
    pub config_plist_path: String,
    pub generated_acpi_tables: Vec<String>,
    pub opencore_binaries_bundled: bool,
    pub ocvalidate_passed: Option<bool>,
    pub ocvalidate_output: Option<String>,
    #[serde(default)]
    pub bundled_kexts: Vec<String>,
    #[serde(default)]
    pub bundled_drivers: Vec<String>,
    /// Parts of the plan that aren't in this EFI.
    #[serde(default)]
    pub missing: Vec<MissingPart>,
    /// Things worth telling the user, besides missing parts.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Build a complete `EFI` folder in `out_dir`.
///
/// Without `opencore_cache_dir` nothing is downloaded and only the configuration is written. With
/// it, the build fails if a part macOS can't start without is unavailable, and anything less
/// important that's left out is listed in the summary.
///
/// `installed_config` is the text of the `config.plist` this build will replace, if any. Its Mac
/// identity is kept so the computer doesn't look like a new Mac to Apple's services.
pub fn synthesize_efi_bundle(
    plan: &BuildPlan,
    out_dir: &Path,
    opencore_cache_dir: Option<&Path>,
    installed_config: Option<&str>,
) -> Result<SynthSummary> {
    let efi_root = out_dir.join("EFI");
    let oc_dir = efi_root.join("OC");
    let acpi_dir = oc_dir.join("ACPI");
    let kexts_dir = oc_dir.join("Kexts");
    let drivers_dir = oc_dir.join("Drivers");
    let boot_dir = efi_root.join("BOOT");

    // Clear out files from earlier builds, which may have been for another macOS version
    for d in [&acpi_dir, &kexts_dir, &drivers_dir] {
        if d.exists() {
            std::fs::remove_dir_all(d)
                .with_context(|| format!("Can't clear {} from the last build", d.display()))?;
        }
    }
    for d in [&acpi_dir, &kexts_dir, &drivers_dir, &boot_dir] {
        std::fs::create_dir_all(d)?;
    }

    // 1. Stage real Dortania precompiled ACPI SSDTs
    let mut missing: Vec<MissingPart> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut generated_acpi = Vec::new();
    for ssdt in &plan.required_ssdt_patches {
        let Some(cache) = opencore_cache_dir else {
            missing.push(MissingPart {
                name: ssdt.clone(),
                reason: "downloads are turned off for this build".to_string(),
            });
            continue;
        };
        let bytes = fetch_ssdt(ssdt, &cache.join("ssdts"))
            .with_context(|| format!("Couldn't get {}, which macOS needs to start", ssdt))?;
        std::fs::write(acpi_dir.join(ssdt), &bytes)?;
        generated_acpi.push(ssdt.clone());
    }

    // 2. Stage OpenCore 1.0.8 binaries, HfsPlus.efi, and all required hardware kexts
    let mut oc_bundled = false;
    let mut ocval_bin: Option<PathBuf> = None;
    let mut macserial_bin: Option<PathBuf> = None;
    let mut available_drivers = HashSet::new();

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
                    available_drivers.insert(drv.to_string());
                }
            }
            oc_bundled = true;
        } else {
            bail!("The OpenCore download is incomplete. Delete {} and build again.", cache_info.cache_root);
        }
        // Cache and copy HfsPlus.efi
        let hfs_cached = cache.join("HfsPlus.efi");
        match ensure_download(HFSPLUS_EFI_URL, &hfs_cached) {
            Ok(()) => {
                std::fs::copy(&hfs_cached, drivers_dir.join("HfsPlus.efi"))?;
                available_drivers.insert("HfsPlus.efi".to_string());
            }
            Err(e) => missing.push(MissingPart {
                name: "HfsPlus.efi".to_string(),
                reason: format!("{:#}. macOS Recovery won't appear in the boot menu without it", e),
            }),
        }
        // Download & stage all required kexts from verified release URLs (OS-matched for AirportItlwm)
        let absent = ensure_and_stage_kexts(&plan.required_kexts, &plan.target_macos, cache, &kexts_dir);
        if let Some(part) = absent.iter().find(|p| ["Lilu.kext", "VirtualSMC.kext"].contains(&p.name.as_str())) {
            bail!("Couldn't get {}, which macOS needs to start: {}", part.name, part.reason);
        }
        missing.extend(absent);
        ocval_bin = cache_info.ocvalidate_path.map(PathBuf::from);
        macserial_bin = cache_info.macserial_path.map(PathBuf::from);
    }

    let identity = if plan.genuine_mac {
        Identity::keep_original()
    } else if let Some(kept) = installed_config.and_then(|xml| Identity::from_config(xml, &plan.recommended_smbios)) {
        kept
    } else {
        identity::load_or_create(out_dir, &plan.recommended_smbios, macserial_bin.as_deref()).unwrap_or_else(|e| {
            warnings.push(format!("Couldn't make a serial number for this PC: {:#}.", e));
            shared_identity(&plan.recommended_smbios)
        })
    };
    if identity.is_shared() {
        warnings.push(
            "This EFI uses a serial number that other OpenDarwinBoot builds share. Give it its own before signing in to iMessage or FaceTime."
                .to_string(),
        );
    }

    // Generate hardware-matched codeless UTBMap.kext if required by the plan
    if plan.required_kexts.iter().any(|k| k == "UTBMap.kext") {
        generate_utbmap_kext(plan, &kexts_dir)?;
    }

    // 3. Scan actual staged kexts & their real executable paths so config.plist never points to missing files
    let mut available_kexts = HashSet::new();
    let mut kext_exec_paths = HashMap::new();
    if let Ok(entries) = std::fs::read_dir(&kexts_dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".kext") && e.path().join("Contents/Info.plist").exists() {
                let exec = detect_kext_executable_path(&e.path(), &name);
                kext_exec_paths.insert(name.clone(), exec);
                available_kexts.insert(name);
            }
        }
    }

    let available_ssdts: HashSet<String> = generated_acpi.iter().cloned().collect();
    let cfg_xml = generate_config_plist_xml(
        plan,
        &available_kexts,
        &kext_exec_paths,
        &available_drivers,
        &available_ssdts,
        &identity,
    )?;
    let cfg_path = oc_dir.join("config.plist");
    std::fs::write(&cfg_path, cfg_xml)?;

    let (ocvalidate_passed, ocvalidate_output) = if let Some(val_bin) = ocval_bin {
        if val_bin.exists() {
            let mut cmd = Command::new(&val_bin);
            let out = odb_host::run(cmd.arg(&cfg_path), TOOL_LIMIT)?;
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

    let mut bundled_kexts: Vec<String> = available_kexts.into_iter().collect();
    bundled_kexts.sort();
    let mut bundled_drivers: Vec<String> = available_drivers.into_iter().collect();
    bundled_drivers.sort();

    Ok(SynthSummary {
        efi_root: efi_root.display().to_string(),
        config_plist_path: cfg_path.display().to_string(),
        generated_acpi_tables: generated_acpi,
        opencore_binaries_bundled: oc_bundled,
        ocvalidate_passed,
        ocvalidate_output,
        bundled_kexts,
        bundled_drivers,
        missing,
        warnings,
    })
}

/// Get one precompiled ACPI table, checking that it really is one.
fn fetch_ssdt(name: &str, cache: &Path) -> Result<Vec<u8>> {
    let url = dortania_ssdt_url(name).context("There is no download for it")?;
    let cached = cache.join(name);
    for attempt in 0..2 {
        ensure_download(url, &cached)?;
        let bytes = std::fs::read(&cached)?;
        if is_valid_ssdt(&bytes) {
            return Ok(bytes);
        }
        if attempt == 0 {
            std::fs::remove_file(&cached)?;
        }
    }
    bail!("The downloaded file isn't a valid ACPI table");
}

fn is_valid_ssdt(bytes: &[u8]) -> bool {
    bytes.len() > 36
        && &bytes[..4] == b"SSDT"
        && u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize == bytes.len()
        && bytes.iter().fold(0u8, |a, &b| a.wrapping_add(b)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_download_can_be_checked() {
        // Only the code above this module, because the text searched for would find itself
        let source = include_str!("lib.rs").split("mod tests {").next().unwrap();
        let urls: Vec<&str> = source.split('"').filter(|s| s.starts_with("https://github.com/")).collect();
        assert!(urls.len() > 25, "{}", urls.len());
        for url in urls {
            assert!(checksum_for(url).is_some(), "{url}");
        }
    }

    #[test]
    fn changed_downloads_are_rejected() {
        let path = std::env::temp_dir().join(format!("odb_checksum_{}", std::process::id()));
        // Known values for "hello\n": `sha256sum` and `git hash-object`
        let sums = [
            Checksum::Sha256("5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03"),
            Checksum::Git("ce013625030ba8dba906f756967f9e9ca394464a"),
            Checksum::Size(6),
        ];
        std::fs::write(&path, b"hello\n").unwrap();
        assert!(sums.iter().all(|sum| check_download(&path, *sum).is_ok()));
        std::fs::write(&path, b"hello").unwrap();
        assert!(sums.iter().all(|sum| check_download(&path, *sum).is_err()));
        std::fs::remove_file(&path).unwrap();
        assert!(sums.iter().all(|sum| check_download(&path, *sum).is_err()), "missing");
    }

    #[test]
    fn test_ssdt_checksum_validity() {
        let table = build_acpi_ssdt(b"SSDTTEST", b"\x10\x05_SB_");
        assert!(is_valid_ssdt(&table));

        let mut damaged = table.clone();
        damaged[40] ^= 0xFF;
        assert!(!is_valid_ssdt(&damaged));
        assert!(!is_valid_ssdt(&table[..table.len() - 1]));
        assert!(!is_valid_ssdt(&build_acpi_ssdt(b"SSDTTEST", b"")), "an empty table does nothing");
        assert!(!is_valid_ssdt(b"<html>404</html>"));
    }

    fn plan() -> BuildPlan {
        BuildPlan {
            target_macos: "ventura-13".to_string(),
            recommended_smbios: "Macmini8,1".to_string(),
            boot_args: "-v".to_string(),
            csr_active_config_hex: "03080000".to_string(),
            required_ssdt_patches: vec!["SSDT-AWAC.aml".to_string(), "SSDT-PMC.aml".to_string()],
            required_kexts: vec!["Lilu.kext".to_string(), "VirtualSMC.kext".to_string()],
            opencore_quirks: vec![],
            gpu_bindings: vec![],
            warnings_and_actions: vec![],
            device_properties: vec![],
            booter_quirks: Default::default(),
            kernel_quirks: Default::default(),
            hardware_compatibility: vec![],
            bios_checklist: vec![],
            usb_port_map: vec![],
            readiness: Default::default(),
            spoof_comet_lake_cpuid: false,
            genuine_mac: false,
        }
    }

    #[test]
    fn sip_setting_follows_the_plan() {
        assert_eq!(csr_base64("ef0f0000").unwrap(), "7w8AAA==");
        assert_eq!(csr_base64("03080000").unwrap(), "AwgAAA==");
        assert_eq!(csr_base64("00000000").unwrap(), "AAAAAA==");
        assert!(csr_base64("ef0f").is_err());
        assert!(csr_base64("zzzzzzzz").is_err());
    }

    #[test]
    fn config_lists_only_what_is_there() {
        let mut p = plan();
        let config = |p: &BuildPlan| {
            generate_config_plist_xml(
                p,
                &HashSet::from(["Lilu.kext".to_string()]),
                &HashMap::new(),
                &HashSet::from(["OpenRuntime.efi".to_string()]),
                &HashSet::from(["SSDT-AWAC.aml".to_string()]),
                &shared_identity("Macmini8,1"),
            )
            .unwrap()
        };
        let xml = config(&p);
        assert!(xml.contains("SSDT-AWAC.aml") && !xml.contains("SSDT-PMC.aml"));
        assert!(xml.contains("Lilu.kext") && !xml.contains("<string>VirtualSMC.kext</string>"));
        assert!(xml.contains("<key>csr-active-config</key><data>AwgAAA==</data>"));
        assert!(xml.contains("<key>Cpuid1Data</key><data></data>"));
        assert_eq!(Identity::from_config(&xml, "Macmini8,1"), Some(shared_identity("Macmini8,1")));

        p.spoof_comet_lake_cpuid = true;
        assert!(config(&p).contains("<key>Cpuid1Data</key><data>VQYKAAAAAAAAAAAAAAAAAA==</data>"));
    }

    #[test]
    fn an_offline_build_says_what_is_missing() {
        let dir = std::env::temp_dir().join(format!("odb_synth_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let stale = dir.join("EFI/OC/ACPI/SSDT-OLD.aml");
        std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
        std::fs::write(&stale, b"old").unwrap();

        let s = synthesize_efi_bundle(&plan(), &dir, None, None).unwrap();
        assert!(!stale.exists());
        assert!(s.generated_acpi_tables.is_empty());
        assert_eq!(s.missing.len(), 2);
        assert!(s.warnings.iter().any(|w| w.contains("share")), "a shared serial number is never silent");

        // An identity already on the drive is kept
        let xml = std::fs::read_to_string(&s.config_plist_path).unwrap().replace("C07YW0ZDJYVX", "C07MYOWNSERL");
        let s = synthesize_efi_bundle(&plan(), &dir, None, Some(&xml)).unwrap();
        assert!(std::fs::read_to_string(&s.config_plist_path).unwrap().contains("C07MYOWNSERL"));
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
