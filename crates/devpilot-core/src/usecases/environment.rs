use serde::Serialize;

use super::Ctx;
use crate::adapters::apt::{self, PackageState};
use crate::catalog::{self, PackageGroup};
use crate::domain::status::Health;
use crate::error::CoreResult;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupStatus {
    #[serde(flatten)]
    pub group: PackageGroup,
    pub packages: Vec<PackageState>,
    pub health: Health,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub installed: usize,
    pub updates: usize,
    pub missing: usize,
    pub unavailable: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentSnapshot {
    pub apt_available: bool,
    pub groups: Vec<GroupStatus>,
    pub counts: Counts,
}

pub fn snapshot(ctx: &Ctx) -> CoreResult<EnvironmentSnapshot> {
    let apt_available = ctx.runner.which("dpkg-query").is_some() && ctx.runner.which("apt-cache").is_some();
    let states = if apt_available { apt::status(ctx.runner.as_ref(), &catalog::all_packages())? } else { vec![] };
    let mut counts = Counts::default();
    for s in &states {
        match s.health {
            Health::Ok => counts.installed += 1,
            Health::Attention => counts.updates += 1,
            Health::Missing => counts.missing += 1,
            _ => counts.unavailable += 1,
        }
    }
    let groups = catalog::PACKAGE_GROUPS
        .iter()
        .map(|group| {
            let packages: Vec<PackageState> = group.packages.iter().filter_map(|p| states.iter().find(|s| s.name == *p).cloned()).collect();
            let health = packages.iter().map(|p| p.health).fold(Health::Ok, |acc, h| match h {
                Health::Unknown => acc,
                h => acc.worst(h),
            });
            GroupStatus { group: group.clone(), packages, health: if apt_available { health } else { Health::Unknown } }
        })
        .collect();
    Ok(EnvironmentSnapshot { apt_available, groups, counts })
}
