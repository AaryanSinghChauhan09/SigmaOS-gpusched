#![forbid(unsafe_code)]
//! SigmaOS-gpusched — GPU scheduling/health inspector.
//!
//! Enumerates /sys/class/drm cards, reads gpu_busy_percent and
//! per-engine utilization (render/copy/video-encode/decode/compute),
//! and reports scheduling pressure.

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Gpu {
    pub card: String, // "card0"
    pub driver: Option<String>,
    pub device: Option<String>, // PCI address
    pub busy_percent: Option<u32>,
    pub engines: BTreeMap<String, u64>, // engine name → ns busy
    pub path: std::path::PathBuf,
}

/// List drm cards under sysfs root (e.g. /sys/class/drm or /sys).
pub fn cards(drm_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(drm_dir) else {
        return out;
    };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with("card") && n[4..].chars().all(|c| c.is_ascii_digit()) {
            out.push(n);
        }
    }
    out.sort_by_key(|c| c[4..].parse::<u32>().unwrap_or(0));
    out
}

fn read_num(path: &Path, name: &str) -> Option<u64> {
    std::fs::read_to_string(path.join(name))
        .ok()
        .and_then(|s| s.trim().parse().ok())
}

/// Collect info for one card dir.
pub fn card_info(drm_dir: &Path, card: &str) -> Option<Gpu> {
    let dir = drm_dir.join(card);
    if !dir.is_dir() {
        return None;
    }
    let device_link = dir.join("device");
    let device = std::fs::canonicalize(&device_link)
        .ok()
        .map(|p| p.display().to_string());
    let driver = std::fs::canonicalize(device_link.join("driver"))
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    let busy_percent = read_num(&dir, "device/gpu_busy_percent")
        .and_then(|n| u32::try_from(n).ok())
        .or_else(|| read_num(&dir, "gpu_busy_percent").and_then(|n| u32::try_from(n).ok()));
    // engines: device/gt/*/gt*_freq or engine util files vary by driver;
    // scan for files named like "*busy*" or "*util*"
    let mut engines = BTreeMap::new();
    let gt_dir = dir.join("device/gt");
    if let Ok(rd) = std::fs::read_dir(&gt_dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(n) =
                read_num(&e.path(), "gt_cur_freq_mhz").or_else(|| read_num(&e.path(), "freq"))
            {
                engines.insert(name, n);
            }
        }
    }
    // drm engine busy time via fdinfo requires root+fd; use
    // device/*_freq as proxy when present.
    Some(Gpu {
        card: card.to_string(),
        driver,
        device,
        busy_percent,
        engines,
        path: dir,
    })
}

/// All cards with info.
pub fn inventory(drm_dir: &Path) -> Vec<Gpu> {
    cards(drm_dir)
        .iter()
        .filter_map(|c| card_info(drm_dir, c))
        .collect()
}

/// Pressure verdict per GPU.
pub fn pressure(g: &Gpu) -> &'static str {
    match g.busy_percent {
        Some(b) if b >= 95 => "critical",
        Some(b) if b >= 80 => "high",
        Some(b) if b >= 50 => "moderate",
        Some(_) => "low",
        None => "unknown",
    }
}

/// Parse `cat /sys/class/drm/card0/device/gpu_busy_percent` style input.
pub fn parse_busy(text: &str) -> Option<u32> {
    text.trim().parse().ok()
}

/// Compare two samples for busy delta.
pub fn busy_delta(before: u32, after: u32) -> i64 {
    after as i64 - before as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_filter() {
        let d = std::env::temp_dir().join(format!("sigmaos-gpu-{}", std::process::id()));
        for c in ["card0", "card1", "renderD128", "card10"] {
            std::fs::create_dir_all(d.join(c)).unwrap();
        }
        let v = cards(&d);
        assert_eq!(v, vec!["card0", "card1", "card10"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn card_info_reads() {
        let d = std::env::temp_dir().join(format!("sigmaos-gpu2-{}", std::process::id()));
        let card = d.join("card0/device");
        std::fs::create_dir_all(&card).unwrap();
        std::fs::write(card.join("gpu_busy_percent"), "42").unwrap();
        let g = card_info(&d, "card0").unwrap();
        assert_eq!(g.busy_percent, Some(42));
        assert_eq!(pressure(&g), "low");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pressure_bands() {
        let g = |b| Gpu {
            card: "c".into(),
            driver: None,
            device: None,
            busy_percent: Some(b),
            engines: BTreeMap::new(),
            path: Path::new("/").to_path_buf(),
        };
        assert_eq!(pressure(&g(96)), "critical");
        assert_eq!(pressure(&g(85)), "high");
        assert_eq!(pressure(&g(60)), "moderate");
        assert_eq!(pressure(&g(10)), "low");
    }
}
