//! Stack components: what a project may need, how to detect it, how to install it.
//! The built-in catalogue is data; users add or override entries in
//! `~/.config/devpilot/stacks.json`. Entries are validated before use, so a
//! catalogue can never inject arbitrary shell text.

use std::collections::{BTreeMap, BTreeSet};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const BUILTIN: &str = include_str!("stack_catalog.json");

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Detect {
    #[serde(default)]
    pub npm: Vec<String>,
    #[serde(default)]
    pub composer: Vec<String>,
    #[serde(default)]
    pub python: Vec<String>,
    /// Lower-case substrings looked for in `.env*` and compose files (values are never shown).
    #[serde(default)]
    pub text: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstalledIf {
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub packages: Vec<String>,
    /// A DevPilot-managed container counts as installed.
    #[serde(default)]
    pub container: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Install {
    Apt {
        packages: Vec<String>,
    },
    Docker {
        image: String,
        port: u16,
        #[serde(default)]
        volume: Option<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    Manual {
        url: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Component {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub detect: Detect,
    #[serde(default)]
    pub installed_if: InstalledIf,
    pub install: Install,
    #[serde(default)]
    pub note: Option<String>,
}

/// Why an entry was rejected.
pub fn validate(component: &Component) -> Result<(), String> {
    let id = Regex::new(r"^[a-z0-9][a-z0-9-]{0,31}$").expect("valid");
    let pkg = Regex::new(r"^[a-z0-9][a-z0-9+.\-]{0,63}$").expect("valid");
    let image =
        Regex::new(r"^[a-z0-9][a-z0-9._/\-]{0,100}(:[A-Za-z0-9._\-]{1,64})?$").expect("valid");
    let key = Regex::new(r"^[A-Z_][A-Z0-9_]{0,63}$").expect("valid");
    let command = Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._+\-]{0,63}$").expect("valid");
    if !id.is_match(&component.id) {
        return Err(format!(
            "“{}” is not a valid id (lower-case letters, digits, dashes).",
            component.id
        ));
    }
    if component.name.trim().is_empty() || component.name.len() > 80 {
        return Err("Name must be 1-80 characters.".into());
    }
    if component
        .installed_if
        .commands
        .iter()
        .any(|c| !command.is_match(c))
        || component
            .installed_if
            .packages
            .iter()
            .any(|p| !pkg.is_match(p))
    {
        return Err("Invalid command or package name in installed_if.".into());
    }
    match &component.install {
        Install::Apt { packages } => {
            if packages.is_empty() || packages.iter().any(|p| !pkg.is_match(p)) {
                return Err("Apt packages must be valid Debian package names.".into());
            }
        }
        Install::Docker {
            image: img,
            port,
            volume,
            env,
        } => {
            if !image.is_match(img) {
                return Err("Invalid Docker image name.".into());
            }
            if *port == 0 {
                return Err("Port must be between 1 and 65535.".into());
            }
            if let Some(v) = volume {
                if !v.starts_with('/') || v.contains([':', '\n', ' ']) {
                    return Err("Volume must be an absolute container path.".into());
                }
            }
            if env
                .iter()
                .any(|(k, v)| !key.is_match(k) || v.contains(['\n', '\0']))
            {
                return Err("Invalid environment variable.".into());
            }
        }
        Install::Manual { url } => {
            if !url.starts_with("https://") {
                return Err("Manual install links must be https URLs.".into());
            }
        }
    }
    Ok(())
}

pub fn builtin() -> Vec<Component> {
    serde_json::from_str(BUILTIN).expect("built-in stack catalogue is valid")
}

pub struct Merged {
    pub components: Vec<Component>,
    pub errors: Vec<String>,
}

/// Built-ins first, then the user's file: same id replaces, new ids are added.
pub fn merge(user_text: Option<&str>) -> Merged {
    let mut components = builtin();
    let mut errors = Vec::new();
    if let Some(text) = user_text.filter(|t| !t.trim().is_empty()) {
        match serde_json::from_str::<Value>(text) {
            Ok(value) => {
                let list = value
                    .get("components")
                    .cloned()
                    .or_else(|| value.is_array().then(|| value.clone()))
                    .unwrap_or(Value::Null);
                match list {
                    Value::Array(items) => {
                        for item in items {
                            match serde_json::from_value::<Component>(item.clone()) {
                                Ok(c) => match validate(&c) {
                                    Ok(()) => {
                                        if let Some(slot) =
                                            components.iter_mut().find(|e| e.id == c.id)
                                        {
                                            *slot = c;
                                        } else {
                                            components.push(c);
                                        }
                                    }
                                    Err(why) => errors.push(why),
                                },
                                Err(err) => errors.push(format!(
                                    "Skipped an entry ({}): {err}",
                                    item.get("id").and_then(Value::as_str).unwrap_or("no id")
                                )),
                            }
                        }
                    }
                    _ => errors.push("stacks.json needs a \"components\" list.".into()),
                }
            }
            Err(err) => errors.push(format!("stacks.json is not valid JSON: {err}")),
        }
    }
    Merged { components, errors }
}

/// What a project directory declares, extracted once.
#[derive(Debug, Default, Clone)]
pub struct ProjectFacts {
    pub npm: BTreeSet<String>,
    pub composer: BTreeSet<String>,
    pub python: BTreeSet<String>,
    /// Lower-cased text of `.env*` and compose files.
    pub text: String,
    pub files: BTreeSet<String>,
}

fn keys_of(value: &Value, sections: &[&str]) -> Vec<String> {
    sections
        .iter()
        .filter_map(|s| value.get(*s).and_then(Value::as_object))
        .flat_map(|m| m.keys().cloned())
        .collect()
}

pub fn parse_package_json(text: &str) -> Vec<String> {
    serde_json::from_str::<Value>(text)
        .map(|v| {
            keys_of(
                &v,
                &[
                    "dependencies",
                    "devDependencies",
                    "peerDependencies",
                    "optionalDependencies",
                ],
            )
        })
        .unwrap_or_default()
}

pub fn parse_composer_json(text: &str) -> Vec<String> {
    serde_json::from_str::<Value>(text)
        .map(|v| keys_of(&v, &["require", "require-dev"]))
        .unwrap_or_default()
}

/// Package names from requirements files and `pyproject.toml` dependency text.
pub fn parse_python(text: &str) -> Vec<String> {
    let name = Regex::new(r#"(?m)^\s*"?([A-Za-z][A-Za-z0-9._-]*)"#).expect("valid");
    let quoted = Regex::new(r#""([A-Za-z][A-Za-z0-9._-]*)\s*(?:[\[=<>~!;,"])"#).expect("valid");
    let mut found: Vec<String> = text
        .lines()
        .filter(|l| !l.trim_start().starts_with(['#', '-', '[']))
        .filter_map(|l| name.captures(l).map(|c| c[1].to_lowercase()))
        .collect();
    found.extend(quoted.captures_iter(text).map(|c| c[1].to_lowercase()));
    found
}

/// Reasons (never values) why `component` is needed by a project.
pub fn reasons(component: &Component, facts: &ProjectFacts) -> Vec<String> {
    let d = &component.detect;
    let mut out = Vec::new();
    for n in &d.npm {
        if facts.npm.contains(n) {
            out.push(format!("package.json uses {n}"));
        }
    }
    for n in &d.composer {
        if facts.composer.contains(n) {
            out.push(format!("composer.json requires {n}"));
        }
    }
    for n in &d.python {
        if facts.python.contains(&n.to_lowercase()) {
            out.push(format!("Python dependency {n}"));
        }
    }
    for t in &d.text {
        if facts.text.contains(&t.to_lowercase()) {
            out.push(format!("configuration mentions “{t}”"));
        }
    }
    for f in &d.files {
        if facts.files.contains(f) {
            out.push(format!("has {f}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_catalogue_is_valid() {
        for c in builtin() {
            validate(&c).unwrap_or_else(|e| panic!("{}: {e}", c.id));
        }
    }

    #[test]
    fn user_entries_add_override_and_are_validated() {
        let merged = merge(Some(
            r#"{"components":[
              {"id":"mongodb","name":"MongoDB 6","install":{"type":"docker","image":"mongo:6","port":27017}},
              {"id":"rabbitmq","name":"RabbitMQ","detect":{"npm":["amqplib"]},"install":{"type":"apt","packages":["rabbitmq-server"]}},
              {"id":"evil","name":"Bad","install":{"type":"apt","packages":["x; rm -rf /"]}},
              {"id":"Bad Id","name":"Bad","install":{"type":"apt","packages":["curl"]}}
            ]}"#,
        ));
        assert_eq!(merged.errors.len(), 2, "{:?}", merged.errors);
        assert_eq!(
            merged
                .components
                .iter()
                .find(|c| c.id == "mongodb")
                .unwrap()
                .name,
            "MongoDB 6"
        );
        assert!(merged.components.iter().any(|c| c.id == "rabbitmq"));
        assert!(!merged.components.iter().any(|c| c.id == "evil"));
        assert!(merge(Some("not json")).errors[0].contains("not valid JSON"));
    }

    #[test]
    fn detects_from_dependencies_files_and_env_text() {
        let mut facts = ProjectFacts::default();
        facts.npm.extend(parse_package_json(
            r#"{"dependencies":{"mongoose":"^8"},"devDependencies":{"jest":"1"}}"#,
        ));
        facts.python.extend(parse_python(
            "# deps\nRedis==5.0\npsycopg2-binary>=2\n-r other.txt\n",
        ));
        facts.text = "mongo_url=mongodb://localhost/app\n".into();
        facts.files.insert("package.json".into());
        let all = builtin();
        let by = |id: &str| all.iter().find(|c| c.id == id).unwrap();
        assert_eq!(reasons(by("mongodb"), &facts).len(), 2);
        assert!(!reasons(by("redis"), &facts).is_empty());
        assert!(!reasons(by("postgresql"), &facts).is_empty());
        assert!(!reasons(by("node"), &facts).is_empty());
        assert!(reasons(by("php"), &facts).is_empty());
        // Only reasons, never values.
        assert!(
            reasons(by("mongodb"), &facts)
                .iter()
                .all(|r| !r.contains("localhost"))
        );
    }

    #[test]
    fn python_parser_reads_pyproject_lists() {
        let names = parse_python(
            "[project]\ndependencies = [\n  \"pymongo>=4\",\n  \"fastapi[all]\",\n]\n",
        );
        assert!(names.contains(&"pymongo".to_string()) && names.contains(&"fastapi".to_string()));
    }
}
