use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom, Write};

const OBJ_TYPE_MASK: u32 = 0x0000_FFFF;
const OBJ_TYPE_NX_SUPERBLOCK: u32 = 0x01;
const OBJ_TYPE_SPACEMAN: u32 = 0x05;
const OBJ_TYPE_SPACEMAN_CAB: u32 = 0x06;
const OBJ_TYPE_SPACEMAN_CIB: u32 = 0x07;
const OBJ_TYPE_CHECKPOINT_MAP: u32 = 0x0C;
const OBJ_TYPE_FS: u32 = 0x0D;

const BTNODE_ROOT: u16 = 0x0001;
const BTNODE_LEAF: u16 = 0x0002;
const BTNODE_FIXED_KV_SIZE: u16 = 0x0004;

const APFS_ROOT_DIR_INO: u64 = 2;
const J_TYPE_INODE: u8 = 3;
const J_TYPE_FILE_EXTENT: u8 = 8;
const J_TYPE_DIR_REC: u8 = 9;

/// `j_inode_val_t.bsd_flags` bit for files stored with APFS transparent compression (decmpfs).
const UF_COMPRESSED: u32 = 0x0000_0020;
/// Extended-field type holding a `j_dstream_t`, whose first field is the file's true length.
const INO_EXT_TYPE_DSTREAM: u8 = 8;
/// Upper bound on records gathered for one object. High enough for very large folders and badly
/// fragmented files; only there so a corrupt tree can't use up all memory.
const MAX_SCAN_RECORDS: usize = 4_000_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApfsVolumeSummary {
    pub index: usize,
    pub fs_oid: u64,
    pub name: String,
    pub role: String,
    pub uuid: String,
    pub alloc_bytes: u64,
    pub root_tree_oid: u64,
    pub root_tree_type: u32,
    pub omap_oid: u64,
    pub fext_tree_oid: u64,
    pub root_to_xid: u64,
    pub fs_flags: u64,
    pub encrypted: bool,
    pub detected_macos_version: Option<String>,
    pub detected_macos_build: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApfsContainerListing {
    pub block_size: u32,
    pub block_count: u64,
    pub total_bytes: u64,
    pub container_uuid: String,
    pub latest_xid: u64,
    pub volumes: Vec<ApfsVolumeSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApfsDirEntry {
    pub name: String,
    pub inode: u64,
    pub kind: String, // "dir" | "file" | "symlink" | "other"
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApfsFilePreview {
    pub path: String,
    pub inode: u64,
    pub size_bytes: u64,
    pub text_preview: String,
    pub hex_preview: String,
    pub is_binary: bool,
    pub truncated: bool,
}

/// Where a file's contents live on disk, and its true length.
#[derive(Debug, Clone)]
pub struct ApfsFileLayout {
    pub inode: u64,
    pub logical_size: u64,
    /// Contents are held in a compressed attribute rather than in extents.
    pub compressed: bool,
    runs: Vec<(u64, u64, u64)>, // (logical offset, length, physical block)
}

/// Read a file's true length and compression flag out of a `j_inode_val_t` record.
fn parse_inode_size(val: &[u8]) -> (Option<u64>, bool) {
    const XFIELDS_OFF: usize = 92;
    let compressed = val.len() >= 72 && (r_u32(val, 68) & UF_COMPRESSED) != 0;
    if val.len() < XFIELDS_OFF + 4 {
        return (None, compressed);
    }
    let count = r_u16(val, XFIELDS_OFF) as usize;
    let table = XFIELDS_OFF + 4;
    let mut data = table + count * 4;
    for i in 0..count {
        let e = table + i * 4;
        if e + 4 > val.len() {
            break;
        }
        let size = r_u16(val, e + 2) as usize;
        if val[e] == INO_EXT_TYPE_DSTREAM && size >= 8 && data + 8 <= val.len() {
            return (Some(r_u64(val, data)), compressed);
        }
        // Each value is padded to an 8-byte boundary
        data += (size + 7) & !7;
    }
    (None, compressed)
}

fn write_zeros<W: Write>(out: &mut W, mut count: u64) -> std::io::Result<u64> {
    let total = count;
    let zeros = [0u8; 65536];
    while count > 0 {
        let n = count.min(zeros.len() as u64) as usize;
        out.write_all(&zeros[..n])?;
        count -= n as u64;
    }
    Ok(total)
}

pub fn format_hex_dump(bytes: &[u8], max_bytes: usize) -> String {
    let slice = &bytes[..bytes.len().min(max_bytes)];
    let mut out = String::new();
    for (i, chunk) in slice.chunks(16).enumerate() {
        let off = i * 16;
        out.push_str(&format!("{:08x}  ", off));
        for j in 0..16 {
            if j < chunk.len() {
                out.push_str(&format!("{:02x} ", chunk[j]));
            } else {
                out.push_str("   ");
            }
            if j == 7 {
                out.push(' ');
            }
        }
        out.push_str(" |");
        for &b in chunk {
            if (0x20..=0x7E).contains(&b) {
                out.push(b as char);
            } else {
                out.push('.');
            }
        }
        out.push_str("|\n");
    }
    out
}

fn r_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap_or([0; 2]))
}
fn r_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap_or([0; 4]))
}
fn r_u64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap_or([0; 8]))
}

fn fmt_uuid(b: &[u8]) -> String {
    if b.len() < 16 {
        return String::new();
    }
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

fn apfs_role_name(role: u16) -> String {
    match role {
        0x0000 => "Standard".to_string(),
        0x0001 => "System".to_string(),
        0x0002 => "User".to_string(),
        0x0004 => "Recovery".to_string(),
        0x0008 => "VM".to_string(),
        0x0010 => "Preboot".to_string(),
        0x0020 => "Installer".to_string(),
        0x0040 => "Data".to_string(),
        0x0080 => "Baseband".to_string(),
        0x00C0 => "Update".to_string(),
        0x0100 => "XART".to_string(),
        0x0140 => "Hardware".to_string(),
        0x0180 => "Backup".to_string(),
        0x0240 => "Enterprise".to_string(),
        _ => format!("Role(0x{:04x})", role),
    }
}

#[derive(Debug, Clone)]
pub struct ApfsAllocationPlan {
    pub block_size: u32,
    pub total_blocks: u64,
    pub free_blocks: u64,
    pub allocated_blocks: u64,
    /// Sorted, merged absolute byte ranges `[start, end)` relative to start of the physical disk.
    pub byte_ranges: Vec<(u64, u64)>,
}

pub fn verify_apfs_fletcher64(block: &[u8]) -> bool {
    if block.len() < 32 || block.len() % 4 != 0 {
        return false;
    }
    const MOD: u64 = 0xFFFF_FFFF;
    let mut sum1: u64 = 0;
    let mut sum2: u64 = 0;
    for chunk in block[8..].chunks_exact(4) {
        let w = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as u64;
        sum1 = (sum1 + w) % MOD;
        sum2 = (sum2 + sum1) % MOD;
    }
    let stored = r_u64(block, 0);
    let c1 = stored & MOD;
    let c2 = stored >> 32;
    ((sum1 + sum2 + c1) % MOD == 0) && ((sum1 + c1 + c2) % MOD == 0)
}

#[cfg(test)]
fn compute_apfs_fletcher64(block: &[u8]) -> u64 {
    const MOD: u64 = 0xFFFF_FFFF;
    let mut sum1: u64 = 0;
    let mut sum2: u64 = 0;
    for chunk in block[8..].chunks_exact(4) {
        let w = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as u64;
        sum1 = (sum1 + w) % MOD;
        sum2 = (sum2 + sum1) % MOD;
    }
    let c1 = MOD - ((sum1 + sum2) % MOD);
    let c2 = MOD - ((sum1 + c1) % MOD);
    (c2 << 32) | c1
}

pub struct ApfsReader<R: Read + Seek> {
    inner: R,
    part_offset: u64,
    pub block_size: u32,
    pub block_count: u64,
    pub container_uuid: String,
    pub latest_xid: u64,
    pub container_omap_tree_paddr: u64,
    pub fs_oids: Vec<u64>,
    xp_desc_blocks: u32,
    xp_desc_base: u64,
    xp_data_blocks: u32,
    xp_data_base: u64,
    xp_desc_index: u32,
    xp_desc_len: u32,
    spaceman_oid: u64,
}

impl<R: Read + Seek> ApfsReader<R> {
    pub fn open(mut inner: R, part_offset: u64) -> Result<Self> {
        let mut blk0 = vec![0u8; 4096];
        inner.seek(SeekFrom::Start(part_offset))?;
        inner.read_exact(&mut blk0)?;
        if &blk0[32..36] != b"NXSB" {
            bail!("Partition at offset 0x{:x} does not begin with APFS NXSB superblock", part_offset);
        }
        let block_size = r_u32(&blk0, 36);
        if !(4096..=65536).contains(&block_size) || !block_size.is_power_of_two() {
            bail!("Invalid APFS block size: {}", block_size);
        }

        // Scan checkpoint descriptor ring for the newest NXSB superblock (highest o_xid)
        let mut best_sb = blk0;
        let mut best_xid = r_u64(&best_sb, 16);
        let xp_desc_blocks = r_u32(&best_sb, 104);
        let xp_desc_base = r_u64(&best_sb, 112);

        if (xp_desc_blocks & 0x8000_0000) == 0 && xp_desc_blocks > 0 && xp_desc_blocks <= 1024 {
            let mut tmp = vec![0u8; block_size as usize];
            for i in 0..xp_desc_blocks as u64 {
                let off = part_offset + (xp_desc_base + i) * (block_size as u64);
                if inner.seek(SeekFrom::Start(off)).is_ok() && inner.read_exact(&mut tmp).is_ok() {
                    let o_type = r_u32(&tmp, 24) & OBJ_TYPE_MASK;
                    if o_type == OBJ_TYPE_NX_SUPERBLOCK && &tmp[32..36] == b"NXSB" {
                        let xid = r_u64(&tmp, 16);
                        if xid >= best_xid {
                            best_xid = xid;
                            best_sb = tmp.clone();
                        }
                    }
                }
            }
        }

        let block_count = r_u64(&best_sb, 40);
        let container_uuid = fmt_uuid(&best_sb[72..88]);
        let best_xp_desc_blocks = r_u32(&best_sb, 104);
        let best_xp_data_blocks = r_u32(&best_sb, 108);
        let best_xp_desc_base = r_u64(&best_sb, 112);
        let best_xp_data_base = r_u64(&best_sb, 120);
        let best_xp_desc_index = r_u32(&best_sb, 136);
        let best_xp_desc_len = r_u32(&best_sb, 140);
        let spaceman_oid = r_u64(&best_sb, 152);
        let nx_omap_oid = r_u64(&best_sb, 160);
        let max_fs = (r_u32(&best_sb, 180) as usize).min(100);
        let mut fs_oids = Vec::new();
        for i in 0..max_fs {
            let off = 184 + i * 8;
            if off + 8 <= best_sb.len() {
                let oid = r_u64(&best_sb, off);
                if oid != 0 {
                    fs_oids.push(oid);
                }
            }
        }

        // Read container omap_phys_t to find om_tree_oid (+48)
        let mut omap_buf = vec![0u8; block_size as usize];
        inner.seek(SeekFrom::Start(part_offset + nx_omap_oid * block_size as u64))?;
        inner.read_exact(&mut omap_buf)?;
        let container_omap_tree_paddr = r_u64(&omap_buf, 48);

        Ok(Self {
            inner,
            part_offset,
            block_size,
            block_count,
            container_uuid,
            latest_xid: best_xid,
            container_omap_tree_paddr,
            fs_oids,
            xp_desc_blocks: best_xp_desc_blocks,
            xp_desc_base: best_xp_desc_base,
            xp_data_blocks: best_xp_data_blocks,
            xp_data_base: best_xp_data_base,
            xp_desc_index: best_xp_desc_index,
            xp_desc_len: best_xp_desc_len,
            spaceman_oid,
        })
    }

    fn read_block(&mut self, paddr: u64) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; self.block_size as usize];
        let off = self
            .part_offset
            .checked_add(paddr.saturating_mul(self.block_size as u64))
            .context("APFS block address overflow")?;
        self.inner.seek(SeekFrom::Start(off))?;
        self.inner.read_exact(&mut buf)?;
        Ok(buf)
    }

    /// Resolve a virtual OID -> physical block address using an APFS Object Map B-tree.
    fn omap_lookup(&mut self, tree_paddr: u64, target_oid: u64, max_xid: u64) -> Result<Option<u64>> {
        let mut cur_paddr = tree_paddr;
        for _depth in 0..12 {
            let blk = self.read_block(cur_paddr)?;
            let flags = r_u16(&blk, 32);
            let nkeys = r_u32(&blk, 36) as usize;
            let toc_off = 56 + r_u16(&blk, 40) as usize;
            let toc_len = r_u16(&blk, 42) as usize;
            let key_base = toc_off + toc_len;
            let val_end = if (flags & BTNODE_ROOT) != 0 {
                (self.block_size as usize).saturating_sub(40)
            } else {
                self.block_size as usize
            };
            let is_leaf = (flags & BTNODE_LEAF) != 0;
            let fixed = (flags & BTNODE_FIXED_KV_SIZE) != 0;

            let mut best_match: Option<(u64, u64)> = None; // (xid, paddr)
            let mut next_child: Option<u64> = None;

            for i in 0..nkeys {
                let (k_off, v_off) = if fixed {
                    let e = toc_off + i * 4;
                    if e + 4 > blk.len() { break; }
                    (r_u16(&blk, e) as usize, r_u16(&blk, e + 2) as usize)
                } else {
                    let e = toc_off + i * 8;
                    if e + 8 > blk.len() { break; }
                    (r_u16(&blk, e) as usize, r_u16(&blk, e + 4) as usize)
                };
                let kp = key_base + k_off;
                if kp + 16 > blk.len() || v_off > val_end {
                    continue;
                }
                let k_oid = r_u64(&blk, kp);
                let k_xid = r_u64(&blk, kp + 8);
                let vp = val_end - v_off;

                if is_leaf {
                    if k_oid == target_oid && k_xid <= max_xid && vp + 16 <= blk.len() {
                        let ov_flags = r_u32(&blk, vp);
                        let paddr = r_u64(&blk, vp + 8);
                        if (ov_flags & 0x1) == 0 && paddr != 0 {
                            if best_match.map(|(bx, _)| k_xid >= bx).unwrap_or(true) {
                                best_match = Some((k_xid, paddr));
                            }
                        }
                    }
                } else if (k_oid < target_oid || (k_oid == target_oid && k_xid <= max_xid))
                    && vp + 8 <= blk.len()
                {
                    next_child = Some(r_u64(&blk, vp));
                }
            }

            if is_leaf {
                return Ok(best_match.map(|(_, p)| p));
            }
            match next_child {
                Some(c) => cur_paddr = c,
                None => return Ok(None),
            }
        }
        Ok(None)
    }

    pub fn list_volumes(&mut self) -> Result<ApfsContainerListing> {
        let mut volumes = Vec::new();
        let oids = self.fs_oids.clone();
        for (idx, fs_oid) in oids.into_iter().enumerate() {
            let Some(paddr) = self.omap_lookup(self.container_omap_tree_paddr, fs_oid, self.latest_xid)? else {
                continue;
            };
            let blk = self.read_block(paddr)?;
            let o_type = r_u32(&blk, 24) & OBJ_TYPE_MASK;
            if o_type != OBJ_TYPE_FS || &blk[32..36] != b"APSB" {
                continue;
            }
            // Official Apple APFS superblock (apfs_superblock_t) offsets:
            // +88: apfs_fs_alloc_count (u64)
            // +116: apfs_root_tree_type (u32)
            // +128: apfs_omap_oid (u64)
            // +136: apfs_root_tree_oid (u64)
            // +240: apfs_vol_uuid (16 bytes)
            // +256: apfs_last_mod_time (u64)
            // +264: apfs_fs_flags (u64): 0x01=UNENCRYPTED, 0x08=ONEKEY
            // +704: apfs_volname (256 bytes)
            // +964: apfs_role (u16)
            // +1000: apfs_root_to_xid (u64, sealed snapshot XID on macOS 11+ SSV)
            // +1032: apfs_fext_tree_oid (u64, physical file-extent tree on SSV)
            let alloc_blocks = r_u64(&blk, 88);
            let root_tree_type = r_u32(&blk, 116);
            let omap_oid = r_u64(&blk, 128);
            let root_tree_oid = r_u64(&blk, 136);
            let uuid = fmt_uuid(&blk[240..256]);
            let fs_flags = r_u64(&blk, 264);
            let encrypted = (fs_flags & 0x01) == 0 && (fs_flags & 0x08) == 0;
            let root_to_xid = if blk.len() >= 1008 { r_u64(&blk, 1000) } else { 0 };
            let fext_tree_oid = if blk.len() >= 1040 { r_u64(&blk, 1032) } else { 0 };
            let name = blk[704..960]
                .split(|&b| b == 0)
                .next()
                .map(|s| String::from_utf8_lossy(s).to_string())
                .unwrap_or_else(|| format!("Volume{}", idx));
            let role = apfs_role_name(r_u16(&blk, 964));

            let mut vol = ApfsVolumeSummary {
                index: volumes.len(),
                fs_oid,
                name,
                role,
                uuid,
                alloc_bytes: alloc_blocks.saturating_mul(self.block_size as u64),
                root_tree_oid,
                root_tree_type,
                omap_oid,
                fext_tree_oid,
                root_to_xid,
                fs_flags,
                encrypted,
                detected_macos_version: None,
                detected_macos_build: None,
            };

            // Probe SystemVersion.plist on System or Standard volumes
            if vol.role == "System" || vol.role == "Standard" || vol.role == "Data" {
                if let Ok(preview) = self.read_file_by_path(
                    &vol,
                    "/System/Library/CoreServices/SystemVersion.plist",
                    16384,
                ) {
                    vol.detected_macos_version = extract_plist_string(&preview.text_preview, "ProductVersion");
                    vol.detected_macos_build = extract_plist_string(&preview.text_preview, "ProductBuildVersion");
                }
            }
            volumes.push(vol);
        }

        Ok(ApfsContainerListing {
            block_size: self.block_size,
            block_count: self.block_count,
            total_bytes: self.block_count.saturating_mul(self.block_size as u64),
            container_uuid: self.container_uuid.clone(),
            latest_xid: self.latest_xid,
            volumes,
        })
    }

    fn volume_omap_tree_paddr(&mut self, vol: &ApfsVolumeSummary) -> Result<u64> {
        let omap_blk = self.read_block(vol.omap_oid)?;
        Ok(r_u64(&omap_blk, 48))
    }

    /// Collect all leaf key/value pairs in an APFS FS catalog B-tree whose key starts with
    /// `(target_obj_id, target_type)`. Handles both standard and Sealed (`BTREE_HASHED`) trees.
    fn fs_tree_scan_obj(
        &mut self,
        vol_omap_tree: u64,
        node_oid: u64,
        is_virtual: bool,
        child_base_in: Option<u64>,
        target_id: u64,
        target_type: u8,
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
        depth: u8,
    ) -> Result<()> {
        if depth > 10 || out.len() > MAX_SCAN_RECORDS {
            return Ok(());
        }
        let paddr = if is_virtual {
            match self.omap_lookup(vol_omap_tree, node_oid, self.latest_xid)? {
                Some(p) => p,
                None => return Ok(()),
            }
        } else {
            node_oid
        };

        let blk = self.read_block(paddr)?;
        let flags = r_u16(&blk, 32);
        let nkeys = r_u32(&blk, 36) as usize;
        let toc_off = 56 + r_u16(&blk, 40) as usize;
        let toc_len = r_u16(&blk, 42) as usize;
        let key_base = toc_off + toc_len;
        let is_root = (flags & BTNODE_ROOT) != 0;
        let val_end = if is_root {
            (self.block_size as usize).saturating_sub(40)
        } else {
            self.block_size as usize
        };
        let child_base = match child_base_in {
            Some(cb) => cb,
            None => {
                // Apple APFS spec:
                //   bt_flags: 0x0040 = BTREE_KV_NONALIGNED (set on ALL normal FS trees!)
                //             0x0080 = BTREE_HASHED, 0x0100 = BTREE_NOHEADER (Sealed System Volumes)
                //   btn_flags: 0x0008 = BTNODE_HASHED, 0x0010 = BTNODE_NOHEADER
                // Only hashed/noheader trees use root-relative child OIDs; standard FS trees use
                // direct virtual OIDs and MUST NOT add root_tree_oid!
                let bt_flags = if is_root && val_end + 4 <= blk.len() {
                    r_u32(&blk, val_end)
                } else {
                    0
                };
                let is_hashed_tree = (bt_flags & 0x0000_0180) != 0 || (flags & 0x0018) != 0;
                if is_hashed_tree { node_oid } else { 0 }
            }
        };
        let is_leaf = (flags & BTNODE_LEAF) != 0;
        let fixed = (flags & BTNODE_FIXED_KV_SIZE) != 0;

        let target_key = ((target_type as u64) << 60) | (target_id & 0x0FFF_FFFF_FFFF_FFFF);

        if is_leaf {
            for i in 0..nkeys {
                let (k_off, k_len, v_off, v_len) = if fixed {
                    let e = toc_off + i * 4;
                    if e + 4 > blk.len() { break; }
                    (r_u16(&blk, e) as usize, 16usize, r_u16(&blk, e + 2) as usize, 16usize)
                } else {
                    let e = toc_off + i * 8;
                    if e + 8 > blk.len() { break; }
                    (
                        r_u16(&blk, e) as usize,
                        r_u16(&blk, e + 2) as usize,
                        r_u16(&blk, e + 4) as usize,
                        r_u16(&blk, e + 6) as usize,
                    )
                };
                let kp = key_base + k_off;
                if kp + k_len > blk.len() || k_len < 8 || v_off > val_end || val_end - v_off + v_len > blk.len() {
                    continue;
                }
                let id_and_type = r_u64(&blk, kp);
                if id_and_type == target_key {
                    let vp = val_end - v_off;
                    out.push((blk[kp..kp + k_len].to_vec(), blk[vp..vp + v_len].to_vec()));
                }
            }
        } else {
            let mut entries: Vec<(u64, u64)> = Vec::with_capacity(nkeys);
            for i in 0..nkeys {
                let (k_off, v_off) = if fixed {
                    let e = toc_off + i * 4;
                    if e + 4 > blk.len() { break; }
                    (r_u16(&blk, e) as usize, r_u16(&blk, e + 2) as usize)
                } else {
                    let e = toc_off + i * 8;
                    if e + 8 > blk.len() { break; }
                    (r_u16(&blk, e) as usize, r_u16(&blk, e + 4) as usize)
                };
                let kp = key_base + k_off;
                if kp + 8 > blk.len() || v_off > val_end || val_end - v_off + 8 > blk.len() {
                    continue;
                }
                let k_hdr = r_u64(&blk, kp);
                let raw_child = r_u64(&blk, val_end - v_off);
                let child_oid = if child_base != 0 {
                    let rel = child_base.saturating_add(raw_child);
                    if !is_virtual || self.omap_lookup(vol_omap_tree, rel, self.latest_xid)?.is_some() {
                        rel
                    } else {
                        raw_child
                    }
                } else {
                    raw_child
                };
                entries.push((k_hdr, child_oid));
            }

            let key_ord = |hdr: u64| -> (u64, u8) { (hdr & 0x0FFF_FFFF_FFFF_FFFF, (hdr >> 60) as u8) };
            let t_ord = (target_id, target_type);

            for i in 0..entries.len() {
                let lo = key_ord(entries[i].0);
                let hi_ok = if i + 1 < entries.len() {
                    key_ord(entries[i + 1].0) >= t_ord
                } else {
                    true
                };
                if lo <= t_ord && hi_ok {
                    self.fs_tree_scan_obj(
                        vol_omap_tree,
                        entries[i].1,
                        is_virtual,
                        Some(child_base),
                        target_id,
                        target_type,
                        out,
                        depth + 1,
                    )?;
                }
            }
        }
        Ok(())
    }

    /// Scan a physical File-Extent Tree (`apfs_fext_tree_oid`, used on Sealed System Volumes)
    /// for all extents matching `private_id`.
    fn fext_tree_scan(
        &mut self,
        node_paddr: u64,
        private_id: u64,
        out: &mut Vec<(u64, u64, u64)>, // (logical, len, phys_blk)
        depth: u8,
    ) -> Result<()> {
        if depth > 10 || out.len() > MAX_SCAN_RECORDS {
            return Ok(());
        }
        let blk = self.read_block(node_paddr)?;
        let flags = r_u16(&blk, 32);
        let nkeys = r_u32(&blk, 36) as usize;
        let toc_off = 56 + r_u16(&blk, 40) as usize;
        let toc_len = r_u16(&blk, 42) as usize;
        let key_base = toc_off + toc_len;
        let val_end = if (flags & BTNODE_ROOT) != 0 {
            (self.block_size as usize).saturating_sub(40)
        } else {
            self.block_size as usize
        };
        let is_leaf = (flags & BTNODE_LEAF) != 0;
        let fixed = (flags & BTNODE_FIXED_KV_SIZE) != 0;

        if is_leaf {
            for i in 0..nkeys {
                let (k_off, v_off) = if fixed {
                    let e = toc_off + i * 4;
                    if e + 4 > blk.len() { break; }
                    (r_u16(&blk, e) as usize, r_u16(&blk, e + 2) as usize)
                } else {
                    let e = toc_off + i * 8;
                    if e + 8 > blk.len() { break; }
                    (r_u16(&blk, e) as usize, r_u16(&blk, e + 4) as usize)
                };
                let kp = key_base + k_off;
                if kp + 16 > blk.len() || v_off > val_end || val_end - v_off + 16 > blk.len() {
                    continue;
                }
                let k_id = r_u64(&blk, kp);
                if k_id == private_id {
                    let logical = r_u64(&blk, kp + 8);
                    let vp = val_end - v_off;
                    let len = r_u64(&blk, vp) & 0x00FF_FFFF_FFFF_FFFF;
                    let phys = r_u64(&blk, vp + 8);
                    out.push((logical, len, phys));
                }
            }
        } else {
            let mut entries: Vec<(u64, u64)> = Vec::with_capacity(nkeys);
            for i in 0..nkeys {
                let (k_off, v_off) = if fixed {
                    let e = toc_off + i * 4;
                    if e + 4 > blk.len() { break; }
                    (r_u16(&blk, e) as usize, r_u16(&blk, e + 2) as usize)
                } else {
                    let e = toc_off + i * 8;
                    if e + 8 > blk.len() { break; }
                    (r_u16(&blk, e) as usize, r_u16(&blk, e + 4) as usize)
                };
                let kp = key_base + k_off;
                if kp + 8 > blk.len() || v_off > val_end || val_end - v_off + 8 > blk.len() {
                    continue;
                }
                entries.push((r_u64(&blk, kp), r_u64(&blk, val_end - v_off)));
            }
            for i in 0..entries.len() {
                let lo = entries[i].0;
                let hi_ok = if i + 1 < entries.len() {
                    entries[i + 1].0 >= private_id
                } else {
                    true
                };
                if lo <= private_id && hi_ok {
                    self.fext_tree_scan(entries[i].1, private_id, out, depth + 1)?;
                }
            }
        }
        Ok(())
    }

    pub fn diagnose_volume_root(&mut self, vol: &ApfsVolumeSummary) -> String {
        let omap_tree = match self.volume_omap_tree_paddr(vol) {
            Ok(p) => p,
            Err(e) => return format!("volume_omap_tree_paddr error: {}", e),
        };
        let is_virt = (vol.root_tree_type & 0x4000_0000) == 0;
        let paddr = if is_virt {
            match self.omap_lookup(omap_tree, vol.root_tree_oid, self.latest_xid) {
                Ok(Some(p)) => p,
                Ok(None) => return format!("omap_lookup(omap_tree={}, root_oid={}, xid={}) => None", omap_tree, vol.root_tree_oid, self.latest_xid),
                Err(e) => return format!("omap_lookup error: {}", e),
            }
        } else {
            vol.root_tree_oid
        };
        match self.read_block(paddr) {
            Ok(blk) => {
                let o_type = r_u32(&blk, 24);
                let flags = r_u16(&blk, 32);
                let level = r_u16(&blk, 34);
                let nkeys = r_u32(&blk, 36);
                let val_end = (self.block_size as usize).saturating_sub(40);
                let bt_flags = if val_end + 4 <= blk.len() { r_u32(&blk, val_end) } else { 0 };
                let toc_off = 56 + r_u16(&blk, 40) as usize;
                let toc_len = r_u16(&blk, 42) as usize;
                let key_base = toc_off + toc_len;
                let fixed = (flags & BTNODE_FIXED_KV_SIZE) != 0;
                let mut sample_keys = Vec::new();
                for i in 0..(nkeys as usize).min(3) {
                    let k_off = if fixed {
                        let e = toc_off + i * 4;
                        if e + 4 > blk.len() { break; }
                        r_u16(&blk, e) as usize
                    } else {
                        let e = toc_off + i * 8;
                        if e + 8 > blk.len() { break; }
                        r_u16(&blk, e) as usize
                    };
                    let kp = key_base + k_off;
                    if kp + 8 <= blk.len() {
                        let hdr = r_u64(&blk, kp);
                        sample_keys.push(format!("(id={},t={})", hdr & 0x0FFF_FFFF_FFFF_FFFF, hdr >> 60));
                    }
                }
                format!(
                    "omap_tree={}, paddr={}, root_type=0x{:08x}, o_type=0x{:08x}, btn_flags=0x{:04x}, level={}, nkeys={}, bt_flags=0x{:08x}, fs_flags=0x{:x}, encrypted={}, first_keys=[{}]",
                    omap_tree, paddr, vol.root_tree_type, o_type, flags, level, nkeys, bt_flags, vol.fs_flags, vol.encrypted, sample_keys.join(",")
                )
            }
            Err(e) => format!("read_block({}) error: {}", paddr, e),
        }
    }

    pub fn list_dir_by_inode(&mut self, vol: &ApfsVolumeSummary, dir_ino: u64) -> Result<Vec<ApfsDirEntry>> {
        let vol_omap_tree = self.volume_omap_tree_paddr(vol)?;
        // OBJ_PHYSICAL = 0x4000_0000; OBJ_VIRTUAL = 0x0000_0000
        let is_virtual = (vol.root_tree_type & 0x4000_0000) == 0;
        let mut recs = Vec::new();
        self.fs_tree_scan_obj(
            vol_omap_tree,
            vol.root_tree_oid,
            is_virtual,
            None,
            dir_ino,
            J_TYPE_DIR_REC,
            &mut recs,
            0,
        )?;
        // Fallback: if virtual lookup returned nothing and root_tree_oid might be direct/physical
        if recs.is_empty() && is_virtual && vol.root_tree_oid < self.block_count {
            let _ = self.fs_tree_scan_obj(
                vol_omap_tree,
                vol.root_tree_oid,
                false,
                None,
                dir_ino,
                J_TYPE_DIR_REC,
                &mut recs,
                0,
            );
        }

        let mut entries = Vec::new();
        for (k, v) in recs {
            if k.len() < 11 || v.len() < 18 {
                continue;
            }
            // Handle both j_drec_hashed_key_t (12-byte header: 8-byte j_key + 4-byte len_and_hash)
            // and legacy/case-sensitive j_drec_key_t (10-byte header: 8-byte j_key + 2-byte len).
            let hashed_len = if k.len() >= 12 { (r_u32(&k, 8) & 0x3FF) as usize } else { 0 };
            let unhashed_len = r_u16(&k, 8) as usize;
            let name_bytes = if k.len() >= 12 && hashed_len > 0 && 12 + hashed_len == k.len() {
                &k[12..12 + hashed_len]
            } else if unhashed_len > 0 && 10 + unhashed_len == k.len() {
                &k[10..10 + unhashed_len]
            } else if k.len() >= 12 && hashed_len > 0 && 12 + hashed_len <= k.len() {
                &k[12..12 + hashed_len]
            } else if unhashed_len > 0 && 10 + unhashed_len <= k.len() {
                &k[10..10 + unhashed_len]
            } else if k.len() > 12 {
                &k[12..]
            } else {
                continue;
            };
            let name = String::from_utf8_lossy(name_bytes)
                .trim_end_matches('\0')
                .to_string();
            if name.is_empty() {
                continue;
            }
            let file_id = r_u64(&v, 0);
            let flags = r_u16(&v, 16);
            let kind = match flags & 0x0F {
                4 => "dir",
                8 => "file",
                10 => "symlink",
                _ => "other",
            }
            .to_string();
            entries.push(ApfsDirEntry {
                name,
                inode: file_id,
                kind,
                size_bytes: None,
            });
        }
        entries.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.name.cmp(&b.name)));
        Ok(entries)
    }

    pub fn resolve_path_inode(&mut self, vol: &ApfsVolumeSummary, path: &str) -> Result<(u64, String)> {
        let mut cur_ino = APFS_ROOT_DIR_INO;
        let mut cur_kind = "dir".to_string();
        for seg in path.split('/').filter(|s| !s.is_empty()) {
            let children = self.list_dir_by_inode(vol, cur_ino)?;
            let found = children
                .into_iter()
                .find(|e| e.name.eq_ignore_ascii_case(seg))
                .with_context(|| format!("Path segment '{}' not found in '{}'", seg, path))?;
            cur_ino = found.inode;
            cur_kind = found.kind;
        }
        Ok((cur_ino, cur_kind))
    }

    pub fn list_dir_by_path(&mut self, vol: &ApfsVolumeSummary, path: &str) -> Result<Vec<ApfsDirEntry>> {
        let (ino, _) = self.resolve_path_inode(vol, path)?;
        self.list_dir_by_inode(vol, ino)
    }

    /// Look up where a file's contents live and how long it really is.
    ///
    /// Extents cover whole disk blocks, so their total is usually larger than the file. The true
    /// length comes from the inode's data-stream field.
    pub fn file_layout(&mut self, vol: &ApfsVolumeSummary, path: &str) -> Result<ApfsFileLayout> {
        let (ino, kind) = self.resolve_path_inode(vol, path)?;
        if kind == "dir" {
            bail!("'{}' is a directory, not a file", path);
        }
        let vol_omap_tree = self.volume_omap_tree_paddr(vol)?;
        let is_virtual = (vol.root_tree_type & 0x4000_0000) == 0;

        let mut ino_recs = Vec::new();
        self.fs_tree_scan_obj(vol_omap_tree, vol.root_tree_oid, is_virtual, None, ino, J_TYPE_INODE, &mut ino_recs, 0)?;
        let inode_val = ino_recs.first().map(|(_, v)| v.as_slice()).unwrap_or(&[]);
        // private_id (+8 in j_inode_val_t) is the key for extent lookup
        let private_id = if inode_val.len() >= 16 { r_u64(inode_val, 8) } else { ino };
        let (dstream_size, compressed) = parse_inode_size(inode_val);

        let mut runs: Vec<(u64, u64, u64)> = Vec::new();
        if vol.fext_tree_oid != 0 {
            self.fext_tree_scan(vol.fext_tree_oid, private_id, &mut runs, 0)?;
        }
        if runs.is_empty() {
            let mut ext_recs = Vec::new();
            self.fs_tree_scan_obj(
                vol_omap_tree,
                vol.root_tree_oid,
                is_virtual,
                None,
                private_id,
                J_TYPE_FILE_EXTENT,
                &mut ext_recs,
                0,
            )?;
            for (k, v) in ext_recs {
                if k.len() >= 16 && v.len() >= 16 {
                    runs.push((r_u64(&k, 8), r_u64(&v, 0) & 0x00FF_FFFF_FFFF_FFFF, r_u64(&v, 8)));
                }
            }
        }
        runs.sort_by_key(|r| r.0);
        let mapped_end = runs.iter().map(|r| r.0.saturating_add(r.1)).max().unwrap_or(0);
        Ok(ApfsFileLayout {
            inode: ino,
            logical_size: dstream_size.unwrap_or(mapped_end),
            compressed: compressed && runs.is_empty(),
            runs,
        })
    }

    /// Stream up to `limit` bytes of a file into `out`, filling sparse holes with zeros.
    /// Returns the number of bytes written.
    fn copy_layout_to<W: Write>(
        &mut self,
        layout: &ApfsFileLayout,
        path: &str,
        limit: u64,
        out: &mut W,
    ) -> Result<u64> {
        if layout.compressed {
            bail!("'{}' is stored with APFS compression, which this reader can't unpack yet", path);
        }
        let end = layout.logical_size.min(limit);
        let mut buf = vec![0u8; 1024 * 1024];
        let mut pos = 0u64;
        for &(logical, len, phys_blk) in &layout.runs {
            if pos >= end {
                break;
            }
            if logical > pos {
                let gap = (logical.min(end)) - pos;
                pos += write_zeros(out, gap)?;
            }
            let run_end = logical.saturating_add(len).min(end);
            while pos < run_end {
                let want = (run_end - pos).min(buf.len() as u64) as usize;
                if phys_blk == 0 {
                    buf[..want].fill(0);
                } else {
                    let off = phys_blk
                        .checked_mul(self.block_size as u64)
                        .and_then(|o| o.checked_add(self.part_offset))
                        .and_then(|o| o.checked_add(pos - logical))
                        .context("APFS extent address overflow")?;
                    self.inner.seek(SeekFrom::Start(off))?;
                    self.inner.read_exact(&mut buf[..want])?;
                }
                out.write_all(&buf[..want])?;
                pos += want as u64;
            }
        }
        if pos < end {
            bail!(
                "'{}' is {} bytes but only {} bytes could be located on disk",
                path,
                layout.logical_size,
                pos
            );
        }
        Ok(pos)
    }

    /// Copy a whole file into `out` without holding it in memory. Returns the file's exact length.
    pub fn copy_file_to<W: Write>(
        &mut self,
        vol: &ApfsVolumeSummary,
        path: &str,
        out: &mut W,
    ) -> Result<u64> {
        let layout = self.file_layout(vol, path)?;
        self.copy_layout_to(&layout, path, u64::MAX, out)
    }

    /// Read at most `max_bytes` of a file. Returns `(inode, true file length, bytes)`.
    pub fn read_file_bytes_by_path(
        &mut self,
        vol: &ApfsVolumeSummary,
        path: &str,
        max_bytes: usize,
    ) -> Result<(u64, u64, Vec<u8>)> {
        let layout = self.file_layout(vol, path)?;
        let mut out = Vec::new();
        self.copy_layout_to(&layout, path, max_bytes as u64, &mut out)?;
        Ok((layout.inode, layout.logical_size, out))
    }

    pub fn read_file_by_path(
        &mut self,
        vol: &ApfsVolumeSummary,
        path: &str,
        max_bytes: usize,
    ) -> Result<ApfsFilePreview> {
        let (ino, total_size, out) = self.read_file_bytes_by_path(vol, path, max_bytes)?;
        let truncated = total_size > max_bytes as u64;
        let trimmed = out.as_slice();
        let non_text = trimmed
            .iter()
            .take(512)
            .filter(|&&b| b < 0x09 || (b > 0x0D && b < 0x20))
            .count();
        let is_binary = !trimmed.is_empty() && non_text * 10 > trimmed.len().min(512);
        let text_preview = String::from_utf8_lossy(trimmed).to_string();
        let hex_preview = format_hex_dump(&out, 4096);
        Ok(ApfsFilePreview {
            path: path.to_string(),
            inode: ino,
            size_bytes: total_size,
            text_preview,
            hex_preview,
            is_binary,
            truncated,
        })
    }

    /// Reads the APFS Space Manager (`spaceman`) chunk-info bitmaps and returns mathematically
    /// self-verified allocated byte ranges (absolute disk offsets) so sparse backups can skip
    /// unallocated APFS free space without reading it from disk.
    ///
    /// Every checkpoint map, spaceman header, CAB, and CIB is verified with APFS Fletcher-64,
    /// and total/free block counts are cross-checked against every bitmap block. If any check
    /// fails (e.g. Fusion tier-2 or checkpoint tree), returns `Err` so the caller safely falls
    /// back to a full scan with zero-block skipping.
    pub fn read_allocated_byte_ranges(&mut self, merge_gap_bytes: u64) -> Result<ApfsAllocationPlan> {
        let bs = self.block_size as u64;
        if (self.xp_desc_blocks & 0x8000_0000) != 0 || self.xp_desc_blocks == 0 || self.xp_desc_blocks > 4096 {
            bail!("APFS checkpoint descriptor area uses unsupported tree or invalid block count");
        }
        if self.spaceman_oid == 0 {
            bail!("APFS superblock has zero spaceman OID");
        }

        // 1. Find spaceman physical address & byte length from checkpoint map matching latest_xid
        let desc_len = if self.xp_desc_len > 0 && self.xp_desc_len <= self.xp_desc_blocks {
            self.xp_desc_len
        } else {
            self.xp_desc_blocks
        };
        let mut sm_loc: Option<(u64, u32)> = None;
        for k in 0..desc_len {
            let idx = (self.xp_desc_index.wrapping_add(k)) % self.xp_desc_blocks;
            let paddr = self.xp_desc_base.checked_add(idx as u64).context("xp_desc overflow")?;
            let blk = self.read_block(paddr)?;
            let o_type = r_u32(&blk, 24) & OBJ_TYPE_MASK;
            let o_xid = r_u64(&blk, 16);
            if o_type == OBJ_TYPE_CHECKPOINT_MAP && o_xid == self.latest_xid {
                if !verify_apfs_fletcher64(&blk) {
                    bail!("APFS checkpoint map Fletcher-64 mismatch at block {}", paddr);
                }
                let cpm_count = r_u32(&blk, 36) as usize;
                for j in 0..cpm_count {
                    let off = 40 + j * 40;
                    if off + 40 > blk.len() {
                        break;
                    }
                    let cpm_size = r_u32(&blk, off + 8);
                    let cpm_oid = r_u64(&blk, off + 24);
                    let cpm_paddr = r_u64(&blk, off + 32);
                    if cpm_oid == self.spaceman_oid {
                        sm_loc = Some((cpm_paddr, cpm_size));
                        break;
                    }
                }
                if sm_loc.is_some() {
                    break;
                }
            }
        }
        let (sm_paddr, sm_size_raw) = sm_loc.context("Could not locate APFS spaceman in latest checkpoint map")?;
        let sm_size = (sm_size_raw as usize).max(self.block_size as usize);
        if sm_size > 16 * 1024 * 1024 || sm_size % (self.block_size as usize) != 0 {
            bail!("Unexpected APFS spaceman size: {}", sm_size);
        }

        // 2. Read & verify spaceman_phys_t
        let mut sm_buf = vec![0u8; sm_size];
        let sm_off = self
            .part_offset
            .checked_add(sm_paddr.saturating_mul(bs))
            .context("spaceman offset overflow")?;
        self.inner.seek(SeekFrom::Start(sm_off))?;
        self.inner.read_exact(&mut sm_buf)?;
        let sm_type = r_u32(&sm_buf, 24) & OBJ_TYPE_MASK;
        if sm_type != OBJ_TYPE_SPACEMAN {
            bail!("Expected APFS spaceman object (0x05), got 0x{:x}", sm_type);
        }
        if !verify_apfs_fletcher64(&sm_buf) {
            bail!("APFS spaceman Fletcher-64 checksum mismatch");
        }
        if sm_buf.len() < 200 {
            bail!("APFS spaceman object too small");
        }

        let sm_block_size = r_u32(&sm_buf, 32);
        if sm_block_size != self.block_size {
            bail!("APFS spaceman block size {} != container block size {}", sm_block_size, self.block_size);
        }
        // sm_dev[0] (SD_MAIN) at +48, sm_dev[1] (SD_TIER2) at +96
        let dev0_blocks = r_u64(&sm_buf, 48);
        let dev0_cib_count = r_u32(&sm_buf, 48 + 16) as usize;
        let dev0_cab_count = r_u32(&sm_buf, 48 + 20) as usize;
        let dev0_free_count = r_u64(&sm_buf, 48 + 24);
        let dev0_addr_offset = r_u32(&sm_buf, 48 + 32) as usize;
        let dev1_blocks = r_u64(&sm_buf, 96);

        if dev1_blocks != 0 {
            bail!("APFS Fusion Drive (tier-2) detected — falling back to full scan");
        }
        if dev0_blocks != self.block_count {
            bail!(
                "APFS spaceman block count {} != container block count {}",
                dev0_blocks,
                self.block_count
            );
        }

        let sm_ip_block_count = r_u64(&sm_buf, 152);
        let sm_ip_bm_block_count = r_u32(&sm_buf, 164) as u64;
        let sm_ip_bm_base = r_u64(&sm_buf, 168);
        let sm_ip_base = r_u64(&sm_buf, 176);

        // 3. Collect physical addresses of all Chunk Info Blocks (CIBs)
        let mut cib_paddrs: Vec<u64> = Vec::with_capacity(dev0_cib_count);
        if dev0_cab_count > 0 {
            for i in 0..dev0_cab_count {
                let off = dev0_addr_offset + i * 8;
                if off + 8 > sm_buf.len() {
                    bail!("CAB address table exceeds spaceman object bounds");
                }
                let cab_paddr = r_u64(&sm_buf, off);
                let cab_blk = self.read_block(cab_paddr)?;
                if (r_u32(&cab_blk, 24) & OBJ_TYPE_MASK) != OBJ_TYPE_SPACEMAN_CAB {
                    bail!("Expected APFS CAB object (0x06) at block {}", cab_paddr);
                }
                if !verify_apfs_fletcher64(&cab_blk) {
                    bail!("APFS CAB Fletcher-64 checksum mismatch at block {}", cab_paddr);
                }
                let cab_cib_count = r_u32(&cab_blk, 36) as usize;
                for j in 0..cab_cib_count {
                    let coff = 40 + j * 8;
                    if coff + 8 > cab_blk.len() {
                        bail!("CAB CIB list exceeds block bounds");
                    }
                    cib_paddrs.push(r_u64(&cab_blk, coff));
                }
            }
        } else {
            for i in 0..dev0_cib_count {
                let off = dev0_addr_offset + i * 8;
                if off + 8 > sm_buf.len() {
                    bail!("CIB address table exceeds spaceman object bounds");
                }
                cib_paddrs.push(r_u64(&sm_buf, off));
            }
        }
        if cib_paddrs.len() != dev0_cib_count {
            bail!(
                "Resolved {} CIBs but spaceman expected {}",
                cib_paddrs.len(),
                dev0_cib_count
            );
        }

        // 4. Parse every CIB + bitmap block with strict accounting verification
        let mut block_ranges: Vec<(u64, u64)> = Vec::new();
        let mut sum_blocks: u64 = 0;
        let mut sum_free: u64 = 0;

        for cib_paddr in cib_paddrs {
            let cib_blk = self.read_block(cib_paddr)?;
            if (r_u32(&cib_blk, 24) & OBJ_TYPE_MASK) != OBJ_TYPE_SPACEMAN_CIB {
                bail!("Expected APFS CIB object (0x07) at block {}", cib_paddr);
            }
            if !verify_apfs_fletcher64(&cib_blk) {
                bail!("APFS CIB Fletcher-64 checksum mismatch at block {}", cib_paddr);
            }
            let chunk_count = r_u32(&cib_blk, 36) as usize;
            for j in 0..chunk_count {
                let off = 40 + j * 32;
                if off + 32 > cib_blk.len() {
                    bail!("CIB chunk_info array exceeds block bounds");
                }
                let ci_addr = r_u64(&cib_blk, off + 8);
                let ci_block_count = r_u32(&cib_blk, off + 16) as u64;
                let ci_free_count = r_u32(&cib_blk, off + 20) as u64;
                let ci_bitmap_addr = r_u64(&cib_blk, off + 24);

                if ci_free_count > ci_block_count || ci_addr.saturating_add(ci_block_count) > self.block_count {
                    bail!("Invalid APFS chunk_info bounds at chunk addr {}", ci_addr);
                }
                sum_blocks += ci_block_count;
                sum_free += ci_free_count;

                if ci_bitmap_addr == 0 {
                    // APFS spec: ci_bitmap_addr == 0 means the entire chunk is unallocated
                    if ci_free_count != ci_block_count {
                        bail!(
                            "APFS chunk at {} has bitmap_addr=0 but free_count {} != block_count {}",
                            ci_addr,
                            ci_free_count,
                            ci_block_count
                        );
                    }
                    continue;
                }
                if ci_free_count == 0 {
                    block_ranges.push((ci_addr, ci_addr + ci_block_count));
                    continue;
                }

                // Partially allocated chunk: scan its 1-bit-per-block bitmap
                let bm = self.read_block(ci_bitmap_addr)?;
                if (bm.len() as u64) * 8 < ci_block_count {
                    bail!("APFS bitmap block too small for {} blocks", ci_block_count);
                }
                let mut counted_free: u64 = 0;
                let mut run_start: Option<u64> = None;
                let full_bytes = (ci_block_count / 8) as usize;
                for byte_idx in 0..full_bytes {
                    let byte = bm[byte_idx];
                    if byte == 0x00 {
                        counted_free += 8;
                        if let Some(rs) = run_start.take() {
                            block_ranges.push((rs, ci_addr + (byte_idx as u64) * 8));
                        }
                    } else if byte == 0xFF {
                        if run_start.is_none() {
                            run_start = Some(ci_addr + (byte_idx as u64) * 8);
                        }
                    } else {
                        for bit in 0..8u64 {
                            let blk = ci_addr + (byte_idx as u64) * 8 + bit;
                            if (byte & (1 << bit)) != 0 {
                                if run_start.is_none() {
                                    run_start = Some(blk);
                                }
                            } else {
                                counted_free += 1;
                                if let Some(rs) = run_start.take() {
                                    block_ranges.push((rs, blk));
                                }
                            }
                        }
                    }
                }
                // Trailing bits if ci_block_count is not a multiple of 8
                for b in ((full_bytes as u64) * 8)..ci_block_count {
                    let byte = bm[(b / 8) as usize];
                    let blk = ci_addr + b;
                    if (byte & (1 << (b % 8))) != 0 {
                        if run_start.is_none() {
                            run_start = Some(blk);
                        }
                    } else {
                        counted_free += 1;
                        if let Some(rs) = run_start.take() {
                            block_ranges.push((rs, blk));
                        }
                    }
                }
                if let Some(rs) = run_start {
                    block_ranges.push((rs, ci_addr + ci_block_count));
                }
                if counted_free != ci_free_count {
                    bail!(
                        "APFS chunk bitmap verification failed at {}: counted {} free bits != header {}",
                        ci_addr,
                        counted_free,
                        ci_free_count
                    );
                }
            }
        }

        if sum_blocks != dev0_blocks || sum_free != dev0_free_count {
            bail!(
                "APFS spaceman accounting mismatch: summed {}/{} vs header {}/{}",
                sum_free,
                sum_blocks,
                dev0_free_count,
                dev0_blocks
            );
        }

        // 5. Unconditionally protect critical APFS container metadata regions
        let edge = 1024u64.min(self.block_count);
        block_ranges.push((0, edge));
        block_ranges.push((self.block_count.saturating_sub(edge), self.block_count));
        block_ranges.push((
            self.xp_desc_base,
            (self.xp_desc_base + self.xp_desc_blocks as u64).min(self.block_count),
        ));
        if (self.xp_data_blocks & 0x8000_0000) == 0 && self.xp_data_blocks > 0 {
            block_ranges.push((
                self.xp_data_base,
                (self.xp_data_base + self.xp_data_blocks as u64).min(self.block_count),
            ));
        }
        if sm_ip_block_count > 0 && sm_ip_base < self.block_count {
            block_ranges.push((
                sm_ip_base,
                sm_ip_base.saturating_add(sm_ip_block_count).min(self.block_count),
            ));
        }
        if sm_ip_bm_block_count > 0 && sm_ip_bm_base < self.block_count {
            block_ranges.push((
                sm_ip_bm_base,
                sm_ip_bm_base.saturating_add(sm_ip_bm_block_count).min(self.block_count),
            ));
        }

        // Convert to sorted, merged absolute byte ranges
        let mut byte_ranges: Vec<(u64, u64)> = block_ranges
            .into_iter()
            .filter(|(s, e)| e > s)
            .map(|(s, e)| (self.part_offset + s * bs, self.part_offset + e * bs))
            .collect();
        byte_ranges.sort_by_key(|r| r.0);

        let mut merged: Vec<(u64, u64)> = Vec::with_capacity(byte_ranges.len());
        for (s, e) in byte_ranges {
            if let Some(last) = merged.last_mut() {
                if s <= last.1.saturating_add(merge_gap_bytes) {
                    if e > last.1 {
                        last.1 = e;
                    }
                    continue;
                }
            }
            merged.push((s, e));
        }

        Ok(ApfsAllocationPlan {
            block_size: self.block_size,
            total_blocks: self.block_count,
            free_blocks: dev0_free_count,
            allocated_blocks: self.block_count.saturating_sub(dev0_free_count),
            byte_ranges: merged,
        })
    }
}

fn extract_plist_string(xml: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{}</key>", key);
    let idx = xml.find(&needle)?;
    let rest = &xml[idx + needle.len()..];
    let s1 = rest.find("<string>")?;
    let s2 = rest[s1 + 8..].find("</string>")?;
    Some(rest[s1 + 8..s1 + 8 + s2].trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn w_u32(buf: &mut [u8], off: usize, v: u32) {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn w_u64(buf: &mut [u8], off: usize, v: u64) {
        buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }
    fn seal_block(buf: &mut [u8]) {
        let cksum = compute_apfs_fletcher64(buf);
        w_u64(buf, 0, cksum);
    }

    #[test]
    fn inode_size_comes_from_the_dstream_field() {
        // Two extended fields: a 5-byte name (padded to 8), then the data stream
        let mut v = vec![0u8; 92];
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&0u16.to_le_bytes());
        v.extend_from_slice(&[4, 0, 5, 0]);
        v.extend_from_slice(&[INO_EXT_TYPE_DSTREAM, 0, 40, 0]);
        v.extend_from_slice(b"note\0\0\0\0");
        v.extend_from_slice(&1234u64.to_le_bytes());
        v.extend_from_slice(&4096u64.to_le_bytes());
        v.extend_from_slice(&[0u8; 24]);
        assert_eq!(parse_inode_size(&v), (Some(1234), false));

        v[68..72].copy_from_slice(&UF_COMPRESSED.to_le_bytes());
        assert_eq!(parse_inode_size(&v), (Some(1234), true));
        assert_eq!(parse_inode_size(&v[..80]), (None, true));
        assert_eq!(parse_inode_size(&[]), (None, false));
    }

    fn reader_over(disk: Vec<u8>) -> ApfsReader<std::io::Cursor<Vec<u8>>> {
        ApfsReader {
            inner: std::io::Cursor::new(disk),
            part_offset: 0,
            block_size: 4096,
            block_count: 16,
            container_uuid: String::new(),
            latest_xid: 0,
            container_omap_tree_paddr: 0,
            fs_oids: Vec::new(),
            xp_desc_blocks: 0,
            xp_desc_base: 0,
            xp_data_blocks: 0,
            xp_data_base: 0,
            xp_desc_index: 0,
            xp_desc_len: 0,
            spaceman_oid: 0,
        }
    }

    #[test]
    fn files_are_copied_at_their_exact_length_with_holes_zeroed() {
        let mut disk = vec![0xEEu8; 16 * 4096];
        disk[2 * 4096..3 * 4096].fill(0x11);
        disk[5 * 4096..6 * 4096].fill(0x22);
        let mut r = reader_over(disk);
        // Block 0 -> disk block 2, block 1 is a hole, block 2 -> disk block 5, ends 100 bytes in
        let layout = ApfsFileLayout {
            inode: 1,
            logical_size: 2 * 4096 + 100,
            compressed: false,
            runs: vec![(0, 4096, 2), (2 * 4096, 4096, 5)],
        };
        let mut out = Vec::new();
        assert_eq!(r.copy_layout_to(&layout, "/f", u64::MAX, &mut out).unwrap(), 2 * 4096 + 100);
        assert_eq!(out.len(), 2 * 4096 + 100);
        assert!(out[..4096].iter().all(|&b| b == 0x11));
        assert!(out[4096..2 * 4096].iter().all(|&b| b == 0));
        assert!(out[2 * 4096..].iter().all(|&b| b == 0x22));

        let mut head = Vec::new();
        assert_eq!(r.copy_layout_to(&layout, "/f", 10, &mut head).unwrap(), 10);

        // Missing extents and compressed files are errors, never short or empty output
        let short = ApfsFileLayout { runs: vec![(0, 4096, 2)], ..layout.clone() };
        assert!(r.copy_layout_to(&short, "/f", u64::MAX, &mut Vec::new()).is_err());
        let packed = ApfsFileLayout { compressed: true, runs: Vec::new(), ..layout };
        assert!(r.copy_layout_to(&packed, "/f", u64::MAX, &mut Vec::new()).is_err());
    }

    #[test]
    fn fletcher64_and_spaceman_allocation_scan_work() {
        let bs = 4096usize;
        let total_blocks = 8192u64; // 32 MiB synthetic APFS container
        let part_offset = 65536u64;
        let mut disk = vec![0u8; part_offset as usize + (total_blocks as usize) * bs];

        let put_blk = |disk: &mut [u8], paddr: u64, data: &[u8]| {
            let off = part_offset as usize + (paddr as usize) * bs;
            disk[off..off + bs].copy_from_slice(data);
        };

        // Block 10: container omap
        let mut omap = vec![0u8; bs];
        w_u64(&mut omap, 48, 11);
        put_blk(&mut disk, 10, &omap);

        // Block 20: checkpoint map (xid = 42) mapping spaceman OID 100 -> paddr 30
        let mut cpm = vec![0u8; bs];
        w_u64(&mut cpm, 16, 42);
        w_u32(&mut cpm, 24, OBJ_TYPE_CHECKPOINT_MAP);
        w_u32(&mut cpm, 36, 1); // cpm_count
        w_u32(&mut cpm, 40 + 8, bs as u32); // cpm_size
        w_u64(&mut cpm, 40 + 24, 100); // cpm_oid
        w_u64(&mut cpm, 40 + 32, 30); // cpm_paddr
        seal_block(&mut cpm);
        assert!(verify_apfs_fletcher64(&cpm));
        put_blk(&mut disk, 20, &cpm);

        // Block 31: CIB with 2 chunks of 4096 blocks each
        // Chunk 0 (0..4096): bitmap at block 32, blocks 0..16 and 2048..2064 allocated (32 allocated, 4064 free)
        // Chunk 1 (4096..8192): completely free (ci_bitmap_addr = 0, free = 4096)
        let mut bm = vec![0u8; bs];
        bm[0] = 0xFF; // blocks 0..8
        bm[1] = 0xFF; // blocks 8..16
        bm[256] = 0xFF; // blocks 2048..2056
        bm[257] = 0xFF; // blocks 2056..2064
        put_blk(&mut disk, 32, &bm);

        let mut cib = vec![0u8; bs];
        w_u32(&mut cib, 24, OBJ_TYPE_SPACEMAN_CIB);
        w_u32(&mut cib, 36, 2); // 2 chunk_info_t
        // chunk 0
        w_u64(&mut cib, 40 + 8, 0);
        w_u32(&mut cib, 40 + 16, 4096);
        w_u32(&mut cib, 40 + 20, 4064);
        w_u64(&mut cib, 40 + 24, 32);
        // chunk 1 (all free)
        w_u64(&mut cib, 40 + 32 + 8, 4096);
        w_u32(&mut cib, 40 + 32 + 16, 4096);
        w_u32(&mut cib, 40 + 32 + 20, 4096);
        w_u64(&mut cib, 40 + 32 + 24, 0);
        seal_block(&mut cib);
        put_blk(&mut disk, 31, &cib);

        // Block 30: spaceman_phys_t
        let mut sm = vec![0u8; bs];
        w_u64(&mut sm, 16, 42);
        w_u32(&mut sm, 24, OBJ_TYPE_SPACEMAN);
        w_u32(&mut sm, 32, bs as u32); // sm_block_size
        w_u64(&mut sm, 48, total_blocks); // sm_dev[0].sm_block_count
        w_u64(&mut sm, 48 + 8, 2); // sm_chunk_count
        w_u32(&mut sm, 48 + 16, 1); // sm_cib_count
        w_u32(&mut sm, 48 + 20, 0); // sm_cab_count
        w_u64(&mut sm, 48 + 24, 4064 + 4096); // sm_free_count
        w_u32(&mut sm, 48 + 32, 256); // sm_addr_offset
        w_u64(&mut sm, 256, 31); // CIB 0 paddr = 31
        seal_block(&mut sm);
        put_blk(&mut disk, 30, &sm);

        // Block 0: NXSB superblock
        let mut sb = vec![0u8; bs];
        w_u64(&mut sb, 16, 42);
        w_u32(&mut sb, 24, OBJ_TYPE_NX_SUPERBLOCK);
        sb[32..36].copy_from_slice(b"NXSB");
        w_u32(&mut sb, 36, bs as u32);
        w_u64(&mut sb, 40, total_blocks);
        w_u32(&mut sb, 104, 4); // xp_desc_blocks
        w_u32(&mut sb, 108, 4); // xp_data_blocks
        w_u64(&mut sb, 112, 20); // xp_desc_base
        w_u64(&mut sb, 120, 30); // xp_data_base
        w_u32(&mut sb, 136, 0); // xp_desc_index
        w_u32(&mut sb, 140, 2); // xp_desc_len
        w_u64(&mut sb, 152, 100); // nx_spaceman_oid
        w_u64(&mut sb, 160, 10); // nx_omap_oid
        seal_block(&mut sb);
        put_blk(&mut disk, 0, &sb);

        let mut reader = ApfsReader::open(Cursor::new(disk), part_offset).unwrap();
        let plan = reader.read_allocated_byte_ranges(0).unwrap();
        assert_eq!(plan.total_blocks, total_blocks);
        assert_eq!(plan.free_blocks, 8160);
        assert_eq!(plan.allocated_blocks, 32);
        // Must include blocks 2048..2064 and skip middle free region (e.g. blocks 4096..7000)
        let target_alloc = part_offset + 2048 * (bs as u64);
        assert!(plan.byte_ranges.iter().any(|&(s, e)| target_alloc >= s && target_alloc < e));
        let target_free = part_offset + 5000 * (bs as u64);
        assert!(!plan.byte_ranges.iter().any(|&(s, e)| target_free >= s && target_free < e));
    }
}
