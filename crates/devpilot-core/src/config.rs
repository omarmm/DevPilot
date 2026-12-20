//! DevPilot configuration store (ADR-0003).
//!
//! The JSON document is shared with the legacy Tkinter app, so it is handled as a
//! `serde_json::Value` to preserve every key either app writes. Typed views are
//! extracted and written back field by field.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::error::{CoreError, CoreResult};
use crate::fsutil::atomic_write;
use crate::paths::AppPaths;

pub const SCHEMA_VERSION: u64 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GitProfile {
    pub id: String,
    pub name: String,
    pub git_name: String,
    pub email: String,
    pub host: String,
    pub username: String,
    pub auth: String,
    #[serde(default)]
    pub host_alias: String,
    #[serde(default)]
    pub key_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub git_profile_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Config {
    doc: Map<String, Value>,
    paths: AppPaths,
}

impl Config {
    fn defaults(paths: &AppPaths) -> Map<String, Value> {
        let root = paths.home().join("Projects");
        match json!({
            "schema_version": SCHEMA_VERSION,
            "settings": {"workspace_root": root.to_string_lossy()},
            "workspaces": [],
            "git_profiles": []
        }) {
            Value::Object(map) => map,
            _ => unreachable!(),
        }
    }

    /// Load the config, or defaults when the file does not exist.
    pub fn load(paths: &AppPaths) -> CoreResult<Self> {
        let file = paths.config_file();
        let mut doc = Self::defaults(paths);
        if file.is_file() {
            let text = std::fs::read_to_string(&file)?;
            let loaded: Value = serde_json::from_str(&text).map_err(|err| {
                CoreError::invalid(format!("DevPilot configuration is not valid JSON: {err}"))
                    .with_hint(format!(
                        "Fix or move {} — a backup of it exists under Backup & Migration.",
                        file.display()
                    ))
            })?;
            let Value::Object(loaded) = loaded else {
                return Err(CoreError::invalid(
                    "DevPilot configuration must be a JSON object.",
                ));
            };
            match loaded.get("schema_version").and_then(Value::as_u64) {
                Some(1 | 2) | None => {}
                Some(other) => {
                    return Err(CoreError::new(
                        crate::error::ErrorCode::Unsupported,
                        format!(
                            "Configuration schema {other} is newer than this DevPilot supports."
                        ),
                    )
                    .with_hint("Update DevPilot."));
                }
            }
            // Shallow merge like the legacy app; nested defaults are filled below.
            for (key, value) in loaded {
                doc.insert(key, value);
            }
            doc.insert("schema_version".into(), json!(SCHEMA_VERSION));
            for key in ["workspaces", "git_profiles"] {
                if !doc.get(key).is_some_and(Value::is_array) {
                    doc.insert(key.into(), json!([]));
                }
            }
            let default_root = paths.home().join("Projects").to_string_lossy().into_owned();
            let settings = doc.entry("settings").or_insert_with(|| json!({}));
            if !settings.is_object() {
                *settings = json!({});
            }
            if let Some(obj) = settings.as_object_mut() {
                obj.entry("workspace_root").or_insert(json!(default_root));
            }
        }
        Ok(Self {
            doc,
            paths: paths.clone(),
        })
    }

    pub fn save(&self) -> CoreResult<()> {
        let text = serde_json::to_string_pretty(&Value::Object(self.doc.clone()))?;
        atomic_write(&self.paths.config_file(), text.as_bytes(), 0o600)
    }

    pub fn workspace_root(&self) -> String {
        self.doc["settings"]["workspace_root"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    pub fn set_workspace_root(&mut self, root: &str) -> CoreResult<()> {
        if !std::path::Path::new(root).is_absolute() {
            return Err(CoreError::invalid(
                "The workspace root must be an absolute path.",
            ));
        }
        self.doc["settings"]["workspace_root"] = json!(root);
        Ok(())
    }

    /// Additional roots (new in the Tauri app; the legacy app ignores this key).
    pub fn extra_workspace_roots(&self) -> Vec<String> {
        self.doc
            .get("workspace_roots")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_extra_workspace_roots(&mut self, roots: &[String]) {
        self.doc.insert("workspace_roots".into(), json!(roots));
    }

    pub fn git_profiles(&self) -> Vec<GitProfile> {
        self.typed_list("git_profiles")
    }

    pub fn set_git_profiles(&mut self, profiles: &[GitProfile]) -> CoreResult<()> {
        self.doc
            .insert("git_profiles".into(), serde_json::to_value(profiles)?);
        Ok(())
    }

    pub fn workspaces(&self) -> Vec<Workspace> {
        self.typed_list("workspaces")
    }

    pub fn set_workspaces(&mut self, workspaces: &[Workspace]) -> CoreResult<()> {
        self.doc
            .insert("workspaces".into(), serde_json::to_value(workspaces)?);
        Ok(())
    }

    /// UI preferences, stored under `ui` (non-sensitive).
    pub fn ui(&self) -> Value {
        self.doc.get("ui").cloned().unwrap_or_else(|| json!({}))
    }

    /// Shallow-merge `patch` into the stored UI preferences; a `null` value
    /// removes that key. Unrelated preferences are kept.
    pub fn set_ui(&mut self, patch: Value) -> CoreResult<()> {
        let Value::Object(patch) = patch else {
            return Err(CoreError::invalid("UI preferences must be an object."));
        };
        let mut ui = match self.doc.remove("ui") {
            Some(Value::Object(existing)) => existing,
            _ => serde_json::Map::new(),
        };
        for (key, value) in patch {
            if value.is_null() {
                ui.remove(&key);
            } else {
                ui.insert(key, value);
            }
        }
        self.doc.insert("ui".into(), Value::Object(ui));
        Ok(())
    }

    /// Entries that fail to parse are skipped rather than failing the whole load;
    /// the raw document still preserves them on save.
    fn typed_list<T: for<'de> Deserialize<'de>>(&self, key: &str) -> Vec<T> {
        self.doc
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| serde_json::from_value(v.clone()).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn raw(&self) -> &Map<String, Value> {
        &self.doc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, AppPaths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        (dir, paths)
    }

    #[test]
    fn defaults_when_missing() {
        let (_d, paths) = paths();
        let cfg = Config::load(&paths).unwrap();
        assert_eq!(
            cfg.workspace_root(),
            paths.home().join("Projects").to_string_lossy()
        );
        assert!(cfg.git_profiles().is_empty());
    }

    #[test]
    fn preserves_unknown_keys_written_by_other_versions() {
        let (_d, paths) = paths();
        let file = paths.config_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"schema_version":2,"settings":{"workspace_root":"/w","legacy_flag":true},"future":{"x":1},"workspaces":[],"git_profiles":[]}"#).unwrap();
        let mut cfg = Config::load(&paths).unwrap();
        cfg.set_ui(json!({"theme":"dark"})).unwrap();
        cfg.save().unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved["future"]["x"], 1);
        assert_eq!(saved["settings"]["legacy_flag"], true);
        assert_eq!(saved["ui"]["theme"], "dark");
        assert_eq!(
            saved["schema_version"], 2,
            "must stay readable by the legacy app"
        );
    }

    #[test]
    fn rejects_newer_schema_and_invalid_json_with_hints() {
        let (_d, paths) = paths();
        let file = paths.config_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"schema_version":9}"#).unwrap();
        assert!(Config::load(&paths).is_err());
        std::fs::write(&file, "{not json").unwrap();
        let err = Config::load(&paths).unwrap_err();
        assert!(err.hint.is_some());
    }

    #[test]
    fn reads_legacy_profiles_and_workspaces() {
        let (_d, paths) = paths();
        let file = paths.config_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"schema_version":2,"settings":{"workspace_root":"/w"},
            "workspaces":[{"id":"w1","name":"app","path":"/w/app","git_profile_id":"p1"}],
            "git_profiles":[{"id":"p1","name":"Work","git_name":"Dev","email":"d@x.io","host":"github.com","username":"dev","auth":"ssh","host_alias":"github-work","key_path":"/k"},{"broken":true}]}"#).unwrap();
        let cfg = Config::load(&paths).unwrap();
        assert_eq!(cfg.git_profiles().len(), 1);
        assert_eq!(cfg.workspaces()[0].git_profile_id.as_deref(), Some("p1"));
        assert_eq!(
            cfg.raw()["git_profiles"].as_array().unwrap().len(),
            2,
            "unparseable entry is preserved"
        );
    }

    #[test]
    fn workspace_root_must_be_absolute() {
        let (_d, paths) = paths();
        let mut cfg = Config::load(&paths).unwrap();
        assert!(cfg.set_workspace_root("relative/dir").is_err());
    }

    #[test]
    fn ui_preferences_merge_instead_of_replacing() {
        let (_dir, paths) = paths();
        let mut cfg = Config::load(&paths).unwrap();
        cfg.set_ui(json!({"theme": "dark"})).unwrap();
        cfg.set_ui(json!({"lastSection": "environment"})).unwrap();
        assert_eq!(
            cfg.ui(),
            json!({"theme": "dark", "lastSection": "environment"})
        );
        cfg.set_ui(json!({"theme": null})).unwrap();
        assert_eq!(cfg.ui(), json!({"lastSection": "environment"}));
        assert!(cfg.set_ui(json!("dark")).is_err());
    }
}
