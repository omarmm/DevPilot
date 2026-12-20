//! Merge Serena into OpenCode's JSON config without dropping unrelated settings.

use serde_json::{Map, Value, json};

use crate::error::{CoreError, CoreResult};

pub fn merge_serena(
    content: &str,
    command: Option<&[String]>,
    enabled: Option<bool>,
) -> CoreResult<String> {
    let mut data: Value = if content.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(content).map_err(|_| {
            CoreError::invalid(
                "OpenCode config is not strict JSON; JSONC files with comments are left untouched.",
            )
        })?
    };
    let root = data
        .as_object_mut()
        .ok_or_else(|| CoreError::invalid("OpenCode config root must be a JSON object."))?;
    let mcp = root.entry("mcp").or_insert_with(|| json!({}));
    let mcp = mcp
        .as_object_mut()
        .ok_or_else(|| CoreError::invalid("OpenCode 'mcp' setting must be a JSON object."))?;
    let mut entry = match mcp.get("serena") {
        None => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => {
            return Err(CoreError::invalid(
                "Existing OpenCode Serena entry is not an object.",
            ));
        }
    };
    entry.entry("type").or_insert(json!("local"));
    if let Some(command) = command {
        entry.insert("command".into(), json!(command));
    }
    if let Some(enabled) = enabled {
        entry.insert("enabled".into(), json!(enabled));
    }
    mcp.insert("serena".into(), Value::Object(entry));
    Ok(serde_json::to_string_pretty(&data)? + "\n")
}

/// `Some(enabled)` if a Serena MCP entry exists.
pub fn serena_state(content: &str) -> Option<bool> {
    let data: Value = serde_json::from_str(content).ok()?;
    let entry = data.get("mcp")?.get("serena")?.as_object()?;
    Some(
        entry
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_unrelated_settings() {
        let original = r#"{"theme":"dark","mcp":{"other":{"type":"local","command":["o"]}}}"#;
        let cmd = vec!["/usr/bin/serena".to_string(), "start-mcp-server".into()];
        let out: Value =
            serde_json::from_str(&merge_serena(original, Some(&cmd), Some(true)).unwrap()).unwrap();
        assert_eq!(out["theme"], "dark");
        assert_eq!(out["mcp"]["other"]["command"][0], "o");
        assert_eq!(out["mcp"]["serena"]["command"][1], "start-mcp-server");
        assert_eq!(serena_state(&out.to_string()), Some(true));
    }

    #[test]
    fn toggles_without_replacing_command() {
        let original =
            r#"{"mcp":{"serena":{"type":"local","command":["uvx","serena"],"enabled":true}}}"#;
        let out: Value =
            serde_json::from_str(&merge_serena(original, None, Some(false)).unwrap()).unwrap();
        assert_eq!(out["mcp"]["serena"]["command"][0], "uvx");
        assert_eq!(out["mcp"]["serena"]["enabled"], false);
    }

    #[test]
    fn rejects_jsonc_and_bad_shapes() {
        assert!(merge_serena("{ // c\n }", None, None).is_err());
        assert!(merge_serena(r#"{"mcp":[]}"#, None, None).is_err());
        assert!(merge_serena("[]", None, None).is_err());
    }
}
