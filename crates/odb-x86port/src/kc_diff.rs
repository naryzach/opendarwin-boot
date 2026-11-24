use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const MH_MAGIC_64: u32 = 0xFEED_FACF;
const LC_SYMTAB: u32 = 0x02;
const LC_FILESET_ENTRY: u32 = 0x8000_0035;
const LC_BUILD_VERSION: u32 = 0x32;
const N_TYPE: u8 = 0x0E;
const N_SECT: u8 = 0x0E;
const N_EXT: u8 = 0x01;
const N_STAB: u8 = 0xE0;

fn r_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap_or([0; 4]))
}

fn r_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap_or([0; 8]))
}

fn read_cstr(b: &[u8], off: usize) -> String {
    if off >= b.len() {
        return String::new();
    }
    let slice = &b[off..];
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len().min(512));
    String::from_utf8_lossy(&slice[..end]).to_string()
}

pub fn decode_version_u32(v: u32) -> String {
    let maj = (v >> 16) & 0xFFFF;
    let min = (v >> 8) & 0xFF;
    let pat = v & 0xFF;
    format!("{}.{}.{}", maj, min, pat)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KernelBuildInfo {
    pub path: String,
    pub cpu_type: String,
    pub fileset_count: usize,
    pub minos: Option<String>,
    pub sdk: Option<String>,
    pub kernel_exported_symbols: usize,
    pub kernel_vtables: usize,
    pub total_fileset_symbols: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolCategoryCount {
    pub category: String,
    pub count: usize,
    pub sample_symbols: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KernelDeltaReport {
    pub baseline: KernelBuildInfo,
    pub target: KernelBuildInfo,
    pub common_kext_count: usize,
    pub added_kexts: Vec<String>,
    pub removed_kexts: Vec<String>,
    pub common_kernel_symbols: usize,
    pub added_kernel_symbol_count: usize,
    pub removed_kernel_symbol_count: usize,
    pub added_by_category: Vec<SymbolCategoryCount>,
    pub removed_sample: Vec<String>,
    pub ambrosia_vtable_targets: Vec<String>,
    pub porting_readiness_notes: Vec<String>,
}

pub struct ParsedFileset {
    pub info: KernelBuildInfo,
    pub kexts: BTreeSet<String>,
    pub kernel_exports: BTreeSet<String>,
    pub all_exports: BTreeSet<String>,
    pub vtables: BTreeSet<String>,
}

fn parse_macho_symtab_exports(
    full_file: &[u8],
    header_off: usize,
    out_exports: &mut BTreeSet<String>,
    out_vtables: &mut BTreeSet<String>,
    minos_out: &mut Option<String>,
    sdk_out: &mut Option<String>,
) -> usize {
    if header_off + 32 > full_file.len() || r_u32(full_file, header_off) != MH_MAGIC_64 {
        return 0;
    }
    let ncmds = r_u32(full_file, header_off + 16);
    let mut pos = header_off + 32;
    let mut symoff = 0usize;
    let mut nsyms = 0usize;
    let mut stroff = 0usize;
    let mut strsize = 0usize;

    for _ in 0..ncmds {
        if pos + 8 > full_file.len() {
            break;
        }
        let cmd = r_u32(full_file, pos);
        let cmdsize = r_u32(full_file, pos + 4) as usize;
        if cmdsize < 8 || pos + cmdsize > full_file.len() {
            break;
        }
        match cmd {
            LC_SYMTAB if cmdsize >= 24 => {
                symoff = r_u32(full_file, pos + 8) as usize;
                nsyms = r_u32(full_file, pos + 12) as usize;
                stroff = r_u32(full_file, pos + 16) as usize;
                strsize = r_u32(full_file, pos + 20) as usize;
            }
            LC_BUILD_VERSION if cmdsize >= 24 => {
                if minos_out.is_none() {
                    *minos_out = Some(decode_version_u32(r_u32(full_file, pos + 12)));
                    *sdk_out = Some(decode_version_u32(r_u32(full_file, pos + 16)));
                }
            }
            _ => {}
        }
        pos += cmdsize;
    }

    if nsyms == 0 || symoff + nsyms * 16 > full_file.len() || stroff + strsize > full_file.len() {
        return 0;
    }
    let strtab = &full_file[stroff..stroff + strsize];
    let mut count = 0usize;
    for i in 0..nsyms {
        let e = symoff + i * 16;
        let n_strx = r_u32(full_file, e) as usize;
        let n_type = full_file[e + 4];
        if (n_type & N_STAB) != 0 {
            continue;
        }
        let is_defined = (n_type & N_TYPE) == N_SECT;
        let is_ext = (n_type & N_EXT) != 0;
        if is_defined && is_ext && n_strx < strtab.len() {
            let sym = read_cstr(strtab, n_strx);
            if !sym.is_empty() {
                if sym.contains("__ZTV") {
                    out_vtables.insert(sym.clone());
                }
                out_exports.insert(sym);
                count += 1;
            }
        }
    }
    count
}

/// Parse an unpacked `MH_FILESET` kernelcache (`kernelcache.release.*.macho` or `BootKernelExtensions.kc`)
/// extracting every embedded fileset kext ID, `com.apple.kernel` KPI symbols, and C++ vtables (`__ZTV`).
pub fn parse_fileset_kernel(path: &Path) -> Result<ParsedFileset> {
    let data = std::fs::read(path)
        .with_context(|| format!("Failed to read kernelcache {}", path.display()))?;
    if data.len() < 32 || r_u32(&data, 0) != MH_MAGIC_64 {
        bail!("{} is not an unpacked 64-bit Mach-O MH_FILESET", path.display());
    }
    let cputype = r_u32(&data, 4);
    let cpu_str = match cputype {
        0x0100_0007 => "x86_64".to_string(),
        0x0100_000C => "arm64e".to_string(),
        _ => format!("0x{:x}", cputype),
    };
    let ncmds = r_u32(&data, 16);
    let mut pos = 32usize;
    let mut entries: Vec<(String, usize)> = Vec::new();
    let mut kexts = BTreeSet::new();
    let mut minos = None;
    let mut sdk = None;

    for _ in 0..ncmds {
        if pos + 8 > data.len() {
            break;
        }
        let cmd = r_u32(&data, pos);
        let cmdsize = r_u32(&data, pos + 4) as usize;
        if cmdsize < 8 || pos + cmdsize > data.len() {
            break;
        }
        if cmd == LC_FILESET_ENTRY && cmdsize >= 32 {
            let fileoff = r_u64(&data, pos + 16) as usize;
            let str_off = r_u32(&data, pos + 24) as usize;
            let id = if str_off < cmdsize {
                read_cstr(&data[pos..pos + cmdsize], str_off)
            } else {
                String::new()
            };
            if !id.is_empty() {
                kexts.insert(id.clone());
                entries.push((id, fileoff));
            }
        } else if cmd == LC_BUILD_VERSION && cmdsize >= 24 && minos.is_none() {
            minos = Some(decode_version_u32(r_u32(&data, pos + 12)));
            sdk = Some(decode_version_u32(r_u32(&data, pos + 16)));
        }
        pos += cmdsize;
    }

    let mut kernel_exports = BTreeSet::new();
    let mut all_exports = BTreeSet::new();
    let mut vtables = BTreeSet::new();

    // Parse top-level symtab if present (some MH_FILESET kernels carry unified LC_SYMTAB at root)
    parse_macho_symtab_exports(&data, 0, &mut kernel_exports, &mut vtables, &mut minos, &mut sdk);

    for (id, fileoff) in &entries {
        if *fileoff >= data.len() {
            continue;
        }
        if id == "com.apple.kernel" || id.starts_with("com.apple.kpi.") {
            parse_macho_symtab_exports(&data, *fileoff, &mut kernel_exports, &mut vtables, &mut minos, &mut sdk);
        } else {
            parse_macho_symtab_exports(&data, *fileoff, &mut all_exports, &mut vtables, &mut minos, &mut sdk);
        }
    }
    all_exports.extend(kernel_exports.iter().cloned());

    let info = KernelBuildInfo {
        path: path.display().to_string(),
        cpu_type: cpu_str,
        fileset_count: entries.len(),
        minos,
        sdk,
        kernel_exported_symbols: kernel_exports.len(),
        kernel_vtables: vtables.len(),
        total_fileset_symbols: all_exports.len(),
    };

    Ok(ParsedFileset {
        info,
        kexts,
        kernel_exports,
        all_exports,
        vtables,
    })
}

fn classify_kernel_symbol(sym: &str) -> &'static str {
    let s = sym.to_ascii_lowercase();
    if s.contains("framebuffer") || s.contains("iosurface") || s.contains("graphics") || s.contains("display") || s.contains("agx") {
        "graphics/display"
    } else if s.contains("amfi") || s.contains("trustcache") || s.contains("img4") || s.contains("policy") || s.contains("mac_") || s.contains("cs_") {
        "security/amfi"
    } else if s.contains("sys_") || s.contains("bsd_") || s.contains("vfs_") || s.contains("vnode") || s.contains("proc_") || s.contains("socket") {
        "bsd/syscall"
    } else if sym.starts_with("__Z") || s.contains("iokit") || s.contains("io") || s.contains("osmeta") {
        "iokit/cpp"
    } else if s.contains("vm_") || s.contains("pmap") || s.contains("ipc_") || s.contains("mach_") || s.contains("thread_") || s.contains("task_") {
        "mach/vm"
    } else {
        "core/other"
    }
}

/// Diff two unpacked `MH_FILESET` kernelcaches (e.g. `macOS 26.6.2 Tahoe` baseline vs
/// `macOS 27.2.1 Golden Gate` target) across fileset kexts AND exported XNU KPI symbols.
pub fn diff_kernelcaches(baseline_path: &Path, target_path: &Path) -> Result<KernelDeltaReport> {
    let base = parse_fileset_kernel(baseline_path)?;
    let targ = parse_fileset_kernel(target_path)?;

    let common_kext_count = base.kexts.intersection(&targ.kexts).count();
    let added_kexts: Vec<String> = targ.kexts.difference(&base.kexts).cloned().collect();
    let removed_kexts: Vec<String> = base.kexts.difference(&targ.kexts).cloned().collect();

    let common_kernel_symbols = base.kernel_exports.intersection(&targ.kernel_exports).count();
    let added_syms: Vec<String> = targ.kernel_exports.difference(&base.kernel_exports).cloned().collect();
    let removed_syms: Vec<String> = base.kernel_exports.difference(&targ.kernel_exports).cloned().collect();

    let mut cat_map: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    for s in &added_syms {
        cat_map.entry(classify_kernel_symbol(s)).or_default().push(s.clone());
    }
    let added_by_category: Vec<SymbolCategoryCount> = cat_map
        .into_iter()
        .map(|(cat, syms)| SymbolCategoryCount {
            category: cat.to_string(),
            count: syms.len(),
            sample_symbols: syms.into_iter().take(12).collect(),
        })
        .collect();

    let ambrosia_vtable_targets: Vec<String> = targ
        .vtables
        .iter()
        .filter(|v| {
            v.contains("IOMobileFramebuffer")
                || v.contains("IOGraphics")
                || v.contains("IOPCIDevice")
                || v.contains("IOAccelerator")
        })
        .take(24)
        .cloned()
        .collect();

    let mut notes = Vec::new();
    let kext_pct = if !targ.kexts.is_empty() {
        (common_kext_count as f64 * 100.0) / targ.kexts.len() as f64
    } else {
        0.0
    };
    notes.push(format!(
        "Kext continuity: {}/{} ({:.1}%) of target fileset kexts already exist in the Intel-supported baseline.",
        common_kext_count,
        targ.kexts.len(),
        kext_pct
    ));
    if !targ.kernel_exports.is_empty() {
        let sym_pct = (common_kernel_symbols as f64 * 100.0) / targ.kernel_exports.len() as f64;
        notes.push(format!(
            "XNU symbol continuity: {}/{} ({:.1}%) exported kernel symbols match verbatim; {} new symbols require x86_64 forward-port or odb_xnu27_x86_shim stubs.",
            common_kernel_symbols,
            targ.kernel_exports.len(),
            sym_pct,
            added_syms.len()
        ));
    } else {
        notes.push(
            "Target kernelcache strips local LC_SYMTAB (production release KC); use Export Trie / Graft vtable-disc binding and Darwin OSS XNU headers for x86_64 KPI matching."
                .to_string(),
        );
    }
    notes.push(format!(
        "Found {} Ambrosia-style graphics/PCI C++ vtable targets for Graft.kext / Ambrosia-x86 handover.",
        ambrosia_vtable_targets.len()
    ));

    Ok(KernelDeltaReport {
        baseline: base.info,
        target: targ.info,
        common_kext_count,
        added_kexts,
        removed_kexts,
        common_kernel_symbols,
        added_kernel_symbol_count: added_syms.len(),
        removed_kernel_symbol_count: removed_syms.len(),
        added_by_category,
        removed_sample: removed_syms.into_iter().take(25).collect(),
        ambrosia_vtable_targets,
        porting_readiness_notes: notes,
    })
}
