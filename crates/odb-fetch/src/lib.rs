pub mod download;

use anyhow::{bail, Context, Result};
use download::{agent, download_checked, with_retries, Source};
use flate2::read::ZlibDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use num_bigint::BigUint;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Apple Chunklist Header magic ("CNKL" = 0x4C4B4E43 little-endian)
pub const CHUNKLIST_MAGIC: u32 = 0x4C4B4E43;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkRecord {
    pub index: usize,
    pub chunk_size: u32,
    pub sha256: [u8; 32],
    pub sha256_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunklistHeader {
    pub file_version: u8,
    pub chunk_method: u8,
    pub sig_method: u8,
    pub chunk_count: u64,
    pub chunks_offset: u64,
    pub sig_offset: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacRecoveryBoard {
    pub os_slug: &'static str,
    pub display_name: &'static str,
    pub board_id: &'static str,
    pub mlb: &'static str,
    pub os_type: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryAssetsInfo {
    pub os_slug: String,
    pub board_id: String,
    pub asset_url: String,
    pub asset_token: String,
    pub chunklist_url: String,
    pub chunklist_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadSummary {
    pub os_slug: String,
    pub dmg_path: String,
    pub chunklist_path: String,
    pub dmg_bytes: u64,
    pub verified_chunks: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwScanProduct {
    pub product_id: String,
    pub post_date: String,
    pub install_assistant_url: Option<String>,
    pub shared_support_url: Option<String>,
}

pub const RECOVERY_CATALOG: &[MacRecoveryBoard] = &[
    MacRecoveryBoard {
        os_slug: "high-sierra",
        display_name: "macOS High Sierra (10.13)",
        board_id: "Mac-7BA5B2D9E42DDD94",
        mlb: "00000000000J80300",
        os_type: "default",
    },
    MacRecoveryBoard {
        os_slug: "mojave",
        display_name: "macOS Mojave (10.14)",
        board_id: "Mac-7BA5B2DFE22DDD8C",
        mlb: "00000000000KXPG00",
        os_type: "default",
    },
    MacRecoveryBoard {
        os_slug: "catalina",
        display_name: "macOS Catalina (10.15)",
        board_id: "Mac-00BE6ED71E35EB86",
        mlb: "00000000000000000",
        os_type: "default",
    },
    MacRecoveryBoard {
        os_slug: "big-sur",
        display_name: "macOS Big Sur (11)",
        board_id: "Mac-2BD1B31983FE1663",
        mlb: "00000000000000000",
        os_type: "default",
    },
    MacRecoveryBoard {
        os_slug: "monterey",
        display_name: "macOS Monterey (12.7)",
        board_id: "Mac-E43C1C25D4880AD6",
        mlb: "00000000000000000",
        os_type: "default",
    },
    MacRecoveryBoard {
        os_slug: "ventura",
        display_name: "macOS Ventura (13.6)",
        board_id: "Mac-B4831CEBD52A0C4C",
        mlb: "00000000000000000",
        os_type: "default",
    },
    MacRecoveryBoard {
        os_slug: "sonoma",
        display_name: "macOS Sonoma (14)",
        board_id: "Mac-827FAC58A8FDFA22",
        mlb: "00000000000000000",
        os_type: "default",
    },
    MacRecoveryBoard {
        os_slug: "sequoia",
        display_name: "macOS Sequoia (15)",
        board_id: "Mac-7BA5B2D9E42DDD94",
        mlb: "00000000000000000",
        os_type: "default",
    },
    MacRecoveryBoard {
        os_slug: "tahoe",
        display_name: "macOS Tahoe (26)",
        board_id: "Mac-CFF7D910A743CAAF",
        mlb: "00000000000000000",
        os_type: "latest",
    },
];

pub fn lookup_recovery_board(slug: &str) -> Option<&'static MacRecoveryBoard> {
    let norm = slug.trim().to_lowercase();
    RECOVERY_CATALOG
        .iter()
        .find(|b| norm == b.os_slug || norm.starts_with(b.os_slug))
}

fn generate_hex_id(bytes_len: usize, seed_salt: u64) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5A17_C0DE);
    let mut state = nanos ^ seed_salt ^ 0x9E37_79B9_7F4A_7C15;
    let mut out = String::with_capacity(bytes_len * 2);
    for _ in 0..bytes_len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push_str(&format!("{:02X}", (state & 0xFF) as u8));
    }
    out
}

pub fn resolve_recovery_assets(os_slug: &str) -> Result<RecoveryAssetsInfo> {
    let board = lookup_recovery_board(os_slug)
        .with_context(|| format!("Unknown macOS recovery target '{}'", os_slug))?;

    let sess_resp = with_retries(|| {
        agent()
            .get("http://osrecovery.apple.com/")
            .set("Host", "osrecovery.apple.com")
            .set("Connection", "close")
            .set("User-Agent", "InternetRecovery/1.0")
            .call()
    })
    .context("Couldn't reach Apple's recovery server")?;

    let mut session_cookie = None;
    for val in sess_resp.all("set-cookie") {
        for part in val.split(';') {
            let trimmed = part.trim();
            if trimmed.starts_with("session=") {
                session_cookie = Some(trimmed.to_string());
                break;
            }
        }
    }
    let session_cookie = session_cookie.context("Apple server did not return a session= cookie")?;

    let cid = generate_hex_id(8, 0x1111);
    let k = generate_hex_id(32, 0x2222);
    let fg = generate_hex_id(32, 0x3333);

    let body = format!(
        "cid={cid}\nsn={mlb}\nbid={bid}\nk={k}\nfg={fg}\nos={os_type}\n",
        cid = cid,
        mlb = board.mlb,
        bid = board.board_id,
        k = k,
        fg = fg,
        os_type = board.os_type
    );

    let info_resp = with_retries(|| {
        agent()
            .post("http://osrecovery.apple.com/InstallationPayload/RecoveryImage")
            .set("Host", "osrecovery.apple.com")
            .set("Connection", "close")
            .set("User-Agent", "InternetRecovery/1.0")
            .set("Cookie", &session_cookie)
            .set("Content-Type", "text/plain")
            .send_string(&body)
    })
    .context("Apple's recovery server didn't say where the installer is")?;

    let text = info_resp.into_string()?;
    let mut map: HashMap<String, String> = HashMap::new();
    for line in text.lines() {
        if let Some((k, v)) = line.split_once(": ") {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }

    Ok(RecoveryAssetsInfo {
        os_slug: board.os_slug.to_string(),
        board_id: board.board_id.to_string(),
        asset_url: map.remove("AU").context("Missing AU (asset URL) in Apple response")?,
        asset_token: map.remove("AT").context("Missing AT (asset token) in Apple response")?,
        chunklist_url: map.remove("CU").context("Missing CU (chunklist URL) in Apple response")?,
        chunklist_token: map.remove("CT").context("Missing CT (chunklist token) in Apple response")?,
    })
}

/// The key Apple signs lists of checksums with, as OpenCore's `macrecovery.py` has it.
const APPLE_KEY: &str =
    "c3e748cad9cd384329e10e25a91e43e1a762ff529ade578c935bddf9b13f2179d4855e6fc89e9e29ca12517d17dfa1ed\
     ce0bebf0ea7b461ffe61d94e2bdf72c196f89acd3536b644064014dae25a15db6bb0852ecbd120916318d1ccdea3c84c\
     92ed743fc176d0baca920d3fcf3158aff731f88ce0623182a8ed67e650515f75745909f07d415f55fc15a35654d118c5\
     5a462d37a3acda08612f3f3f6571761efccbcc299aee99b3a4fd6212ccfff5ef37a2c334e871191f7e1c31960e010a54\
     e86fa3f62e6d6905e1cd57732410a3eb0c6b4defdabe9f59bf1618758c751cd56cef851d1c0eaa1c558e37ac108da908\
     9863d20e2e7e4bf475ec66fe6b3efdcf";

/// Check that Apple made this list. It and the addresses of the files arrive over plain HTTP, so
/// without this anyone on the network could swap both the installer and the list it's checked against.
fn check_signature(list: &[u8]) -> Result<()> {
    let (header, _) = parse_chunklist(list)?;
    let (signed, signature) = list.split_at(header.sig_offset as usize);
    let digest: [u8; 32] = Sha256::digest(signed).into();
    if header.sig_method != 1 || !signature_matches(&digest, signature) {
        bail!("Apple's signature on the list of checksums isn't valid, so the installer can't be trusted. Nothing was kept. Try another network");
    }
    Ok(())
}

/// RSA with SHA-256 and PKCS #1 v1.5 padding, with the signature stored in little-endian order.
fn signature_matches(digest: &[u8; 32], signature: &[u8]) -> bool {
    let Some(modulus) = BigUint::parse_bytes(APPLE_KEY.as_bytes(), 16) else {
        return false;
    };
    let signature_value = BigUint::from_bytes_le(signature);
    if signature.len() != 256 || signature_value >= modulus {
        return false;
    }
    // What a valid signature decrypts to: padding, a marker for SHA-256, then the digest
    let mut expected = vec![0xFF; 256];
    expected[..2].copy_from_slice(&[0x00, 0x01]);
    expected[204..224].copy_from_slice(&[
        0x00, 0x30, 0x31, 0x30, 0x0D, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20,
    ]);
    expected[224..].copy_from_slice(digest);
    signature_value.modpow(&BigUint::from(65537u32), &modulus) == BigUint::from_bytes_be(&expected)
}

pub fn parse_chunklist(data: &[u8]) -> Result<(ChunklistHeader, Vec<ChunkRecord>)> {
    if data.len() < 36 {
        bail!("Chunklist buffer too small (< 36 bytes)");
    }
    let magic = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    if magic != CHUNKLIST_MAGIC {
        bail!("Invalid chunklist magic: 0x{:08x}", magic);
    }
    let header_len = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    if header_len != 36 {
        bail!("Unexpected chunklist header length: {}", header_len);
    }
    let file_version = data[8];
    let chunk_method = data[9];
    let sig_method = data[10];
    let chunk_count = u64::from_le_bytes(data[12..20].try_into()?);
    let chunks_offset = u64::from_le_bytes(data[20..28].try_into()?);
    let sig_offset = u64::from_le_bytes(data[28..36].try_into()?);
    // The signature covers everything before it, so nothing may sit outside the expected layout
    let end = chunk_count.checked_mul(36).and_then(|len| len.checked_add(36));
    if chunk_count == 0 || chunks_offset != 36 || end != Some(sig_offset) || sig_offset > data.len() as u64 {
        bail!("The list of checksums is incomplete or damaged");
    }

    let mut records = Vec::with_capacity(chunk_count as usize);
    let mut pos = chunks_offset as usize;
    for idx in 0..(chunk_count as usize) {
        let chunk_size = u32::from_le_bytes(data[pos..pos + 4].try_into()?);
        let sha256: [u8; 32] = data[pos + 4..pos + 36].try_into()?;
        let sha256_hex: String = sha256.iter().map(|b| format!("{:02x}", b)).collect();
        records.push(ChunkRecord {
            index: idx,
            chunk_size,
            sha256,
            sha256_hex,
        });
        pos += 36;
    }

    Ok((
        ChunklistHeader {
            file_version,
            chunk_method,
            sig_method,
            chunk_count,
            chunks_offset,
            sig_offset,
        },
        records,
    ))
}

/// Check every part of a downloaded image against the list. Returns how many parts there were.
fn verify_dmg(dmg_path: &Path, list: &[u8]) -> Result<usize> {
    let (_hdr, chunks) = parse_chunklist(list)?;

    let mut f = File::open(dmg_path)?;
    let mut buf = Vec::new();
    for rec in &chunks {
        buf.resize(rec.chunk_size as usize, 0);
        f.read_exact(&mut buf).with_context(|| {
            format!("Unexpected EOF reading chunk {} ({} bytes)", rec.index, rec.chunk_size)
        })?;
        let digest: [u8; 32] = Sha256::digest(&buf).into();
        if digest != rec.sha256 {
            bail!(
                "SHA-256 mismatch at chunk {}: expected {}, got {}",
                rec.index,
                rec.sha256_hex,
                digest.iter().map(|b| format!("{:02x}", b)).collect::<String>()
            );
        }
    }
    let mut trailing = [0u8; 1];
    if f.read(&mut trailing)? != 0 {
        bail!("DMG file contains trailing bytes beyond chunklist");
    }
    Ok(chunks.len())
}

pub fn fetch_and_verify_recovery(os_slug: &str, out_dir: &Path) -> Result<DownloadSummary> {
    fetch_and_verify_recovery_with(os_slug, out_dir, &mut |_, _| {})
}

/// Download a macOS Recovery image and check it against Apple's signed list of checksums.
///
/// An image from an earlier run is reused if it matches the current list, and an interrupted download
/// continues where it stopped. A new image only takes its place once it has been checked, so `out_dir`
/// never holds an incomplete or mismatched one.
pub fn fetch_and_verify_recovery_with(
    os_slug: &str,
    out_dir: &Path,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<DownloadSummary> {
    std::fs::create_dir_all(out_dir)?;
    let info = resolve_recovery_assets(os_slug)?;

    let dmg_path: PathBuf = out_dir.join("BaseSystem.dmg");
    let cnk_path: PathBuf = out_dir.join("BaseSystem.chunklist");

    let list = fetch_list(&info).context("Couldn't get Apple's list of checksums")?;
    check_signature(&list)?;

    let verified_chunks = match verify_dmg(&dmg_path, &list) {
        Ok(chunks) => chunks,
        Err(_) => {
            let partial = partial_download_path(out_dir, &list)?;
            let cookie = format!("AssetToken={}", info.asset_token);
            download_checked(
                Source { url: &info.asset_url, headers: &asset_headers(&cookie) },
                &partial,
                &dmg_path,
                |path| verify_dmg(path, &list),
                on_progress,
            )?
        }
    };
    std::fs::write(&cnk_path, &list)?;

    Ok(DownloadSummary {
        os_slug: info.os_slug,
        dmg_bytes: std::fs::metadata(&dmg_path)?.len(),
        dmg_path: dmg_path.display().to_string(),
        chunklist_path: cnk_path.display().to_string(),
        verified_chunks,
    })
}

fn asset_headers(cookie: &str) -> [(&str, &str); 3] {
    [("User-Agent", "InternetRecovery/1.0"), ("Connection", "close"), ("Cookie", cookie)]
}

fn fetch_list(info: &RecoveryAssetsInfo) -> Result<Vec<u8>> {
    let cookie = format!("AssetToken={}", info.chunklist_token);
    let response = with_retries(|| {
        asset_headers(&cookie)
            .into_iter()
            .fold(agent().get(&info.chunklist_url), |request, (name, value)| request.set(name, value))
            .call()
    })?;
    // Real ones are a few kilobytes
    let mut list = Vec::new();
    response.into_reader().take(1024 * 1024).read_to_end(&mut list)?;
    Ok(list)
}

/// Where an unfinished download waits for the next try. Everything in `out_dir` ends up in the boot
/// image, so this is next to it. The name depends on the exact image, so two are never mixed.
fn partial_download_path(out_dir: &Path, list: &[u8]) -> Result<PathBuf> {
    let dir = std::fs::canonicalize(out_dir)?;
    let base = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "recovery".to_string());
    let parent = dir.parent().unwrap_or(&dir);
    let id: String = Sha256::digest(list).iter().take(8).map(|b| format!("{:02x}", b)).collect();
    let name = format!("{base}-{id}.download");

    // Unfinished downloads of other versions would only take up space
    for entry in std::fs::read_dir(parent)?.flatten() {
        let other = entry.file_name().to_string_lossy().into_owned();
        let is_ours = other
            .strip_prefix(&format!("{base}-"))
            .and_then(|rest| rest.strip_suffix(".download"))
            .is_some_and(|id| id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()));
        if is_ours && other != name {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(parent.join(name))
}

/// Extract InstallAssistant.pkg product entries from Apple's swscan XML catalog.
pub fn parse_swscan_installers(catalog_xml: &str) -> Vec<SwScanProduct> {
    let mut results = Vec::new();
    for part in catalog_xml.split("<key>InstallAssistant.pkg</key>") {
        let _ = part;
    }
    // Scan line-by-line for InstallAssistant.pkg / SharedSupport.dmg URLs
    let mut cur_post_date = String::new();
    let mut install_url: Option<String> = None;
    let mut shared_url: Option<String> = None;
    let mut idx = 0usize;

    for line in catalog_xml.lines() {
        let trimmed = line.trim();
        if trimmed.contains("<date>") && trimmed.contains("</date>") {
            cur_post_date = trimmed
                .trim_start_matches("<date>")
                .trim_end_matches("</date>")
                .to_string();
        } else if trimmed.starts_with("<string>http") && trimmed.ends_with("</string>") {
            let url = trimmed
                .trim_start_matches("<string>")
                .trim_end_matches("</string>");
            if url.ends_with("/InstallAssistant.pkg") {
                install_url = Some(url.to_string());
            } else if url.ends_with("/SharedSupport.dmg") {
                shared_url = Some(url.to_string());
            }
            if install_url.is_some() {
                idx += 1;
                results.push(SwScanProduct {
                    product_id: format!("swscan-{}", idx),
                    post_date: cur_post_date.clone(),
                    install_assistant_url: install_url.take(),
                    shared_support_url: shared_url.take(),
                });
            }
        }
    }
    results
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XarPkgSummary {
    pub header_size: u16,
    pub version: u16,
    pub toc_compressed_len: u64,
    pub toc_uncompressed_len: u64,
    pub heap_offset: u64,
    pub toc_file_names: Vec<String>,
}

/// Parse an Apple XAR (.pkg) header, decompress its XML TOC, and list contained file entries.
pub fn inspect_xar_pkg(path: &Path) -> Result<XarPkgSummary> {
    let mut f = File::open(path)?;
    let mut hdr = [0u8; 28];
    f.read_exact(&mut hdr)?;
    if &hdr[0..4] != b"xar!" {
        bail!("Not an Apple XAR (.pkg) archive");
    }
    let header_size = u16::from_be_bytes([hdr[4], hdr[5]]);
    let version = u16::from_be_bytes([hdr[6], hdr[7]]);
    let toc_comp_len = u64::from_be_bytes(hdr[8..16].try_into()?);
    let toc_uncomp_len = u64::from_be_bytes(hdr[16..24].try_into()?);

    if header_size > 28 {
        let mut skip = vec![0u8; (header_size - 28) as usize];
        f.read_exact(&mut skip)?;
    }

    let mut comp_toc = vec![0u8; toc_comp_len as usize];
    f.read_exact(&mut comp_toc)?;
    let mut decoder = ZlibDecoder::new(&comp_toc[..]);
    let mut toc_xml = String::new();
    decoder.read_to_string(&mut toc_xml)?;

    let mut names = Vec::new();
    for seg in toc_xml.split("<name>") {
        if let Some((n, _)) = seg.split_once("</name>") {
            let trimmed = n.trim();
            if !trimmed.is_empty() && !names.iter().any(|x| x == trimmed) {
                names.push(trimmed.to_string());
            }
        }
    }

    Ok(XarPkgSummary {
        header_size,
        version,
        toc_compressed_len: toc_comp_len,
        toc_uncompressed_len: toc_uncomp_len,
        heap_offset: header_size as u64 + toc_comp_len,
        toc_file_names: names,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PbzxChunkInfo {
    pub flags: u64,
    pub compressed_size: u64,
    pub is_lzma_xz: bool,
}

/// Inspect an Apple `pbzx` payload stream header and chunk descriptors.
pub fn inspect_pbzx_bytes(data: &[u8]) -> Result<Vec<PbzxChunkInfo>> {
    if data.len() < 12 || &data[0..4] != b"pbzx" {
        bail!("Not a pbzx stream");
    }
    let mut pos = 12usize; // 4-byte magic + 8-byte global flags
    let mut chunks = Vec::new();
    while pos + 16 <= data.len() {
        let flags = u64::from_be_bytes(data[pos..pos + 8].try_into()?);
        let size = u64::from_be_bytes(data[pos + 8..pos + 16].try_into()?);
        pos += 16;
        if pos + (size as usize) > data.len() {
            break;
        }
        let is_xz = size >= 6 && &data[pos..pos + 6] == b"\xFD7zXZ\x00";
        chunks.push(PbzxChunkInfo {
            flags,
            compressed_size: size,
            is_lzma_xz: is_xz,
        });
        pos += size as usize;
    }
    Ok(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_chunklist_parser_and_sha256_verify() {
        let board = lookup_recovery_board("monterey-12.7").unwrap();
        assert_eq!(board.board_id, "Mac-E43C1C25D4880AD6");

        let payload = b"OpenDarwinBoot mock recovery payload";
        let digest: [u8; 32] = Sha256::digest(payload).into();

        let mut mock_cnk = vec![0u8; 72];
        mock_cnk[0..4].copy_from_slice(&CHUNKLIST_MAGIC.to_le_bytes());
        mock_cnk[4..8].copy_from_slice(&36u32.to_le_bytes());
        mock_cnk[8] = 1;
        mock_cnk[9] = 1;
        mock_cnk[10] = 2;
        mock_cnk[12..20].copy_from_slice(&1u64.to_le_bytes());
        mock_cnk[20..28].copy_from_slice(&36u64.to_le_bytes());
        mock_cnk[28..36].copy_from_slice(&72u64.to_le_bytes());
        mock_cnk[36..40].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        mock_cnk[40..72].copy_from_slice(&digest);

        let tmp = std::env::temp_dir().join("odb_fetch_test");
        let _ = std::fs::create_dir_all(&tmp);
        let dmg_p = tmp.join("test.dmg");
        std::fs::write(&dmg_p, payload).unwrap();
        assert_eq!(verify_dmg(&dmg_p, &mock_cnk).unwrap(), 1);
        assert!(check_signature(&mock_cnk).is_err(), "nobody signed this one");

        std::fs::write(&dmg_p, b"OpenDarwinBoot fake recovery payload").unwrap();
        assert!(verify_dmg(&dmg_p, &mock_cnk).is_err());
        let _ = std::fs::remove_dir_all(&tmp);

        // Cut short, and claiming more parts than fit in memory
        assert!(parse_chunklist(&mock_cnk[..60]).is_err());
        mock_cnk[12..20].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(parse_chunklist(&mock_cnk).is_err());
    }

    #[test]
    fn only_lists_signed_by_apple_are_accepted() {
        let bytes = |hex: &str| -> Vec<u8> {
            (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
        };
        // From the list Apple served for macOS Tahoe in December 2026
        let digest: [u8; 32] =
            bytes("3bb47b6d51ad16104549f4ee021b2c4059ccfdb1d08cfc47edc2da33390e3648").try_into().unwrap();
        let mut signature = bytes(
            "19d1f7de83caf10f18fe4fa06e9b23d0889aa54bd2fc34c4ee79c46fe41160da7311caa0685fd1d4f663b6254b635fa8\
             4a5fe4f1d605e1b4dc6e5e4f11bac2860c23e9438721e49ef9123c8ea5b5eb7c16f88df4994763ba0ce720f07fbac39b\
             b13e2b176d748e51f04db8cff7dae0035add9fb05fd77f2f1db8c4d6a16409529ea275f455cbf40663684461b9584a65\
             3c8b06292155e62215b55211624fbb3f7c262a033c72501a381f3eb78ae35a938cb1f8171f185730fa60e8496a0bdeac\
             a1373b2b9f1d0404ddc3d4272efcc1b454e823ab8e0ed37d4280ad1cc16265816453661e05c7324a040f3027ece22a77\
             629d2701e287fed9f1919b4ce0238623",
        );
        assert!(signature_matches(&digest, &signature));

        let mut other = digest;
        other[31] ^= 1;
        assert!(!signature_matches(&other, &signature), "a changed list");
        signature[0] ^= 1;
        assert!(!signature_matches(&digest, &signature), "a changed signature");
        assert!(!signature_matches(&digest, &signature[1..]));
        assert!(!signature_matches(&digest, &[0; 256]));
    }

    #[test]
    fn unfinished_downloads_stay_out_of_the_image() {
        let root = std::env::temp_dir().join(format!("odb_partial_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let out = root.join("recovery");
        std::fs::create_dir_all(&out).unwrap();

        let old = partial_download_path(&out, b"macOS 15").unwrap();
        std::fs::write(&old, b"half").unwrap();
        std::fs::write(root.join("recovery-notes.download"), b"not ours").unwrap();
        assert_eq!(partial_download_path(&out, b"macOS 15").unwrap(), old);
        assert!(old.exists());
        assert!(!old.starts_with(std::fs::canonicalize(&out).unwrap()));

        let new = partial_download_path(&out, b"macOS 26").unwrap();
        assert_ne!(new, old);
        assert!(!old.exists(), "the other version's download is gone");
        assert!(root.join("recovery-notes.download").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn test_swscan_parser() {
        let xml = r#"
        <key>PostDate</key>
        <date>2024-10-28T17:00:00Z</date>
        <string>https://swcdn.apple.com/content/downloads/12/34/071-12345/abcd/InstallAssistant.pkg</string>
        "#;
        let items = parse_swscan_installers(xml);
        assert_eq!(items.len(), 1);
        assert!(items[0]
            .install_assistant_url
            .as_deref()
            .unwrap()
            .ends_with("InstallAssistant.pkg"));
    }

    #[test]
    fn test_xar_and_pbzx_inspect() {
        use flate2::write::ZlibEncoder;
        use flate2::Compression;

        let toc_xml = b"<xar><toc><file><name>Distribution</name></file><file><name>Payload</name></file></toc></xar>";
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(toc_xml).unwrap();
        let comp = enc.finish().unwrap();

        let mut xar = Vec::new();
        xar.extend_from_slice(b"xar!");
        xar.extend_from_slice(&28u16.to_be_bytes());
        xar.extend_from_slice(&1u16.to_be_bytes());
        xar.extend_from_slice(&(comp.len() as u64).to_be_bytes());
        xar.extend_from_slice(&(toc_xml.len() as u64).to_be_bytes());
        xar.extend_from_slice(&1u32.to_be_bytes());
        xar.extend_from_slice(&comp);

        let tmp = std::env::temp_dir().join("odb_xar_test.pkg");
        std::fs::write(&tmp, &xar).unwrap();
        let summary = inspect_xar_pkg(&tmp).unwrap();
        assert_eq!(summary.toc_file_names, vec!["Distribution", "Payload"]);
        let _ = std::fs::remove_file(&tmp);

        let mut pbzx = Vec::new();
        pbzx.extend_from_slice(b"pbzx");
        pbzx.extend_from_slice(&0x0010_0000u64.to_be_bytes());
        pbzx.extend_from_slice(&0x0000_0001u64.to_be_bytes());
        pbzx.extend_from_slice(&6u64.to_be_bytes());
        pbzx.extend_from_slice(b"\xFD7zXZ\x00");
        let chunks = inspect_pbzx_bytes(&pbzx).unwrap();
        assert_eq!(chunks.len(), 1);
        assert!(chunks[0].is_lzma_xz);
    }
}
