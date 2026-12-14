use std::fs;

use serde::Serialize;
use serde_json::Value;

use super::Ctx;
use crate::error::CoreResult;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupEntry {
    pub id: String,
    pub path: String,
    pub files: usize,
    pub items: Vec<String>,
}

/// Local backup sets, newest first. Directory names are timestamps (`%Y%m%d-%H%M%S-%f`).
pub fn list(ctx: &Ctx) -> CoreResult<Vec<BackupEntry>> {
    let dir = ctx.paths.backup_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(vec![]);
    };
    let mut out: Vec<BackupEntry> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let manifest: Option<Value> = fs::read_to_string(e.path().join("manifest.json"))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok());
            let items: Vec<String> = manifest
                .as_ref()
                .and_then(|m| m.get("items")?.as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter(|i| i.get("copied").and_then(Value::as_bool).unwrap_or(false))
                .filter_map(|i| i.get("path")?.as_str().map(String::from))
                .collect();
            BackupEntry {
                id: e.file_name().to_string_lossy().into_owned(),
                path: e.path().to_string_lossy().into_owned(),
                files: items.len(),
                items,
            }
        })
        .collect();
    out.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(out)
}
