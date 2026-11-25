use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};

const OBJ_TYPE_MASK: u32 = 0x0000_FFFF;
const OBJ_TYPE_NX_SUPERBLOCK: u32 = 0x01;
const OBJ_TYPE_FS: u32 = 0x0D;

const BTNODE_ROOT: u16 = 0x0001;
const BTNODE_LEAF: u16 = 0x0002;
const BTNODE_FIXED_KV_SIZE: u16 = 0x0004;

const APFS_ROOT_DIR_INO: u64 = 2;
const J_TYPE_INODE: u8 = 3;
const J_TYPE_FILE_EXTENT: u8 = 8;
const J_TYPE_DIR_REC: u8 = 9;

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

pub struct ApfsReader<R: Read + Seek> {
    inner: R,
    part_offset: u64,
    pub block_size: u32,
    pub block_count: u64,
    pub container_uuid: String,
    pub latest_xid: u64,
    pub container_omap_tree_paddr: u64,
    pub fs_oids: Vec<u64>,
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
        if depth > 10 || out.len() > 4096 {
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
        if depth > 10 || out.len() > 2048 {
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

    pub fn read_file_bytes_by_path(
        &mut self,
        vol: &ApfsVolumeSummary,
        path: &str,
        max_bytes: usize,
    ) -> Result<(u64, u64, Vec<u8>)> {
        let (ino, kind) = self.resolve_path_inode(vol, path)?;
        if kind == "dir" {
            bail!("'{}' is a directory, not a file", path);
        }
        let vol_omap_tree = self.volume_omap_tree_paddr(vol)?;
        let is_virtual = (vol.root_tree_type & 0x4000_0000) == 0;

        // Get private_id from INODE record (+8 in j_inode_val_t) for extent lookup
        let mut ino_recs = Vec::new();
        self.fs_tree_scan_obj(vol_omap_tree, vol.root_tree_oid, is_virtual, None, ino, J_TYPE_INODE, &mut ino_recs, 0)?;
        let private_id = ino_recs
            .first()
            .and_then(|(_, v)| if v.len() >= 16 { Some(r_u64(v, 8)) } else { None })
            .unwrap_or(ino);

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

        let mut out = Vec::new();
        let mut total_size = 0u64;
        for (_, ext_len, phys_blk) in runs {
            total_size = total_size.saturating_add(ext_len);
            if out.len() >= max_bytes {
                continue;
            }
            let want = (ext_len as usize).min(max_bytes - out.len());
            if phys_blk == 0 {
                out.resize(out.len() + want, 0);
            } else {
                let mut tmp = vec![0u8; want];
                let off = self.part_offset + phys_blk * (self.block_size as u64);
                self.inner.seek(SeekFrom::Start(off))?;
                self.inner.read_exact(&mut tmp)?;
                out.extend_from_slice(&tmp);
            }
        }
        Ok((ino, total_size, out))
    }

    pub fn read_file_by_path(
        &mut self,
        vol: &ApfsVolumeSummary,
        path: &str,
        max_bytes: usize,
    ) -> Result<ApfsFilePreview> {
        let (ino, total_size, out) = self.read_file_bytes_by_path(vol, path, max_bytes)?;
        let truncated = total_size > max_bytes as u64;
        let trimmed = match out.iter().rposition(|&b| b != 0) {
            Some(last) => &out[..=last],
            None => &[],
        };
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
}

fn extract_plist_string(xml: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{}</key>", key);
    let idx = xml.find(&needle)?;
    let rest = &xml[idx + needle.len()..];
    let s1 = rest.find("<string>")?;
    let s2 = rest[s1 + 8..].find("</string>")?;
    Some(rest[s1 + 8..s1 + 8 + s2].trim().to_string())
}
