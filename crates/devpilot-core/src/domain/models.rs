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
    /// This machine could run it, but not with the memory that is free right now.
    LowMemory,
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

/// Fit from size and memory. `LowMemory` compares free memory with the weights plus fixed
/// buffers, not with the more generous `needs_mb`, so a tight but workable load is not flagged.
pub fn fit(size_mb: u64, hw: &Hardware) -> Fit {
    let need = needs_mb(size_mb);
    let vram = hw.vram_total_mb();
    let free_vram = hw.vram_free_mb();
    // What a load can use at this moment. Free swap counts: a load that spills into it is slow
    // but survives, while one that exceeds both is killed by the kernel.
    let free_now = hw.ram_available_mb + hw.swap_free_mb;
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
    } else if vram + ram_total >= need && vram + free_now < size_mb + OVERHEAD_FIXED_MB as u64 {
        let swap = if hw.swap_free_mb > 0 {
            format!(" (plus {} of swap)", gb(hw.swap_free_mb))
        } else {
            String::new()
        };
        let place = if vram > 0 {
            format!("{} of VRAM plus system memory", gb(vram))
        } else {
            "system memory".to_string()
        };
        (
            FitLevel::LowMemory,
            "Not enough free memory",
            format!(
                "Needs about {} of {place}, but only {} of system memory is free right now{swap}. Close other programs first.",
                gb(need),
                gb(hw.ram_available_mb)
            ),
        )
    } else if vram > 0 && vram + ram_total >= need {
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

/// Inputs for [`advice`]: what a loaded copy of the model costs in GPU memory.
pub struct AdviceInput<'a> {
    pub weights_mb: u64,
    pub quantization: &'a str,
    pub kv_bytes_per_token: Option<u64>,
    pub model_context: Option<u64>,
    pub current_context: u32,
    /// `f16`, `q8_0` or `q4_0`.
    pub kv_cache: &'a str,
    pub vram_total_mb: u64,
}

const CONTEXT_STEPS: [u32; 5] = [2048, 4096, 8192, 16384, 32768];
/// Runtime buffers and driver reserve that the weights and KV cache must leave free.
const RESERVE_MB: u64 = 400;

fn kv_factor(kind: &str) -> f64 {
    match kind {
        "q8_0" => 0.5,
        "q4_0" => 0.25,
        _ => 1.0,
    }
}

fn kv_mb(per_token: u64, tokens: u32, kind: &str) -> u64 {
    (per_token as f64 * f64::from(tokens) * kv_factor(kind) / 1_048_576.0).ceil() as u64
}

/// Concrete, honest steps to get a partly-on-CPU model fully into GPU memory.
/// Returns nothing when there is no GPU, or the weights and cache already fit.
pub fn advice(input: &AdviceInput) -> Vec<String> {
    let gb = |mb: u64| format!("{:.1} GB", mb as f64 / 1024.0);
    if input.vram_total_mb == 0 {
        return Vec::new();
    }
    let weights_need = input.weights_mb + RESERVE_MB;
    if weights_need > input.vram_total_mb {
        let mut out = vec![format!(
            "The model alone ({}) does not fit in {} of GPU memory, so no setting can put all of it on the GPU. Use a smaller model or quantization.",
            gb(input.weights_mb),
            gb(input.vram_total_mb)
        )];
        let q = input.quantization.to_ascii_uppercase();
        if q.starts_with("Q8")
            || q.starts_with("F16")
            || q.starts_with("Q6")
            || q.starts_with("BF16")
        {
            out.push(format!(
                "This copy is {q}. A Q4_K_M version is roughly half the size."
            ));
        }
        return out;
    }
    let Some(per_token) = input.kv_bytes_per_token else {
        return Vec::new();
    };
    let limit = input.model_context.unwrap_or(u64::from(u32::MAX));
    let fits = |tokens: u32, kind: &str| {
        input.weights_mb + kv_mb(per_token, tokens, kind) + RESERVE_MB <= input.vram_total_mb
    };
    let now = input.current_context;
    if fits(now, input.kv_cache) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if input.kv_cache == "f16" && fits(now, "q8_0") {
        out.push(format!(
            "Turn on Flash Attention with a q8_0 KV cache: it halves the cache and would fit the model entirely in GPU memory at {now} tokens."
        ));
    }
    if let Some(tokens) = CONTEXT_STEPS
        .iter()
        .rev()
        .copied()
        .find(|&t| t < now && u64::from(t) <= limit && fits(t, input.kv_cache))
    {
        out.push(format!("Lower the default context to {tokens} tokens (now {now}) to fit the model entirely in GPU memory."));
    } else if out.is_empty() {
        let needed = kv_mb(per_token, now, input.kv_cache);
        out.push(format!("The context cache needs about {} at {now} tokens and does not leave enough room even at 2048. Try a smaller quantization.", gb(needed)));
    }
    out
}

/// How a measured generation speed feels in interactive use. A rule of thumb, not a benchmark:
/// people read at roughly 5 to 8 tokens per second, so below that streaming feels slow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rating {
    /// `fast`, `comfortable`, `usable`, `slow` or `verySlow`.
    pub level: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
}

pub fn speed_rating(tokens_per_second: f64) -> Rating {
    match tokens_per_second {
        t if t >= 40.0 => Rating {
            level: "fast",
            label: "Fast",
            detail: "Answers stream much faster than you can read.",
        },
        t if t >= 20.0 => Rating {
            level: "comfortable",
            label: "Comfortable",
            detail: "Good for chat and coding help.",
        },
        t if t >= 8.0 => Rating {
            level: "usable",
            label: "Usable",
            detail: "Works, but long answers take a while.",
        },
        t if t >= 3.0 => Rating {
            level: "slow",
            label: "Slow",
            detail: "About reading speed or below. Fine for short tasks only.",
        },
        _ => Rating {
            level: "verySlow",
            label: "Very slow",
            detail: "Too slow for interactive use. Try a smaller model or quantization.",
        },
    }
}

/// Compare what the memory estimate promised with what was measured. Returns plain-language notes.
pub fn measured_vs_estimate(estimate: FitLevel, gpu_percent: Option<u8>) -> Vec<String> {
    let Some(p) = gpu_percent else {
        return Vec::new();
    };
    match estimate {
        FitLevel::Gpu if p < 90 => vec![format!(
            "The estimate said this fits in GPU memory, but only {p}% is loaded there. Another program may be using VRAM, or the context cache is large (see Performance)."
        )],
        FitLevel::Partial | FitLevel::Cpu | FitLevel::LowMemory if p >= 100 => {
            vec!["Better than estimated: the whole model is on the GPU.".to_string()]
        }
        _ => Vec::new(),
    }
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
            swap_free_mb: 0,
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
    fn low_free_memory_is_reported_apart_from_too_large() {
        let free = |vram, total, available| {
            let mut h = hw(vram, total);
            h.ram_available_mb = available;
            h
        };
        // llama3.1:8b (4.6 GB) on a 7.7 GB machine without a GPU.
        let low = fit(4700, &free(0, 7843, 3380));
        assert_eq!(low.level, FitLevel::LowMemory);
        assert_eq!(low.label, "Not enough free memory");
        assert!(
            low.detail.contains("only 3.3 GB of system memory is free"),
            "{}",
            low.detail
        );
        // The same model fits once enough memory is free, and a small one fits either way.
        assert_eq!(fit(4700, &free(0, 7843, 6500)).level, FitLevel::Cpu);
        assert_eq!(fit(1900, &free(0, 7843, 3380)).level, FitLevel::Cpu);
        // Exactly enough is enough.
        let need = 4700 + 512;
        assert_eq!(fit(4700, &free(0, 7843, need)).level, FitLevel::Cpu);
        assert_eq!(
            fit(4700, &free(0, 7843, need - 1)).level,
            FitLevel::LowMemory
        );
        // Seen on a real 7.7 GB machine: with this much RAM and swap free, llama3.1:8b was
        // killed by the kernel and gemma3:4b (3.1 GB) answered.
        let mut real = free(0, 7843, 4300);
        real.swap_free_mb = 539;
        assert_eq!(fit(4693, &real).level, FitLevel::LowMemory);
        assert!(fit(4693, &real).detail.contains("0.5 GB of swap"));
        assert_eq!(fit(3184, &real).level, FitLevel::Cpu);
        // More than the machine has at all stays "too large".
        assert_eq!(fit(9000, &free(0, 7843, 3380)).level, FitLevel::TooLarge);
        // Split between GPU and system memory.
        assert_eq!(
            fit(9300, &free(8192, 16000, 500)).level,
            FitLevel::LowMemory
        );
        assert_eq!(fit(5200, &free(8192, 16000, 500)).level, FitLevel::Gpu);
    }

    #[test]
    fn a_model_without_enough_free_memory_is_never_the_best_suggestion() {
        let mut h = hw(0, 7843);
        h.ram_available_mb = 3380;
        let list = suggestions(&h, &[]);
        assert!(list.iter().any(|s| s.fit.level == FitLevel::LowMemory));
        assert!(list.iter().any(|s| s.best));
        assert!(list.iter().all(|s| !s.best || s.fit.level == FitLevel::Cpu));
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

    #[test]
    fn advice_points_to_settings_that_actually_fit() {
        // 8 GB card, 5.2 GB model, ~144 KiB of f16 cache per token.
        let base = AdviceInput {
            weights_mb: 5300,
            quantization: "Q4_K_M",
            kv_bytes_per_token: Some(147_456),
            model_context: Some(40960),
            current_context: 32768,
            kv_cache: "f16",
            vram_total_mb: 8188,
        };
        let a = advice(&base);
        assert!(a.iter().any(|l| l.contains("q8_0")), "{a:?}");
        // Fits already: no advice.
        assert!(
            advice(&AdviceInput {
                current_context: 4096,
                ..base
            })
            .is_empty()
        );
        // Weights larger than VRAM: say so, and mention the smaller quantization.
        let big = advice(&AdviceInput {
            weights_mb: 9000,
            quantization: "Q8_0",
            current_context: 4096,
            ..base
        });
        assert!(big[0].contains("does not fit") && big.iter().any(|l| l.contains("Q4_K_M")));
        // No GPU: nothing to tune.
        assert!(
            advice(&AdviceInput {
                vram_total_mb: 0,
                ..base
            })
            .is_empty()
        );
        // Needs a smaller context when q8 alone is not enough.
        let tight = advice(&AdviceInput {
            weights_mb: 7000,
            kv_bytes_per_token: Some(400_000),
            current_context: 32768,
            kv_cache: "q8_0",
            ..base
        });
        assert!(
            tight
                .iter()
                .any(|l| l.contains("Lower the default context")),
            "{tight:?}"
        );
    }

    #[test]
    fn speed_ratings_and_estimate_comparison() {
        assert_eq!(speed_rating(55.0).level, "fast");
        assert_eq!(speed_rating(24.5).level, "comfortable");
        assert_eq!(speed_rating(9.0).level, "usable");
        assert_eq!(speed_rating(4.0).level, "slow");
        assert_eq!(speed_rating(1.2).level, "verySlow");
        assert!(measured_vs_estimate(FitLevel::Gpu, Some(60))[0].contains("only 60%"));
        assert!(measured_vs_estimate(FitLevel::Gpu, Some(100)).is_empty());
        assert!(
            measured_vs_estimate(FitLevel::Partial, Some(100))[0].contains("Better than estimated")
        );
        assert!(measured_vs_estimate(FitLevel::Gpu, None).is_empty());
    }
}
