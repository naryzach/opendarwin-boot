use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// Apple Chunklist Header magic ("CNKL" = 0x4C4B4E43 little-endian)
pub const CHUNKLIST_MAGIC: u32 = 0x4C4B4E43;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkRecord {
    pub index: usize,
    pub chunk_size: u32,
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
        display_name: "macOS Tahoe (16+)",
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
        let sha256_hex: String = data[pos + 4..pos + 36]
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect();
        records.push(ChunkRecord {
            index: idx,
            chunk_size,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_chunklist_parser_and_catalog() {
        let board = lookup_recovery_board("monterey-12.7").unwrap();
        assert_eq!(board.board_id, "Mac-E43C1C25D4880AD6");

        let mut mock = vec![0u8; 72];
        mock[0..4].copy_from_slice(&CHUNKLIST_MAGIC.to_le_bytes());
        mock[4..8].copy_from_slice(&36u32.to_le_bytes());
        mock[8] = 1;
        mock[9] = 1;
        mock[10] = 2;
        mock[12..20].copy_from_slice(&1u64.to_le_bytes());
        mock[20..28].copy_from_slice(&36u64.to_le_bytes());
        mock[28..36].copy_from_slice(&72u64.to_le_bytes());
        mock[36..40].copy_from_slice(&(10 * 1024 * 1024u32).to_le_bytes());
        mock[40..72].fill(0xAB);

        let (hdr, chunks) = parse_chunklist(&mock).unwrap();
        assert_eq!(hdr.chunk_count, 1);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].chunk_size, 10 * 1024 * 1024);
    }
}
