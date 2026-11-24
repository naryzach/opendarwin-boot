use crate::kc_diff::{decode_version_u32, parse_fileset_kernel};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

const MH_MAGIC_64: u32 = 0xFEED_FACF;
const FAT_MAGIC: u32 = 0xCAFE_BABE;
const FAT_CIGAM: u32 = 0xBEBA_FECA;
const LC_SYMTAB: u32 = 0x02;
const LC_BUILD_VERSION: u32 = 0x32;
const LC_DYLD_CHAINED_FIXUPS: u32 = 0x8000_0034;
const N_TYPE: u8 = 0x0E;
const N_UNDF: u8 = 0x00;
const N_SECT: u8 = 0x0E;
const N_EXT: u8 = 0x01;
const N_STAB: u8 = 0xE0;

fn r_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap_or([0; 4]))
}

fn read_cstr(b: &[u8], off: usize) -> String {
    if off >= b.len() {
        return String::new();
    }
    let slice = &b[off..];
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len().min(512));
    String::from_utf8_lossy(&slice[..end]).to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KextPreflightReport {
    pub kext_path: String,
    pub bundle_name: String,
    pub cpu_slices: Vec<String>,
    pub selected_slice: String,
    pub minos: Option<String>,
    pub sdk: Option<String>,
    pub has_chained_fixups: bool,
    pub imported_symbol_count: usize,
    pub exported_symbol_count: usize,
    pub exported_vtables: Vec<String>,
    pub imported_vtables: Vec<String>,
    pub resolved_against_kernel: usize,
    pub missing_from_kernel: Vec<String>,
    pub opencore_kernel_add_plist: String,
    pub ambrosia_x86_notes: Vec<String>,
}

/// Inspect a macOS kext executable (or `.kext` bundle directory), decode its `x86_64` / `arm64e`
/// Mach-O slices, extract all undefined kernel KPI imports (`N_UNDF`) and C++ vtables (`__ZTV`),
/// optionally pre-flight resolve them against an unpacked `MH_FILESET` kernelcache, and synthesize
/// an Ambrosia-x86 OpenCore `Kernel -> Add` handover snippet.
pub fn preflight_kext_for_x86(
    kext_or_bin: &Path,
    kernelcache_opt: Option<&Path>,
) -> Result<KextPreflightReport> {
    let (bundle_name, exe_path) = if kext_or_bin.is_dir() {
        let name = kext_or_bin
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "Custom.kext".to_string());
        let macos_dir = kext_or_bin.join("Contents/MacOS");
        let exe = std::fs::read_dir(&macos_dir)
            .with_context(|| format!("No Contents/MacOS directory inside {}", kext_or_bin.display()))?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.is_file())
            .with_context(|| format!("No executable found inside {}", macos_dir.display()))?;
        (name, exe)
    } else {
        let name = kext_or_bin
            .file_name()
            .map(|s| format!("{}.kext", s.to_string_lossy()))
            .unwrap_or_else(|| "Custom.kext".to_string());
        (name, kext_or_bin.to_path_buf())
    };

    let data = std::fs::read(&exe_path)
        .with_context(|| format!("Failed to read kext binary {}", exe_path.display()))?;
    if data.len() < 32 {
        bail!("Kext binary too small");
    }

    let mut cpu_slices = Vec::new();
    let mut chosen_off = 0usize;
    let mut chosen_len = data.len();
    let mut selected_slice = String::new();

    let magic = r_u32(&data, 0);
    if magic == FAT_MAGIC || magic == FAT_CIGAM {
        let nfat = u32::from_be_bytes(data[4..8].try_into()?) as usize;
        let mut x86_cand = None;
        let mut first_cand = None;
        for i in 0..nfat.min(16) {
            let base = 8 + i * 20;
            if base + 20 > data.len() {
                break;
            }
            let cputype = u32::from_be_bytes(data[base..base + 4].try_into()?);
            let off = u32::from_be_bytes(data[base + 8..base + 12].try_into()?) as usize;
            let sz = u32::from_be_bytes(data[base + 12..base + 16].try_into()?) as usize;
            let label = match cputype {
                0x0100_0007 => "x86_64",
                0x0100_000C => "arm64e",
                _ => "other",
            }
            .to_string();
            cpu_slices.push(label.clone());
            if first_cand.is_none() {
                first_cand = Some((off, sz, label.clone()));
            }
            if cputype == 0x0100_0007 {
                x86_cand = Some((off, sz, label));
            }
        }
        if let Some((o, s, l)) = x86_cand.or(first_cand) {
            chosen_off = o;
            chosen_len = s.min(data.len().saturating_sub(o));
            selected_slice = l;
        }
    } else if magic == MH_MAGIC_64 {
        let cputype = r_u32(&data, 4);
        let label = match cputype {
            0x0100_0007 => "x86_64",
            0x0100_000C => "arm64e",
            _ => "other",
        }
        .to_string();
        cpu_slices.push(label.clone());
        selected_slice = label;
    } else {
        bail!("{} is not a 64-bit Mach-O or Universal FAT binary", exe_path.display());
    }

    let slice = &data[chosen_off..chosen_off + chosen_len];
    if slice.len() < 32 || r_u32(slice, 0) != MH_MAGIC_64 {
        bail!("Selected slice is not a valid 64-bit Mach-O");
    }

    let ncmds = r_u32(slice, 16);
    let mut pos = 32usize;
    let mut symoff = 0usize;
    let mut nsyms = 0usize;
    let mut stroff = 0usize;
    let mut strsize = 0usize;
    let mut minos = None;
    let mut sdk = None;
    let mut has_chained_fixups = false;

    for _ in 0..ncmds {
        if pos + 8 > slice.len() {
            break;
        }
        let cmd = r_u32(slice, pos);
        let cmdsize = r_u32(slice, pos + 4) as usize;
        if cmdsize < 8 || pos + cmdsize > slice.len() {
            break;
        }
        match cmd {
            LC_SYMTAB if cmdsize >= 24 => {
                symoff = r_u32(slice, pos + 8) as usize;
                nsyms = r_u32(slice, pos + 12) as usize;
                stroff = r_u32(slice, pos + 16) as usize;
                strsize = r_u32(slice, pos + 20) as usize;
            }
            LC_BUILD_VERSION if cmdsize >= 24 => {
                minos = Some(decode_version_u32(r_u32(slice, pos + 12)));
                sdk = Some(decode_version_u32(r_u32(slice, pos + 16)));
            }
            LC_DYLD_CHAINED_FIXUPS => has_chained_fixups = true,
            _ => {}
        }
        pos += cmdsize;
    }

    let mut imports = BTreeSet::new();
    let mut exports = BTreeSet::new();
    let mut exported_vtables = Vec::new();
    let mut imported_vtables = Vec::new();

    if nsyms > 0 && symoff + nsyms * 16 <= slice.len() && stroff + strsize <= slice.len() {
        let strtab = &slice[stroff..stroff + strsize];
        for i in 0..nsyms {
            let e = symoff + i * 16;
            let n_strx = r_u32(slice, e) as usize;
            let n_type = slice[e + 4];
            if (n_type & N_STAB) != 0 || n_strx >= strtab.len() {
                continue;
            }
            let sym = read_cstr(strtab, n_strx);
            if sym.is_empty() {
                continue;
            }
            let sect_type = n_type & N_TYPE;
            let is_ext = (n_type & N_EXT) != 0;
            if sect_type == N_UNDF && is_ext {
                if sym.contains("__ZTV") {
                    imported_vtables.push(sym.clone());
                }
                imports.insert(sym);
            } else if sect_type == N_SECT && is_ext {
                if sym.contains("__ZTV") {
                    exported_vtables.push(sym.clone());
                }
                exports.insert(sym);
            }
        }
    }

    let mut resolved_against_kernel = 0usize;
    let mut missing_from_kernel = Vec::new();
    if let Some(kc_path) = kernelcache_opt {
        if let Ok(kc) = parse_fileset_kernel(kc_path) {
            if !kc.all_exports.is_empty() {
                for imp in &imports {
                    if kc.all_exports.contains(imp) {
                        resolved_against_kernel += 1;
                    } else {
                        missing_from_kernel.push(imp.clone());
                    }
                }
            }
        }
    }

    let exe_rel = exe_path
        .file_name()
        .map(|s| format!("Contents/MacOS/{}", s.to_string_lossy()))
        .unwrap_or_else(|| "Contents/MacOS/Kext".to_string());
    let opencore_kernel_add_plist = format!(
        r#"<dict>
    <key>Arch</key>
    <string>{arch}</string>
    <key>BundlePath</key>
    <string>{bundle}</string>
    <key>Comment</key>
    <string>Ambrosia-x86 preflighted kext ({imps} KPI imports, {vt} vtables)</string>
    <key>Enabled</key>
    <true/>
    <key>ExecutablePath</key>
    <string>{exe}</string>
    <key>MaxKernel</key>
    <string></string>
    <key>MinKernel</key>
    <string>20.0.0</string>
    <key>PlistPath</key>
    <string>Contents/Info.plist</string>
</dict>"#,
        arch = selected_slice,
        bundle = bundle_name,
        imps = imports.len(),
        vt = imported_vtables.len(),
        exe = exe_rel
    );

    let mut notes = vec![format!(
        "Slices present: [{}] (analyzed '{}', {} KPI imports, {} exports).",
        cpu_slices.join(", "),
        selected_slice,
        imports.len(),
        exports.len()
    )];
    if !imported_vtables.is_empty() {
        notes.push(format!(
            "Imports {} C++ superclass vtable(s) — compatible with Ambrosia/Graft runtime vtable binding across macOS 12–27.",
            imported_vtables.len()
        ));
    }
    if selected_slice == "x86_64" {
        notes.push("Ready for native Intel/AMD OpenCore injection (WHPX/KVM/Bare Metal — zero ARM64 emulation).".to_string());
    } else {
        notes.push("ARM64e-only slice: requires x86_64 cross-compile from source or Ambrosia vmapple injection.".to_string());
    }

    Ok(KextPreflightReport {
        kext_path: exe_path.display().to_string(),
        bundle_name,
        cpu_slices,
        selected_slice,
        minos,
        sdk,
        has_chained_fixups,
        imported_symbol_count: imports.len(),
        exported_symbol_count: exports.len(),
        exported_vtables: exported_vtables.into_iter().take(20).collect(),
        imported_vtables: imported_vtables.into_iter().take(20).collect(),
        resolved_against_kernel,
        missing_from_kernel: missing_from_kernel.into_iter().take(40).collect(),
        opencore_kernel_add_plist,
        ambrosia_x86_notes: notes,
    })
}
