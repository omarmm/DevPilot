use std::collections::BTreeMap;

use serde::Serialize;

use crate::error::CoreResult;
use crate::process::{CommandSpec, Runner};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitState {
    pub loaded: bool,
    /// active / inactive / failed / activating …
    pub active: String,
    /// enabled / disabled / static / masked …
    pub enabled: String,
}

/// Parse `systemctl show a b --property=Id,LoadState,ActiveState,UnitFileState` (blank-line separated).
pub fn parse_show(output: &str, units: &[&str]) -> BTreeMap<String, UnitState> {
    let mut out = BTreeMap::new();
    for (block, unit) in output.split("\n\n").zip(units) {
        let field = |name: &str| {
            block
                .lines()
                .find_map(|l| l.strip_prefix(&format!("{name}=")))
                .unwrap_or_default()
                .to_string()
        };
        out.insert(
            unit.to_string(),
            UnitState {
                loaded: field("LoadState") == "loaded",
                active: field("ActiveState"),
                enabled: field("UnitFileState"),
            },
        );
    }
    out
}

pub fn status(
    runner: &dyn Runner,
    units: &[&str],
) -> CoreResult<Option<BTreeMap<String, UnitState>>> {
    if runner.which("systemctl").is_none() {
        return Ok(None);
    }
    let names: Vec<String> = units.iter().map(|u| format!("{u}.service")).collect();
    let out = runner.run(
        &CommandSpec::new("systemctl")
            .arg("show")
            .args(names)
            .arg("--property=Id,LoadState,ActiveState,UnitFileState")
            .c_locale()
            .timeout_secs(10),
    )?;
    Ok(Some(parse_show(&out.stdout, units)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
}

impl ServiceAction {
    pub fn verb(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Enable => "enable",
            Self::Disable => "disable",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Stop => "Stop",
            Self::Restart => "Restart",
            Self::Enable => "Enable at boot",
            Self::Disable => "Disable at boot",
        }
    }
}

pub fn action_command(action: ServiceAction, unit: &str) -> CommandSpec {
    CommandSpec::new("systemctl")
        .arg(action.verb())
        .arg(unit)
        .admin()
        .timeout_secs(120)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_blocks_in_unit_order() {
        let out = "Id=mysql.service\nLoadState=loaded\nActiveState=active\nUnitFileState=enabled\n\nId=redis-server.service\nLoadState=not-found\nActiveState=inactive\nUnitFileState=\n";
        let map = parse_show(out, &["mysql", "redis-server"]);
        assert_eq!(
            map["mysql"],
            UnitState {
                loaded: true,
                active: "active".into(),
                enabled: "enabled".into()
            }
        );
        assert!(!map["redis-server"].loaded);
    }

    #[test]
    fn action_is_enumerated_and_privileged() {
        assert_eq!(
            action_command(ServiceAction::Restart, "mysql").argv(),
            vec!["pkexec", "systemctl", "restart", "mysql"]
        );
    }
}
