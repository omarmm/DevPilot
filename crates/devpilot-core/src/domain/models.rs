//! Will a local model run on this machine, and which models to suggest.
//! Estimates, not guarantees: real memory use depends on context length and the runtime.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::adapters::hardware::Hardware;

const CATALOG: &str = include_str!("model_catalog.json");
/// Weights plus KV cache and runtime buffers at a 4K-token context.
const OVERHEAD_FACTOR: f64 = 1.15;
const OVERHEAD_FIXED_MB: f64 = 512.0;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModel {
    pub name: String,
    pub size_mb: u64,
    #[serde(rename = "use", default)]
    pub use_: String,
    pub caps: Vec<String>,
    #[serde(default)]
    pub note: String,
}

pub fn catalog() -> Vec<CatalogModel> {
    serde_json::from_str(CATALOG).expect("built-in model catalogue is valid")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FitLevel {
    /// Entirely in GPU memory.
    Gpu,
    /// Split between GPU and system memory: works, slower.
    Partial,
    /// System memory only: works, much slower.
    Cpu,
    TooLarge,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fit {
    pub level: FitLevel,
    pub label: &'static str,
    pub detail: String,
    pub needs_mb: u64,
}

pub fn needs_mb(size_mb: u64) -> u64 {
    (size_mb as f64 * OVERHEAD_FACTOR + OVERHEAD_FIXED_MB).round() as u64
}

fn gb(mb: u64) -> String {
    format!("{:.1} GB", mb as f64 / 1024.0)
}

pub fn fit(size_mb: u64, hw: &Hardware) -> Fit {
    let need = needs_mb(size_mb);
    let vram = hw.vram_total_mb();
    let free_vram = hw.vram_free_mb();
    let ram = (hw.ram_available_mb as f64 * 0.8) as u64;
    let ram_total = (hw.ram_total_mb as f64 * 0.8) as u64;
    let (level, label, detail) = if vram >= need {
        let note = if free_vram < need {
            format!(
                " Only {} of VRAM is free right now; close other GPU programs first.",
                gb(free_vram)
            )
        } else {
            String::new()
        };
        (
            FitLevel::Gpu,
            "Fits in GPU",
            format!(
                "Needs about {} of the {} of VRAM.{note}",
                gb(need),
                gb(vram)
            ),
        )
    } else if vram > 0 && vram + ram >= need {
        (
            FitLevel::Partial,
            "Partly on CPU",
            format!(
                "Needs about {}; {} of VRAM plus system memory. It runs, but slower.",
                gb(need),
                gb(vram)
            ),
        )
    } else if vram == 0 && ram_total >= need {
        (
            FitLevel::Cpu,
            "CPU only",
            format!(
                "No supported GPU found. Needs about {} of system memory; expect slow responses.",
                gb(need)
            ),
        )
    } else {
        (
            FitLevel::TooLarge,
            "Too large",
            format!(
                "Needs about {} but this machine offers {} of VRAM and {} of usable RAM.",
                gb(need),
                gb(vram),
                gb(ram_total)
            ),
        )
    };
    Fit {
        level,
        label,
        detail,
        needs_mb: need,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub name: String,
    pub size_mb: u64,
    pub use_case: String,
    pub caps: Vec<String>,
    pub note: String,
    pub fit: Fit,
    /// The best fitting model in its group.
    pub best: bool,
}

/// Catalogue entries that are not installed, with fit; the largest model that fits fully
/// in the GPU (or in RAM when there is no GPU) is marked best in each use case.
pub fn suggestions(hw: &Hardware, installed: &[String]) -> Vec<Suggestion> {
    let norm = |n: &str| n.strip_suffix(":latest").unwrap_or(n).to_string();
    let have: Vec<String> = installed.iter().map(|n| norm(n)).collect();
    let mut out: Vec<Suggestion> = catalog()
        .into_iter()
        .filter(|m| !have.contains(&norm(&m.name)))
        .map(|m| Suggestion {
            fit: fit(m.size_mb, hw),
            use_case: m.use_,
            name: m.name,
            size_mb: m.size_mb,
            caps: m.caps,
            note: m.note,
            best: false,
        })
        .filter(|s| s.fit.level != FitLevel::TooLarge)
        .collect();
    let mut best: BTreeMap<String, (u64, usize)> = BTreeMap::new();
    for (i, s) in out.iter().enumerate() {
        let comfortable = matches!(s.fit.level, FitLevel::Gpu)
            || (hw.gpus.is_empty() && matches!(s.fit.level, FitLevel::Cpu));
        if comfortable
            && best
                .get(&s.use_case)
                .is_none_or(|(size, _)| s.size_mb > *size)
        {
            best.insert(s.use_case.clone(), (s.size_mb, i));
        }
    }
    for (_, i) in best.into_values() {
        out[i].best = true;
    }
    out.sort_by(|a, b| a.use_case.cmp(&b.use_case).then(a.size_mb.cmp(&b.size_mb)));
    out
}

pub fn valid_name(name: &str) -> bool {
    let re = regex::Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._/\-]{0,120}(:[A-Za-z0-9._\-]{1,64})?$")
        .expect("valid");
    re.is_match(name) && !name.contains("..")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::hardware::Gpu;

    fn hw(vram: u64, ram: u64) -> Hardware {
        Hardware {
            gpus: if vram > 0 {
                vec![Gpu {
                    name: "GPU".into(),
                    vendor: "NVIDIA",
                    vram_total_mb: vram,
                    vram_free_mb: Some(vram),
                }]
            } else {
                vec![]
            },
            ram_total_mb: ram,
            ram_available_mb: ram,
            cpu_threads: 8,
            disk_free_mb: Some(100_000),
        }
    }

    #[test]
    fn fit_levels_follow_memory() {
        assert_eq!(fit(5200, &hw(8192, 16000)).level, FitLevel::Gpu);
        assert_eq!(fit(9300, &hw(8192, 16000)).level, FitLevel::Partial);
        assert_eq!(fit(19000, &hw(8192, 8000)).level, FitLevel::TooLarge);
        assert_eq!(fit(4700, &hw(0, 16000)).level, FitLevel::Cpu);
        assert_eq!(fit(19000, &hw(0, 16000)).level, FitLevel::TooLarge);
    }

    #[test]
    fn warns_when_vram_is_busy() {
        let mut h = hw(8192, 16000);
        h.gpus[0].vram_free_mb = Some(1000);
        assert!(fit(5200, &h).detail.contains("free right now"));
    }

    #[test]
    fn suggestions_skip_installed_and_oversized_and_mark_one_best_per_group() {
        let list = suggestions(
            &hw(8192, 16000),
            &["qwen3:8b".to_string(), "llama3.2:3b:latest".to_string()],
        );
        assert!(!list.iter().any(|s| s.name == "qwen3:8b"));
        assert!(!list.iter().any(|s| s.name == "qwen3:30b"));
        let coding_best: Vec<_> = list
            .iter()
            .filter(|s| s.use_case == "Coding" && s.best)
            .collect();
        assert_eq!(coding_best.len(), 1);
        assert_eq!(coding_best[0].name, "qwen2.5-coder:7b");
        assert!(list.iter().any(|s| s.caps.contains(&"vision".to_string())));
    }

    #[test]
    fn names_are_validated() {
        assert!(valid_name("qwen3:8b") && valid_name("hf.co/user/repo:Q4_K_M"));
        assert!(!valid_name("x; rm -rf /") && !valid_name("../x") && !valid_name("a b"));
    }
}
