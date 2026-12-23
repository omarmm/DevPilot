//! Read-only hardware facts that decide which local models fit this machine.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::process::{CommandSpec, Runner};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub name: String,
    pub vendor: &'static str,
    pub vram_total_mb: u64,
    pub vram_free_mb: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub gpus: Vec<Gpu>,
    pub ram_total_mb: u64,
    pub ram_available_mb: u64,
    pub swap_free_mb: u64,
    pub cpu_threads: usize,
    pub disk_free_mb: Option<u64>,
}

impl Hardware {
    pub fn vram_total_mb(&self) -> u64 {
        self.gpus.iter().map(|g| g.vram_total_mb).sum()
    }
    pub fn vram_free_mb(&self) -> u64 {
        self.gpus
            .iter()
            .map(|g| g.vram_free_mb.unwrap_or(g.vram_total_mb))
            .sum()
    }
}

/// Total RAM, available RAM and free swap in MiB.
pub fn parse_meminfo(text: &str) -> (u64, u64, u64) {
    let kb = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|v| {
                v.trim_start_matches(':')
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
            .unwrap_or(0)
    };
    (
        kb("MemTotal") / 1024,
        kb("MemAvailable") / 1024,
        kb("SwapFree") / 1024,
    )
}

pub fn parse_nvidia_smi(text: &str) -> Vec<Gpu> {
    text.lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split(',').map(str::trim).collect();
            let [name, total, free] = parts.as_slice() else {
                return None;
            };
            Some(Gpu {
                name: (*name).to_string(),
                vendor: "NVIDIA",
                vram_total_mb: total.parse().ok()?,
                vram_free_mb: free.parse().ok(),
            })
        })
        .collect()
}

fn amd_gpus(drm: &Path) -> Vec<Gpu> {
    let Ok(entries) = fs::read_dir(drm) else {
        return Vec::new();
    };
    let mut cards: Vec<_> = entries
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("card") && n[4..].chars().all(|c| c.is_ascii_digit())
        })
        .collect();
    cards.sort_by_key(|e| e.file_name());
    cards
        .iter()
        .filter_map(|e| {
            let dev = e.path().join("device");
            let vendor = fs::read_to_string(dev.join("vendor")).ok()?;
            if vendor.trim() != "0x1002" {
                return None;
            }
            let read = |f: &str| {
                fs::read_to_string(dev.join(f))
                    .ok()?
                    .trim()
                    .parse::<u64>()
                    .ok()
            };
            let total = read("mem_info_vram_total")? / (1024 * 1024);
            let used = read("mem_info_vram_used").map(|u| u / (1024 * 1024));
            let name = fs::read_to_string(dev.join("product_name"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "AMD GPU".into());
            Some(Gpu {
                name,
                vendor: "AMD",
                vram_total_mb: total,
                vram_free_mb: used.map(|u| total.saturating_sub(u)),
            })
        })
        .collect()
}

/// Free space in MiB of the filesystem holding `dir` (nearest existing parent).
pub fn disk_free_mb(runner: &dyn Runner, dir: &Path) -> Option<u64> {
    let mut target = dir.to_path_buf();
    while !target.exists() {
        target = target.parent()?.to_path_buf();
    }
    let out = runner
        .run(
            &CommandSpec::new("df")
                .args(["-Pk", &target.to_string_lossy()])
                .timeout_secs(5),
        )
        .ok()?;
    let kb: u64 = out
        .stdout
        .lines()
        .nth(1)?
        .split_whitespace()
        .nth(3)?
        .parse()
        .ok()?;
    Some(kb / 1024)
}

pub fn detect(runner: &dyn Runner, models_dir: &Path) -> Hardware {
    let (ram_total_mb, ram_available_mb, swap_free_mb) = fs::read_to_string("/proc/meminfo")
        .map(|t| parse_meminfo(&t))
        .unwrap_or_default();
    let mut gpus = Vec::new();
    if runner.which("nvidia-smi").is_some() {
        if let Ok(out) = runner.run(
            &CommandSpec::new("nvidia-smi")
                .args([
                    "--query-gpu=name,memory.total,memory.free",
                    "--format=csv,noheader,nounits",
                ])
                .timeout_secs(8),
        ) {
            gpus = parse_nvidia_smi(&out.stdout);
        }
    }
    gpus.extend(amd_gpus(Path::new("/sys/class/drm")));
    Hardware {
        gpus,
        ram_total_mb,
        ram_available_mb,
        swap_free_mb,
        cpu_threads: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        disk_free_mb: disk_free_mb(runner, models_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_meminfo_and_nvidia_smi() {
        assert_eq!(
            parse_meminfo(
                "MemTotal:       16384000 kB\nMemFree: 1 kB\nMemAvailable:    8192000 kB\nSwapTotal: 4096000 kB\nSwapFree:   1024000 kB\n"
            ),
            (16000, 8000, 1000)
        );
        let gpus = parse_nvidia_smi("NVIDIA GeForce RTX 4060, 8188, 7001\nbad line\n");
        assert_eq!(gpus.len(), 1);
        assert_eq!(
            (gpus[0].vram_total_mb, gpus[0].vram_free_mb),
            (8188, Some(7001))
        );
    }
}
