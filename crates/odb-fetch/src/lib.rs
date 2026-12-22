use anyhow::{bail, Context, Result};
use flate2::read::ZlibDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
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

    let sess_resp = ureq::get("http://osrecovery.apple.com/")
        .set("Host", "osrecovery.apple.com")
        .set("Connection", "close")
        .set("User-Agent", "InternetRecovery/1.0")
        .call()
        .context("Failed to request Apple InternetRecovery session")?;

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

    let info_resp = ureq::post("http://osrecovery.apple.com/InstallationPayload/RecoveryImage")
        .set("Host", "osrecovery.apple.com")
        .set("Connection", "close")
        .set("User-Agent", "InternetRecovery/1.0")
        .set("Cookie", &session_cookie)
        .set("Content-Type", "text/plain")
        .send_string(&body)
        .context("Failed to query Apple RecoveryImage endpoint")?;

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

/// Download to `dest`, reporting `(bytes so far, total bytes)`. The total is 0 if Apple didn't say.
fn download_apple_asset(
    url: &str,
    token: &str,
    dest: &Path,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<u64> {
    let resp = ureq::get(url)
        .set("User-Agent", "InternetRecovery/1.0")
        .set("Connection", "close")
        .set("Cookie", &format!("AssetToken={}", token))
        .call()
        .with_context(|| format!("Failed to GET {}", url))?;

    let expected: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut reader = resp.into_reader();
    let mut file = File::create(dest)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        total += n as u64;
        on_progress(total, expected);
    }
    file.flush()?;
    Ok(total)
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

    let mut records = Vec::with_capacity(chunk_count as usize);
    let mut pos = chunks_offset as usize;
    for idx in 0..(chunk_count as usize) {
        if pos + 36 > data.len() {
            bail!("Truncated chunklist at chunk {}", idx);
        }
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

pub fn verify_dmg_with_chunklist(dmg_path: &Path, chunklist_path: &Path) -> Result<usize> {
    let cnk_bytes = std::fs::read(chunklist_path)?;
    let (_hdr, chunks) = parse_chunklist(&cnk_bytes)?;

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

/// Download a macOS Recovery image and check it against Apple's list of checksums.
///
/// An image from an earlier run is reused if it matches the current list. A new one only takes its
/// place once it has been checked, so `out_dir` never holds an incomplete or mismatched image.
pub fn fetch_and_verify_recovery_with(
    os_slug: &str,
    out_dir: &Path,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<DownloadSummary> {
    std::fs::create_dir_all(out_dir)?;
    let info = resolve_recovery_assets(os_slug)?;

    let dmg_path: PathBuf = out_dir.join("BaseSystem.dmg");
    let cnk_path: PathBuf = out_dir.join("BaseSystem.chunklist");
    let new_dmg = out_dir.join("BaseSystem.dmg.partial");
    let new_cnk = out_dir.join("BaseSystem.chunklist.partial");

    let result = (|| -> Result<usize> {
        download_apple_asset(&info.chunklist_url, &info.chunklist_token, &new_cnk, &mut |_, _| {})?;
        if dmg_path.exists() {
            if let Ok(chunks) = verify_dmg_with_chunklist(&dmg_path, &new_cnk) {
                std::fs::rename(&new_cnk, &cnk_path)?;
                return Ok(chunks);
            }
        }
        download_apple_asset(&info.asset_url, &info.asset_token, &new_dmg, on_progress)?;
        let chunks = verify_dmg_with_chunklist(&new_dmg, &new_cnk)?;
        std::fs::rename(&new_dmg, &dmg_path)?;
        std::fs::rename(&new_cnk, &cnk_path)?;
        Ok(chunks)
    })();
    // These get copied into the boot image along with everything else in the folder
    let _ = std::fs::remove_file(&new_dmg);
    let _ = std::fs::remove_file(&new_cnk);
    let verified_chunks = result?;

    Ok(DownloadSummary {
        os_slug: info.os_slug,
        dmg_bytes: std::fs::metadata(&dmg_path)?.len(),
        dmg_path: dmg_path.display().to_string(),
        chunklist_path: cnk_path.display().to_string(),
        verified_chunks,
    })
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
        let cnk_p = tmp.join("test.chunklist");
        std::fs::write(&dmg_p, payload).unwrap();
        std::fs::write(&cnk_p, &mock_cnk).unwrap();

        let count = verify_dmg_with_chunklist(&dmg_p, &cnk_p).unwrap();
        assert_eq!(count, 1);
        let _ = std::fs::remove_dir_all(&tmp);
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
