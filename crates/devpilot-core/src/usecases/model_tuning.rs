//! Ollama performance settings that decide how much of a model fits in GPU memory.
//!
//! They are environment variables of the `ollama` systemd service. DevPilot owns one drop-in
//! file (`devpilot.conf`); it never edits Ollama's own unit or other drop-ins.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Ctx, actions};
use crate::error::{CoreError, CoreResult};
use crate::process::CommandSpec;
use crate::tasks::TaskId;

pub const DROPIN_DIR: &str = "/etc/systemd/system/ollama.service.d";
pub const DROPIN_FILE: &str = "devpilot.conf";
pub const DEFAULT_CONTEXT: u32 = 4096;
const CONTEXTS: [u32; 7] = [2048, 4096, 8192, 16384, 32768, 65536, 131072];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tuning {
    pub flash_attention: bool,
    /// `f16`, `q8_0` or `q4_0`.
    pub kv_cache: String,
    /// Default context length in tokens; `None` keeps Ollama's own default.
    pub context: Option<u32>,
    pub parallel: Option<u8>,
    pub max_loaded: Option<u8>,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            flash_attention: false,
            kv_cache: "f16".into(),
            context: None,
            parallel: None,
            max_loaded: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TuningState {
    /// The `ollama` systemd service exists, so settings can be applied from here.
    pub service: bool,
    /// What the running service is configured with.
    pub effective: Tuning,
    /// DevPilot's drop-in file is present.
    pub managed: bool,
}

impl Tuning {
    pub fn validate(&self) -> CoreResult<()> {
        if !["f16", "q8_0", "q4_0"].contains(&self.kv_cache.as_str()) {
            return Err(CoreError::invalid(
                "Choose f16, q8_0 or q4_0 for the KV cache.",
            ));
        }
        if self.kv_cache != "f16" && !self.flash_attention {
            return Err(CoreError::invalid(
                "A quantized KV cache needs Flash Attention turned on.",
            ));
        }
        if self.context.is_some_and(|c| !CONTEXTS.contains(&c)) {
            return Err(CoreError::invalid("Choose a listed context length."));
        }
        if self.parallel.is_some_and(|n| !(1..=8).contains(&n))
            || self.max_loaded.is_some_and(|n| !(1..=4).contains(&n))
        {
            return Err(CoreError::invalid("That value is out of range."));
        }
        Ok(())
    }

    /// The drop-in file text. Only values that differ from Ollama's defaults are written.
    pub fn unit_text(&self) -> String {
        let mut lines = vec!["# Managed by DevPilot (Local Models > Performance). Delete this file to return to Ollama defaults.".to_string(), "[Service]".to_string()];
        let mut env = |k: &str, v: String| lines.push(format!("Environment=\"{k}={v}\""));
        if self.flash_attention {
            env("OLLAMA_FLASH_ATTENTION", "1".into());
        }
        if self.kv_cache != "f16" {
            env("OLLAMA_KV_CACHE_TYPE", self.kv_cache.clone());
        }
        if let Some(c) = self.context {
            env("OLLAMA_CONTEXT_LENGTH", c.to_string());
        }
        if let Some(n) = self.parallel {
            env("OLLAMA_NUM_PARALLEL", n.to_string());
        }
        if let Some(n) = self.max_loaded {
            env("OLLAMA_MAX_LOADED_MODELS", n.to_string());
        }
        lines.join("\n")
    }
}

/// Parse `systemctl show -p Environment` output (`Environment=A=1 B=2`).
pub fn parse_environment(text: &str) -> Tuning {
    let mut t = Tuning::default();
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix("Environment="))
        .unwrap_or("");
    for token in line.split_whitespace() {
        let token = token.trim_matches('"');
        let Some((key, value)) = token.split_once('=') else {
            continue;
        };
        let value = value.trim_matches('"');
        match key {
            "OLLAMA_FLASH_ATTENTION" => t.flash_attention = matches!(value, "1" | "true"),
            "OLLAMA_KV_CACHE_TYPE" if ["f16", "q8_0", "q4_0"].contains(&value) => {
                t.kv_cache = value.into()
            }
            "OLLAMA_CONTEXT_LENGTH" => t.context = value.parse().ok(),
            "OLLAMA_NUM_PARALLEL" => t.parallel = value.parse().ok(),
            "OLLAMA_MAX_LOADED_MODELS" => t.max_loaded = value.parse().ok(),
            _ => {}
        }
    }
    t
}

fn show(ctx: &Ctx) -> Option<String> {
    ctx.runner.which("systemctl")?;
    let out = ctx
        .runner
        .run(
            &CommandSpec::new("systemctl")
                .args([
                    "show",
                    "ollama.service",
                    "-p",
                    "LoadState",
                    "-p",
                    "Environment",
                ])
                .timeout_secs(5),
        )
        .ok()?;
    out.stdout
        .lines()
        .any(|l| l == "LoadState=loaded")
        .then_some(out.stdout)
}

pub fn state(ctx: &Ctx) -> TuningState {
    match show(ctx) {
        Some(text) => TuningState {
            service: true,
            effective: parse_environment(&text),
            managed: std::path::Path::new(DROPIN_DIR).join(DROPIN_FILE).exists(),
        },
        None => TuningState {
            service: false,
            effective: Tuning::default(),
            managed: false,
        },
    }
}

/// Fixed scripts: the file text arrives as an argument, never as script text.
const APPLY_SCRIPT: &str = r#"set -e
mkdir -p /etc/systemd/system/ollama.service.d
printf '%s\n' "$1" > /etc/systemd/system/ollama.service.d/devpilot.conf
systemctl daemon-reload
systemctl restart ollama"#;

const RESET_SCRIPT: &str = r#"set -e
rm -f /etc/systemd/system/ollama.service.d/devpilot.conf
systemctl daemon-reload
systemctl restart ollama"#;

fn ensure_service(ctx: &Ctx) -> CoreResult<()> {
    actions::require(ctx, "pkexec", "Install the policykit-1 package.")?;
    if show(ctx).is_none() {
        return Err(
            CoreError::conflict("Ollama is not running as a systemd service here.").with_hint(
                "Set the same variables in the environment where you start `ollama serve`.",
            ),
        );
    }
    Ok(())
}

/// Write the settings and restart Ollama (this unloads models that are in memory).
pub fn apply(ctx: &Ctx, tuning: &Tuning) -> CoreResult<TaskId> {
    tuning.validate()?;
    ensure_service(ctx)?;
    let spec = CommandSpec::new("sh")
        .args(["-c", APPLY_SCRIPT, "devpilot-ollama"])
        .arg(tuning.unit_text())
        .timeout_secs(120)
        .admin();
    run(
        ctx,
        "Apply Ollama performance settings",
        spec,
        tuning.clone(),
    )
}

/// Remove DevPilot's drop-in and restart Ollama with its defaults.
pub fn reset(ctx: &Ctx) -> CoreResult<TaskId> {
    ensure_service(ctx)?;
    let spec = CommandSpec::new("sh")
        .args(["-c", RESET_SCRIPT, "devpilot-ollama"])
        .timeout_secs(120)
        .admin();
    run(
        ctx,
        "Reset Ollama performance settings",
        spec,
        Tuning::default(),
    )
}

fn run(ctx: &Ctx, title: &str, spec: CommandSpec, expected: Tuning) -> CoreResult<TaskId> {
    let runner = ctx.runner.clone();
    ctx.tasks.spawn(title, "models", Some("models-copy".into()), move |task| {
        actions::run_logged(task, runner.as_ref(), &spec, "Ollama settings")?;
        // Confirm the service really runs with these values: another drop-in may override them.
        let shown = runner.run(&CommandSpec::new("systemctl").args(["show", "ollama.service", "-p", "Environment"]).timeout_secs(5))?;
        let actual = parse_environment(&shown.stdout);
        if actual != expected {
            return Err(CoreError::conflict("Ollama restarted, but another systemd setting overrides some values.")
                .with_hint(format!("Check `systemctl cat ollama` for other Environment lines. Running now: {actual:?}")));
        }
        task.line("Ollama restarted with the new settings.");
        Ok(Value::Null)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::{FakeRunner, Output};
    use crate::tasks::{NullSink, TaskManager, TaskStatus};
    use std::sync::Arc;

    fn ctx(fake: FakeRunner) -> (Ctx, tempfile::TempDir, Arc<FakeRunner>) {
        let home = tempfile::tempdir().unwrap();
        let fake = Arc::new(fake);
        (
            Ctx {
                runner: fake.clone(),
                paths: AppPaths::new(home.path()),
                tasks: TaskManager::new(Arc::new(NullSink)),
            },
            home,
            fake,
        )
    }

    fn tuned() -> Tuning {
        Tuning {
            flash_attention: true,
            kv_cache: "q8_0".into(),
            context: Some(8192),
            parallel: Some(1),
            max_loaded: None,
        }
    }

    #[test]
    fn scripts_use_the_documented_drop_in_path() {
        let path = format!("{DROPIN_DIR}/{DROPIN_FILE}");
        assert!(APPLY_SCRIPT.contains(&path) && RESET_SCRIPT.contains(&path));
    }

    #[test]
    fn renders_only_non_default_values_and_round_trips() {
        let text = tuned().unit_text();
        assert!(
            text.contains("OLLAMA_FLASH_ATTENTION=1")
                && text.contains("OLLAMA_KV_CACHE_TYPE=q8_0")
                && text.contains("OLLAMA_CONTEXT_LENGTH=8192")
        );
        assert!(!text.contains("MAX_LOADED"));
        let env: String = text
            .lines()
            .filter_map(|l| l.strip_prefix("Environment="))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(parse_environment(&format!("Environment={env}")), tuned());
        assert_eq!(
            parse_environment("Environment=OLLAMA_HOST=0.0.0.0"),
            Tuning::default()
        );
    }

    #[test]
    fn validates_values() {
        assert!(tuned().validate().is_ok());
        assert!(
            Tuning {
                flash_attention: false,
                ..tuned()
            }
            .validate()
            .is_err()
        );
        assert!(
            Tuning {
                kv_cache: "x; rm".into(),
                ..tuned()
            }
            .validate()
            .is_err()
        );
        assert!(
            Tuning {
                context: Some(1234),
                ..tuned()
            }
            .validate()
            .is_err()
        );
        assert!(
            Tuning {
                parallel: Some(99),
                ..tuned()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn apply_writes_through_one_pkexec_call_and_verifies() {
        let shown = "LoadState=loaded\nEnvironment=OLLAMA_FLASH_ATTENTION=1 OLLAMA_KV_CACHE_TYPE=q8_0 OLLAMA_CONTEXT_LENGTH=8192 OLLAMA_NUM_PARALLEL=1\n";
        let (c, _h, fake) = ctx(FakeRunner::new()
            .with_programs(&["pkexec", "systemctl"])
            .on(&["systemctl", "show"], Ok(Output::ok(shown)))
            .on(&["pkexec"], Ok(Output::ok(""))));
        let id = apply(&c, &tuned()).unwrap();
        assert_eq!(c.tasks.wait(id).unwrap().status, TaskStatus::Succeeded);
        let calls: Vec<Vec<String>> = fake
            .calls()
            .iter()
            .map(|c| c.argv())
            .filter(|a| a.first().is_some_and(|p| p == "pkexec"))
            .collect();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0][3], APPLY_SCRIPT);
        assert!(
            calls[0]
                .iter()
                .any(|a| a.contains("OLLAMA_CONTEXT_LENGTH=8192"))
        );
    }

    #[test]
    fn reports_when_another_override_wins() {
        let shown = "LoadState=loaded\nEnvironment=OLLAMA_CONTEXT_LENGTH=2048\n";
        let (c, _h, _) = ctx(FakeRunner::new()
            .with_programs(&["pkexec", "systemctl"])
            .on(&["systemctl", "show"], Ok(Output::ok(shown)))
            .on(&["pkexec"], Ok(Output::ok(""))));
        let id = apply(&c, &tuned()).unwrap();
        let done = c.tasks.wait(id).unwrap();
        assert_eq!(done.status, TaskStatus::Failed);
        assert!(done.error.unwrap().message.contains("overrides"));
    }

    #[test]
    fn refuses_without_a_systemd_service() {
        let (c, _h, _) = ctx(FakeRunner::new()
            .with_programs(&["pkexec", "systemctl"])
            .on(
                &["systemctl", "show"],
                Ok(Output::ok("LoadState=not-found\n")),
            ));
        assert!(apply(&c, &tuned()).is_err());
        assert!(!state(&c).service);
    }
}
