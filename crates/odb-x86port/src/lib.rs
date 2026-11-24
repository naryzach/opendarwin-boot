pub mod auxkc_x86;
pub mod compat_shim;
pub mod disk_audit;
pub mod kc_diff;

pub use auxkc_x86::{preflight_kext_for_x86, KextPreflightReport};
pub use compat_shim::{
    generate_x86_compat27_kit, rewrite_macho_build_version, BuildVersionRewriteSummary,
    Xnu27KitSummary,
};
pub use disk_audit::{audit_macos_disk_architectures, BinarySliceAudit, DiskArchAuditReport};
pub use kc_diff::{
    diff_kernelcaches, parse_fileset_kernel, KernelBuildInfo, KernelDeltaReport,
    SymbolCategoryCount,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_x86_compat27_kit_and_version_encoding() {
        assert_eq!(compat_shim::encode_version_u32("27.2.1").unwrap(), 0x001B_0201);
        assert_eq!(kc_diff::decode_version_u32(0x001B_0201), "27.2.1");

        let tmp = std::env::temp_dir().join("odb_x86port_kit_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let summary = generate_x86_compat27_kit(&tmp).unwrap();
        assert_eq!(summary.generated_files.len(), 5);
        assert!(tmp.join("libodb_compat27_x86.c").exists());
        assert!(tmp.join("odb_xnu27_x86_shim.c").exists());
        assert!(tmp.join("xnu27-x86-opencore-patches.plist").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_rewrite_lc_build_version_roundtrip() {
        let tmp = std::env::temp_dir().join("odb_x86port_bv_test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // Build minimal 64-bit Mach-O with LC_BUILD_VERSION (26.6.2 -> 27.2.1)
        let mut macho = vec![0u8; 4096];
        macho[0..4].copy_from_slice(&0xFEED_FACFu32.to_le_bytes());
        macho[4..8].copy_from_slice(&0x0100_0007u32.to_le_bytes()); // x86_64
        macho[12..16].copy_from_slice(&0x02u32.to_le_bytes()); // MH_EXECUTE
        macho[16..20].copy_from_slice(&1u32.to_le_bytes()); // ncmds = 1
        macho[20..24].copy_from_slice(&24u32.to_le_bytes()); // sizeofcmds = 24
        // LC_BUILD_VERSION at +32
        macho[32..36].copy_from_slice(&0x32u32.to_le_bytes());
        macho[36..40].copy_from_slice(&24u32.to_le_bytes());
        macho[40..44].copy_from_slice(&1u32.to_le_bytes()); // PLATFORM_MACOS
        macho[44..48].copy_from_slice(&0x001A_0602u32.to_le_bytes()); // 26.6.2
        macho[48..52].copy_from_slice(&0x001A_0602u32.to_le_bytes()); // 26.6.2

        let src = tmp.join("test_bin");
        let dst = tmp.join("test_bin_27");
        std::fs::write(&src, &macho).unwrap();
        let res = rewrite_macho_build_version(&src, &dst, "27.2.1", "27.2.0", "org.odb.test").unwrap();
        assert_eq!(res.old_minos, "26.6.2");
        assert_eq!(res.new_minos, "27.2.1");
        let out = std::fs::read(&dst).unwrap();
        assert_eq!(u32::from_le_bytes(out[44..48].try_into().unwrap()), 0x001B_0201);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
