//! What macOS itself supports: releases, graphics hardware and Mac models.
//!
//! These tables describe Apple's drivers, not this project's experimental ones. Hardware that isn't
//! listed is reported as unverified rather than assumed to work.

use serde::{Deserialize, Serialize};

/// Darwin (kernel) major version for a target such as `bigsur-11` or `monterey-12.7`.
pub fn darwin_major(target_macos: &str) -> Option<u32> {
    let t = target_macos.to_lowercase().replace(['-', '_', ' '], "");
    let named = [
        ("highsierra", 17),
        ("mojave", 18),
        ("catalina", 19),
        ("bigsur", 20),
        ("monterey", 21),
        ("ventura", 22),
        ("sonoma", 23),
        ("sequoia", 24),
        ("tahoe", 25),
        ("goldengate", 26),
    ];
    if let Some((_, major)) = named.iter().find(|(name, _)| t.contains(name)) {
        return Some(*major);
    }
    let digits = t.trim_start_matches(|c: char| !c.is_ascii_digit());
    let mut parts = digits.split('.');
    match (parts.next()?.parse::<u32>().ok()?, parts.next().and_then(|m| m.parse::<u32>().ok())) {
        (10, Some(minor)) => Some(minor + 4),
        (v @ 11..=15, _) => Some(v + 9),
        (v @ 26..=40, _) => Some(v - 1),
        _ => None,
    }
}

pub const CATALINA: u32 = 19;
pub const BIG_SUR: u32 = 20;
pub const MONTEREY: u32 = 21;
pub const VENTURA: u32 = 22;
pub const SEQUOIA: u32 = 24;
/// The last release with an Intel version.
pub const TAHOE: u32 = 25;

pub fn release_name(darwin: u32) -> &'static str {
    match darwin {
        17 => "High Sierra (10.13)",
        18 => "Mojave (10.14)",
        19 => "Catalina (10.15)",
        20 => "Big Sur (11)",
        21 => "Monterey (12)",
        22 => "Ventura (13)",
        23 => "Sonoma (14)",
        24 => "Sequoia (15)",
        25 => "Tahoe (26)",
        26 => "macOS 27",
        _ => "this macOS version",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GpuSupport {
    /// Apple ships a driver for it, starting with this Darwin version.
    Since(u32),
    /// Apple ships a driver, but not in releases after this Darwin version.
    Until(u32),
    Unsupported,
    Unverified,
}

impl GpuSupport {
    pub fn works_on(self, darwin: Option<u32>) -> bool {
        match (self, darwin) {
            (GpuSupport::Since(min), Some(d)) => d >= min,
            (GpuSupport::Until(max), Some(d)) => d <= max,
            (GpuSupport::Since(_), None) => true,
            _ => false,
        }
    }
}

fn hex(id: &str) -> Option<u32> {
    let id = id.trim().to_lowercase();
    u32::from_str_radix(id.trim_start_matches("0x"), 16).ok()
}

/// Apple's AMD drivers cover Polaris, Vega 10/20 and Navi 10/14/21/23 only.
pub fn amd_gpu_support(device_id: &str) -> GpuSupport {
    match hex(device_id) {
        // Polaris 10/20/30 and 11/21 (RX 460 to RX 590)
        Some(0x67c0..=0x67df | 0x67e0..=0x67ff | 0x6fdf) => GpuSupport::Since(17),
        // Vega 10 (Vega 56/64) and Vega 20 (Radeon VII)
        Some(0x6860..=0x687f | 0x66a0..=0x66af) => GpuSupport::Since(18),
        // Navi 10 and 14 (RX 5500 to RX 5700 XT)
        Some(0x7310..=0x731f | 0x7340..=0x734f) => GpuSupport::Since(CATALINA),
        // Navi 21 (RX 6800 to RX 6950 XT)
        Some(0x73a0..=0x73bf) => GpuSupport::Since(BIG_SUR),
        // Navi 23 (RX 6600 family)
        Some(0x73e0..=0x73ff) => GpuSupport::Since(MONTEREY),
        // Navi 22 (RX 6700/6750) and Navi 24 (RX 6400/6500)
        Some(0x73c0..=0x73df | 0x7420..=0x743f) => GpuSupport::Unsupported,
        // RDNA3 (RX 7000) and RDNA4 (RX 9000)
        Some(0x7440..=0x749f | 0x7540..=0x759f) => GpuSupport::Unsupported,
        // Integrated graphics in Ryzen processors
        Some(0x15bf..=0x15c8 | 0x15d8 | 0x15dd | 0x15e7 | 0x1636 | 0x1638 | 0x164c..=0x164f | 0x1681 | 0x13c0 | 0x150e) => {
            GpuSupport::Unsupported
        }
        _ => GpuSupport::Unverified,
    }
}

/// Apple's Intel graphics drivers stop at 10th-generation processors.
pub fn intel_gpu_support(device_id: &str, cpu_generation: Option<u32>) -> GpuSupport {
    if cpu_generation.is_some_and(|g| g >= 11) {
        return GpuSupport::Unsupported;
    }
    match hex(device_id) {
        // Skylake: dropped after Monterey
        Some(0x1900..=0x193f) => GpuSupport::Until(MONTEREY),
        // Kaby Lake, Coffee Lake and Comet Lake
        Some(0x5900..=0x593f | 0x3e90..=0x3eaf | 0x9b20..=0x9bff) => GpuSupport::Since(18),
        // Ice Lake (mobile)
        Some(0x8a50..=0x8a5f) => GpuSupport::Since(CATALINA),
        // Rocket, Tiger, Alder and Raptor Lake, Arc, Meteor Lake and later
        Some(
            0x4c80..=0x4c9f | 0x9a40..=0x9aff | 0x4600..=0x46ff | 0xa700..=0xa7ff | 0x5690..=0x56ff
            | 0x7d00..=0x7dff | 0x6400..=0x64ff | 0xe200..=0xe2ff,
        ) => GpuSupport::Unsupported,
        _ => GpuSupport::Unverified,
    }
}

/// Oldest and newest Darwin versions Apple supports on a Mac model, for the models used here.
fn smbios_range(model: &str) -> Option<(u32, u32)> {
    Some(match model {
        "iMac18,1" => (17, VENTURA),
        "iMacPro1,1" => (17, SEQUOIA),
        "Macmini8,1" => (18, SEQUOIA),
        "iMac19,1" => (18, SEQUOIA),
        "iMac20,1" => (CATALINA, TAHOE),
        "MacPro7,1" => (CATALINA, TAHOE),
        _ => return None,
    })
}

/// Whether Apple supports `model` on a release. `None` if the model or release isn't known here.
pub fn smbios_supported(model: &str, darwin: Option<u32>) -> Option<bool> {
    let (min, max) = smbios_range(model)?;
    darwin.map(|d| (min..=max).contains(&d))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    #[default]
    Ready,
    /// It should start, but something won't work or needs a manual step.
    NeedsAttention,
    /// macOS can't start with what this tool generates.
    Blocked,
}

/// An honest summary of how likely a plan is to work.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Readiness {
    pub verdict: Verdict,
    /// Reasons macOS won't start.
    pub blockers: Vec<String>,
    /// Things that won't work, or that need doing by hand.
    pub cautions: Vec<String>,
}

impl Readiness {
    pub fn new(blockers: Vec<String>, cautions: Vec<String>) -> Self {
        let verdict = if !blockers.is_empty() {
            Verdict::Blocked
        } else if !cautions.is_empty() {
            Verdict::NeedsAttention
        } else {
            Verdict::Ready
        };
        Self { verdict, blockers, cautions }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_map_to_kernel_versions() {
        for (target, major) in [
            ("catalina-10.15", 19),
            ("10.15.7", 19),
            ("bigsur-11", 20),
            ("big-sur", 20),
            ("monterey-12.7", 21),
            ("12.7", 21),
            ("sequoia-15", 24),
            ("tahoe-26", 25),
            ("26.2", 25),
            ("goldengate-27", 26),
        ] {
            assert_eq!(darwin_major(target), Some(major), "{target}");
        }
        assert_eq!(darwin_major("mystery"), None);
    }

    #[test]
    fn only_amd_cards_apple_has_drivers_for_are_supported() {
        assert!(amd_gpu_support("0x67df").works_on(Some(SEQUOIA)), "RX 580");
        assert!(amd_gpu_support("0x73bf").works_on(Some(TAHOE)), "RX 6800 XT");
        assert!(!amd_gpu_support("0x73bf").works_on(Some(CATALINA)));
        for id in ["0x73df", "0x743f", "0x744c", "0x7550", "0x164e", "0x1638"] {
            assert_eq!(amd_gpu_support(id), GpuSupport::Unsupported, "{id}");
        }
        assert_eq!(amd_gpu_support("0x1234"), GpuSupport::Unverified);
        assert!(!GpuSupport::Unverified.works_on(Some(TAHOE)));
    }

    #[test]
    fn intel_graphics_stop_at_tenth_generation() {
        assert!(intel_gpu_support("0x3e98", Some(9)).works_on(Some(SEQUOIA)));
        assert!(intel_gpu_support("0x9bc5", Some(10)).works_on(Some(TAHOE)));
        assert!(!intel_gpu_support("0x4680", Some(12)).works_on(Some(SEQUOIA)));
        assert!(!intel_gpu_support("0x56a0", None).works_on(Some(SEQUOIA)), "Arc A770");
        assert!(intel_gpu_support("0x1912", Some(6)).works_on(Some(MONTEREY)));
        assert!(!intel_gpu_support("0x1912", Some(6)).works_on(Some(VENTURA)));
    }

    #[test]
    fn mac_models_have_a_last_supported_release() {
        assert_eq!(smbios_supported("Macmini8,1", Some(SEQUOIA)), Some(true));
        assert_eq!(smbios_supported("Macmini8,1", Some(TAHOE)), Some(false));
        assert_eq!(smbios_supported("iMac18,1", Some(23)), Some(false));
        assert_eq!(smbios_supported("MacPro7,1", Some(TAHOE)), Some(true));
        assert_eq!(smbios_supported("MacBookPro16,1", Some(TAHOE)), None);
    }

    #[test]
    fn verdict_follows_the_worst_finding() {
        assert_eq!(Readiness::new(vec![], vec![]).verdict, Verdict::Ready);
        assert_eq!(Readiness::new(vec![], vec!["x".into()]).verdict, Verdict::NeedsAttention);
        assert_eq!(Readiness::new(vec!["x".into()], vec!["y".into()]).verdict, Verdict::Blocked);
    }
}
