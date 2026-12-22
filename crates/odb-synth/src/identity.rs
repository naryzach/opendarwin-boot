//! The Mac identity (serial number, board serial, hardware UUID and ROM) written to `config.plist`.
//!
//! Every PC needs its own. Two machines sharing one can lock each other out of iMessage and
//! FaceTime, and a machine whose identity changes looks like a new Mac to Apple's services. So a
//! new identity is made once, saved next to the EFI output, and reused by later builds.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

const IDENTITY_FILE: &str = "smbios-identity.json";

/// Values that older versions of this tool gave to every build.
const SHARED_SERIALS: &[&str] = &["F5KZK0ZWP7QM", "C07YW0ZDJYVX", "C02YW0ZDJV3Q", "C02D40ZBPN5T", "C02TM2ZBHX87"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub serial: String,
    pub mlb: String,
    pub uuid: String,
    /// Base64 of six bytes.
    pub rom: String,
}

impl Identity {
    /// Tells OpenCore to keep the identity a genuine Mac already has.
    pub fn keep_original() -> Self {
        Self {
            serial: "OEM".to_string(),
            mlb: "OEM".to_string(),
            uuid: "OEM".to_string(),
            rom: "T0VN".to_string(), // "OEM"
        }
    }

    /// Whether this is one of the identities older versions put in every build.
    pub fn is_shared(&self) -> bool {
        SHARED_SERIALS.contains(&self.serial.as_str())
    }

    /// Read the identity from an existing `config.plist`, if it is for the same Mac model.
    pub fn from_config(xml: &str, model: &str) -> Option<Self> {
        let value = |key: &str, tag: &str| {
            let rest = xml.split_once(&format!("<key>{}</key>", key))?.1.trim_start();
            let text = rest.strip_prefix(&format!("<{}>", tag))?.split_once('<')?.0.trim();
            (!text.is_empty()).then(|| text.to_string())
        };
        if value("SystemProductName", "string")? != model {
            return None;
        }
        Some(Self {
            serial: value("SystemSerialNumber", "string")?,
            mlb: value("MLB", "string")?,
            uuid: value("SystemUUID", "string")?,
            rom: value("ROM", "data")?,
        })
    }
}

/// Random bytes from the operating system's hash seed.
fn random_bytes<const N: usize>() -> [u8; N] {
    use std::hash::{BuildHasher, Hasher};
    let mut out = [0u8; N];
    for chunk in out.chunks_mut(8) {
        let word = std::collections::hash_map::RandomState::new().build_hasher().finish().to_le_bytes();
        chunk.copy_from_slice(&word[..chunk.len()]);
    }
    out
}

fn random_uuid() -> String {
    let mut b = random_bytes::<16>();
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let hex: String = b.iter().map(|x| format!("{:02X}", x)).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// Six bytes in base64, shaped like a locally administered network address.
fn random_rom() -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut b = random_bytes::<6>();
    b[0] = (b[0] & 0xFC) | 0x02;
    b.chunks(3)
        .flat_map(|c| {
            let n = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
            [18, 12, 6, 0].map(|shift| TABLE[(n >> shift) as usize & 63] as char)
        })
        .collect()
}

/// Read `SERIAL | MLB` from macserial's output.
fn parse_macserial(text: &str) -> Option<(String, String)> {
    text.lines().find_map(|line| {
        let (serial, mlb) = line.split_once('|')?;
        let (serial, mlb) = (serial.trim(), mlb.trim());
        let plain = |s: &str| s.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        ((11..=12).contains(&serial.len()) && (13..=17).contains(&mlb.len()) && plain(serial) && plain(mlb))
            .then(|| (serial.to_string(), mlb.to_string()))
    })
}

/// Make a new identity with the `macserial` tool that ships with OpenCore.
fn generate(macserial: &Path, model: &str) -> Result<Identity> {
    let mut cmd = Command::new(macserial);
    cmd.args(["--generate", "--model", model, "--num", "1"]).stdin(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().context("Couldn't run macserial")?;
    let Some((serial, mlb)) = parse_macserial(&String::from_utf8_lossy(&out.stdout)) else {
        bail!("macserial gave no serial number for {}", model);
    };
    Ok(Identity { serial, mlb, uuid: random_uuid(), rom: random_rom() })
}

/// The saved identity for `model`, or a new one that is saved for next time.
pub fn load_or_create(dir: &Path, model: &str, macserial: Option<&Path>) -> Result<Identity> {
    let path = dir.join(IDENTITY_FILE);
    let mut saved: BTreeMap<String, Identity> = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .with_context(|| format!("{} is damaged. Fix or remove it to continue.", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Err(e) => return Err(e).with_context(|| format!("Can't read {}", path.display())),
    };
    if let Some(identity) = saved.get(model) {
        return Ok(identity.clone());
    }
    let tool = macserial.context("OpenCore's macserial tool isn't available")?;
    let identity = generate(tool, model)?;
    saved.insert(model.to_string(), identity.clone());
    std::fs::create_dir_all(dir)?;
    std::fs::write(&path, serde_json::to_string_pretty(&saved)?)
        .with_context(|| format!("Can't save {}", path.display()))?;
    Ok(identity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_values_are_well_formed_and_different() {
        let (a, b) = (random_uuid(), random_uuid());
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(a.as_bytes()[14], b'4');
        assert!(matches!(a.as_bytes()[19], b'8' | b'9' | b'A' | b'B'));

        let rom = random_rom();
        assert_eq!(rom.len(), 8);
        assert!(!rom.contains('='));
        assert_ne!(rom, random_rom());
    }

    #[test]
    fn macserial_output_is_checked() {
        assert_eq!(
            parse_macserial("C07ABCDEFGHJ | C07123456J9KXPG1M\n"),
            Some(("C07ABCDEFGHJ".to_string(), "C07123456J9KXPG1M".to_string()))
        );
        assert_eq!(parse_macserial("Unknown model | try again please\n"), None);
        assert_eq!(parse_macserial(""), None);
    }

    #[test]
    fn a_saved_identity_is_reused() {
        let dir = std::env::temp_dir().join(format!("odb_identity_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(load_or_create(&dir, "iMac20,1", None).is_err());

        let id = Identity {
            serial: "C02ABCDEFGHJ".to_string(),
            mlb: "C02123456J9PHC11M".to_string(),
            uuid: random_uuid(),
            rom: random_rom(),
        };
        let map = BTreeMap::from([("iMac20,1".to_string(), id.clone())]);
        std::fs::write(dir.join(IDENTITY_FILE), serde_json::to_string(&map).unwrap()).unwrap();
        assert_eq!(load_or_create(&dir, "iMac20,1", None).unwrap(), id);
        assert!(load_or_create(&dir, "MacPro7,1", None).is_err(), "identities belong to one model");

        // A damaged file is reported, never quietly replaced with a new identity
        std::fs::write(dir.join(IDENTITY_FILE), "{").unwrap();
        assert!(load_or_create(&dir, "iMac20,1", None).unwrap_err().to_string().contains("damaged"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_installed_identity_is_kept_for_the_same_model() {
        let xml = "<key>MLB</key><string>M1</string><key>ROM</key><data>ESIzRFVm</data>\
            <key>SystemProductName</key><string>Macmini8,1</string>\
            <key>SystemSerialNumber</key><string>C07YW0ZDJYVX</string><key>SystemUUID</key>\n<string>U1</string>";
        let id = Identity::from_config(xml, "Macmini8,1").unwrap();
        assert_eq!((id.mlb.as_str(), id.uuid.as_str(), id.rom.as_str()), ("M1", "U1", "ESIzRFVm"));
        assert!(id.is_shared());
        assert!(Identity::from_config(xml, "iMac20,1").is_none());
        assert!(Identity::from_config("<plist/>", "Macmini8,1").is_none());
    }
}
