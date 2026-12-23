//! Local models served by Ollama: what is installed, whether this machine can run it,
//! and confirmed add/remove actions. Metadata comes from Ollama's loopback API.

use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

use super::model_tuning::{self, TuningState};
use super::{Ctx, actions};
use crate::adapters::hardware::{self, Hardware};
use crate::adapters::local_http;
use crate::adapters::terminal;
use crate::domain::models::{self, AdviceInput, Fit, Suggestion};
use crate::error::{CoreError, CoreResult};
use crate::process::CommandSpec;
use crate::tasks::TaskId;

const OLLAMA_PORT: u16 = 11434;
const TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledModel {
    pub name: String,
    pub size_mb: u64,
    pub family: String,
    pub parameter_size: String,
    pub quantization: String,
    pub context_length: Option<u64>,
    pub capabilities: Vec<String>,
    pub capabilities_known: bool,
    pub modified_at: String,
    /// Share of the loaded model that sits in GPU memory, when it is loaded right now.
    pub loaded_gpu_percent: Option<u8>,
    pub loaded: bool,
    pub fit: Fit,
    /// Settings that could move more of this model onto the GPU. Empty when none apply.
    pub advice: Vec<String>,
    /// The latest chat test of this model on this computer.
    pub last_test: Option<super::model_test::LastTest>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsSnapshot {
    pub tuning: TuningState,
    /// What installing Ollama here would do, shown before the user confirms. Empty once installed.
    pub install_notes: Vec<String>,
    pub install_command: &'static str,
    /// `ready`, `notRunning` or `notInstalled`.
    pub state: &'static str,
    pub version: Option<String>,
    pub hardware: Hardware,
    pub models: Vec<InstalledModel>,
    pub suggestions: Vec<Suggestion>,
    pub models_dir: String,
}

fn json_get(port: u16, path: &str) -> Option<Value> {
    let (status, body) = local_http::get(port, path, TIMEOUT)?;
    (status == 200)
        .then(|| serde_json::from_str(&body).ok())
        .flatten()
}

fn show(port: u16, name: &str) -> Option<Value> {
    let (status, body) = local_http::post_json(
        port,
        "/api/show",
        &json!({ "model": name }).to_string(),
        Duration::from_secs(4),
    )?;
    (status == 200)
        .then(|| serde_json::from_str(&body).ok())
        .flatten()
}

pub(crate) fn models_dir(ctx: &Ctx) -> std::path::PathBuf {
    if let Some(dir) = std::env::var_os("OLLAMA_MODELS")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return dir;
    }
    let system = std::path::Path::new("/usr/share/ollama/.ollama/models");
    if system.exists() {
        return system.to_path_buf();
    }
    ctx.paths.home().join(".ollama/models")
}

/// Hardware as Ollama can use it: system memory held by models that are loaded now counts
/// as available, because Ollama unloads idle models when another one needs the space.
pub(crate) fn hardware_for_loading(hardware: &Hardware, ps: Option<&Value>) -> Hardware {
    let held: u64 = ps
        .and_then(|p| p["models"].as_array())
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let size = m["size"].as_u64().unwrap_or(0);
            size.saturating_sub(m["size_vram"].as_u64().unwrap_or(0))
        })
        .sum();
    let available = hardware.ram_available_mb + held / (1024 * 1024);
    Hardware {
        ram_available_mb: available.min(hardware.ram_total_mb),
        ..hardware.clone()
    }
}

/// Bytes of KV cache per token (f16), from the architecture fields `/api/show` reports.
fn kv_bytes_per_token(info: &Value) -> Option<u64> {
    let m = info.get("model_info")?;
    let arch = m.get("general.architecture")?.as_str()?;
    let field = |k: &str| m.get(format!("{arch}.{k}")).and_then(Value::as_u64);
    let layers = field("block_count")?;
    let heads = field("attention.head_count")?;
    let kv_heads = field("attention.head_count_kv").unwrap_or(heads);
    let head_dim = field("attention.key_length")
        .or_else(|| field("embedding_length").map(|e| e / heads.max(1)))?;
    Some(2 * layers * kv_heads * head_dim * 2)
}

fn context_length(info: &Value) -> Option<u64> {
    info.get("model_info")?
        .as_object()?
        .iter()
        .find(|(k, _)| k.ends_with(".context_length"))
        .and_then(|(_, v)| v.as_u64())
}

pub fn snapshot(ctx: &Ctx) -> CoreResult<ModelsSnapshot> {
    snapshot_on(ctx, OLLAMA_PORT)
}

pub(crate) fn snapshot_on(ctx: &Ctx, port: u16) -> CoreResult<ModelsSnapshot> {
    let dir = models_dir(ctx);
    let hardware = hardware::detect(ctx.runner.as_ref(), &dir);
    let tags = json_get(port, "/api/tags");
    let installed = ctx.runner.which("ollama").is_some();
    let Some(tags) = tags else {
        return Ok(ModelsSnapshot {
            install_command: INSTALL_COMMAND,
            install_notes: if installed {
                Vec::new()
            } else {
                install_notes(ctx, &hardware)
            },
            tuning: model_tuning::state(ctx),
            state: if installed {
                "notRunning"
            } else {
                "notInstalled"
            },
            version: None,
            suggestions: models::suggestions(&hardware, &[]),
            hardware,
            models: Vec::new(),
            models_dir: dir.to_string_lossy().into_owned(),
        });
    };
    let tuning = model_tuning::state(ctx);
    let last_tests = super::model_test::load_last(&ctx.paths);
    let version =
        json_get(port, "/api/version").and_then(|v| v["version"].as_str().map(String::from));
    let running = json_get(port, "/api/ps");
    let usable = hardware_for_loading(&hardware, running.as_ref());
    let loaded = |name: &str| -> Option<(u64, u64)> {
        running
            .as_ref()?
            .get("models")?
            .as_array()?
            .iter()
            .find(|m| m["name"].as_str() == Some(name))
            .map(|m| {
                (
                    m["size"].as_u64().unwrap_or(0),
                    m["size_vram"].as_u64().unwrap_or(0),
                )
            })
    };
    let mut models: Vec<InstalledModel> = tags["models"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|m| {
            let name = m["name"].as_str()?.to_string();
            let size_mb = m["size"].as_u64().unwrap_or(0) / (1024 * 1024);
            let info = show(port, &name);
            let caps: Option<Vec<String>> = info
                .as_ref()
                .and_then(|i| i.get("capabilities"))
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|c| c.as_str().map(String::from))
                        .collect()
                });
            let details = &m["details"];
            let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
            let load = loaded(&name);
            let fit = models::fit(size_mb, &usable);
            let quantization = text(&details["quantization_level"]);
            let model_context = info.as_ref().and_then(context_length);
            let advice = if fit.level == models::FitLevel::Partial {
                models::advice(&AdviceInput {
                    weights_mb: size_mb,
                    quantization: &quantization,
                    kv_bytes_per_token: info.as_ref().and_then(kv_bytes_per_token),
                    model_context,
                    current_context: tuning
                        .effective
                        .context
                        .unwrap_or(model_tuning::DEFAULT_CONTEXT),
                    kv_cache: &tuning.effective.kv_cache,
                    vram_total_mb: hardware.vram_total_mb(),
                })
            } else {
                Vec::new()
            };
            Some(InstalledModel {
                last_test: last_tests.get(&name).cloned(),
                advice,
                fit,
                size_mb,
                family: text(&details["family"]),
                parameter_size: text(&details["parameter_size"]),
                quantization,
                context_length: model_context,
                capabilities_known: caps.is_some(),
                capabilities: caps.unwrap_or_default(),
                modified_at: text(&m["modified_at"]),
                loaded: load.is_some(),
                loaded_gpu_percent: load
                    .filter(|(size, _)| *size > 0)
                    .map(|(size, vram)| ((vram * 100) / size).min(100) as u8),
                name,
            })
        })
        .collect();
    models.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<String> = models.iter().map(|m| m.name.clone()).collect();
    Ok(ModelsSnapshot {
        install_command: INSTALL_COMMAND,
        install_notes: Vec::new(),
        tuning,
        state: "ready",
        version,
        suggestions: models::suggestions(&usable, &names),
        hardware,
        models,
        models_dir: dir.to_string_lossy().into_owned(),
    })
}

/// The official installer, downloaded to a file first so a broken download never runs half a script.
pub const INSTALL_COMMAND: &str = "curl -fsSL https://ollama.com/install.sh -o /tmp/devpilot-ollama-install.sh && sh /tmp/devpilot-ollama-install.sh";

/// What the installer will do on this computer, from the hardware that was detected.
pub(crate) fn install_notes(ctx: &Ctx, hw: &Hardware) -> Vec<String> {
    let mut notes = vec!["Uses Ollama's official installer. It asks for your administrator password in the terminal, creates an `ollama` user and a systemd service, and starts it. The download is roughly 2 GB.".to_string()];
    let nvidia_card = ctx
        .runner
        .run(&CommandSpec::new("lspci").timeout_secs(5))
        .is_ok_and(|o| {
            o.stdout
                .lines()
                .any(|l| l.contains("NVIDIA") && (l.contains("VGA") || l.contains("3D controller")))
        });
    if hw.gpus.iter().any(|g| g.vendor == "NVIDIA") {
        notes.push("NVIDIA GPU and driver found: Ollama will use it through CUDA.".into());
    } else if nvidia_card {
        notes.push("An NVIDIA card is present but its driver is not working (nvidia-smi is missing). Ollama would run on the CPU. Install the NVIDIA driver first (Driver Manager / Additional Drivers), restart, then install Ollama.".into());
    } else if hw.gpus.iter().any(|g| g.vendor == "AMD") {
        notes.push("AMD GPU found: the installer also downloads the ROCm components, which adds another 1 to 2 GB.".into());
    } else {
        notes.push(
            "No supported GPU found: models will run on the CPU, so choose small ones.".into(),
        );
    }
    notes
}

/// Open the official installer in a visible terminal (it needs the user's sudo password).
pub fn install_ollama(ctx: &Ctx) -> CoreResult<()> {
    if ctx.runner.which("ollama").is_some() {
        return Err(CoreError::conflict("Ollama is already installed."));
    }
    actions::require(ctx, "curl", "Install curl first: sudo apt install curl")?;
    let home = ctx.paths.home();
    let script = terminal::script_in_dir(home, &["sh", "-c", INSTALL_COMMAND]);
    actions::open_terminal(ctx, home, &script)
}

/// Download a model. Names are validated; a known size is checked against free disk space.
pub fn pull(ctx: &Ctx, name: &str) -> CoreResult<TaskId> {
    if !models::valid_name(name) {
        return Err(CoreError::invalid(
            "That is not a valid model name. Use names like qwen3:8b.",
        ));
    }
    actions::require(
        ctx,
        "ollama",
        "Install Ollama first: https://ollama.com/download",
    )?;
    let wanted = name.strip_suffix(":latest").unwrap_or(name);
    if let Some(known) = models::catalog().into_iter().find(|m| m.name == wanted) {
        let free = hardware::detect(ctx.runner.as_ref(), &models_dir(ctx)).disk_free_mb;
        if free.is_some_and(|f| f < known.size_mb + known.size_mb / 10 + 512) {
            return Err(CoreError::conflict(format!(
                "Not enough disk space: {name} needs about {} MB and {} MB are free.",
                known.size_mb,
                free.unwrap_or(0)
            )));
        }
    }
    let spec = CommandSpec::new("ollama")
        .args(["pull", name])
        .timeout_secs(4 * 3600);
    actions::command_task(ctx, format!("Download {name}"), "models", spec, "Ollama")
}

/// Remove an installed model. Only names Ollama itself lists can be removed.
pub fn remove(ctx: &Ctx, name: &str) -> CoreResult<TaskId> {
    remove_on(ctx, name, OLLAMA_PORT)
}

pub(crate) fn remove_on(ctx: &Ctx, name: &str, port: u16) -> CoreResult<TaskId> {
    actions::require(ctx, "ollama", "Ollama is not installed.")?;
    let tags = json_get(port, "/api/tags")
        .ok_or_else(|| CoreError::not_found("Ollama is not running. Start it, then try again."))?;
    let exists = tags["models"]
        .as_array()
        .is_some_and(|a| a.iter().any(|m| m["name"].as_str() == Some(name)));
    if !exists {
        return Err(CoreError::not_found("That model is not installed."));
    }
    let spec = CommandSpec::new("ollama")
        .args(["rm", name])
        .timeout_secs(120);
    actions::command_task(ctx, format!("Remove {name}"), "models", spec, "Ollama")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::{FakeRunner, Output};
    use crate::tasks::{NullSink, TaskManager, TaskStatus};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    fn serve() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut req = String::new();
                let mut buf = [0u8; 2048];
                loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    req.push_str(&String::from_utf8_lossy(&buf[..n]));
                    let complete = req.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                        head.lines()
                            .find_map(|l| l.strip_prefix("Content-Length: "))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .is_none_or(|len| body.len() >= len)
                    });
                    if n == 0 || complete {
                        break;
                    }
                }
                let body = if req.starts_with("GET /api/tags") {
                    r#"{"models":[{"name":"qwen3:8b","size":5580000000,"modified_at":"2026-12-01T10:00:00Z","details":{"family":"qwen3","parameter_size":"8.2B","quantization_level":"Q4_K_M"}},{"name":"llama3.2:1b","size":1300000000,"details":{"family":"llama","parameter_size":"1.2B","quantization_level":"Q8_0"}}]}"#
                } else if req.starts_with("GET /api/version") {
                    r#"{"version":"0.9.0"}"#
                } else if req.starts_with("GET /api/ps") {
                    r#"{"models":[{"name":"qwen3:8b","size":6000,"size_vram":4500}]}"#
                } else if req.starts_with("POST /api/show") && req.contains("qwen3:8b") {
                    r#"{"capabilities":["completion","tools","thinking"],"model_info":{"general.architecture":"qwen3","qwen3.context_length":40960}}"#
                } else if req.starts_with("POST /api/show") {
                    r#"{"model_info":{}}"#
                } else {
                    "{}"
                };
                let _ = stream.write_all(
                    format!("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{body}")
                        .as_bytes(),
                );
            }
        });
        port
    }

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

    #[test]
    fn reads_models_capabilities_and_fit() {
        let port = serve();
        let (c, _h, _) = ctx(FakeRunner::new()
            .with_programs(&["ollama", "nvidia-smi"])
            .on(
                &["nvidia-smi"],
                Ok(Output::ok("NVIDIA GeForce RTX 4060, 8188, 7000\n")),
            ));
        let snap = snapshot_on(&c, port).unwrap();
        assert_eq!(snap.state, "ready");
        assert_eq!(snap.version.as_deref(), Some("0.9.0"));
        assert_eq!(snap.hardware.gpus.len(), 1);
        let q = snap.models.iter().find(|m| m.name == "qwen3:8b").unwrap();
        assert_eq!(q.capabilities, ["completion", "tools", "thinking"]);
        assert_eq!(q.context_length, Some(40960));
        assert_eq!(q.quantization, "Q4_K_M");
        assert!(q.loaded && q.loaded_gpu_percent == Some(75));
        assert_eq!(q.fit.label, "Fits in GPU");
        let small = snap
            .models
            .iter()
            .find(|m| m.name == "llama3.2:1b")
            .unwrap();
        assert!(!small.capabilities_known);
        assert!(!snap.suggestions.iter().any(|s| s.name == "qwen3:8b"));
        assert!(snap.suggestions.iter().any(|s| s.best));
    }

    #[test]
    fn memory_held_by_loaded_models_counts_as_available() {
        let hw = Hardware {
            gpus: vec![],
            ram_total_mb: 7843,
            ram_available_mb: 1000,
            swap_free_mb: 0,
            cpu_threads: 8,
            disk_free_mb: None,
        };
        let mib = 1024_u64 * 1024;
        let ps = json!({"models": [{"name": "gemma3:4b", "size": 3000 * mib, "size_vram": 0}]});
        // Loading gemma3:4b used up the free memory; that must not make it look unusable.
        assert_eq!(models::fit(3100, &hw).level, models::FitLevel::LowMemory);
        let usable = hardware_for_loading(&hw, Some(&ps));
        assert_eq!(usable.ram_available_mb, 4000);
        assert_eq!(models::fit(3100, &usable).level, models::FitLevel::Cpu);
        // Parts in GPU memory do not free system memory, and the total is the ceiling.
        let split = json!({"models": [{"size": 3000 * mib, "size_vram": 2000 * mib}]});
        assert_eq!(
            hardware_for_loading(&hw, Some(&split)).ram_available_mb,
            2000
        );
        let huge = json!({"models": [{"size": 90_000 * mib}]});
        assert_eq!(
            hardware_for_loading(&hw, Some(&huge)).ram_available_mb,
            7843
        );
        assert_eq!(hardware_for_loading(&hw, None), hw);
    }

    #[test]
    fn reports_when_ollama_is_missing_or_stopped() {
        let (c, _h, _) = ctx(FakeRunner::new());
        assert_eq!(snapshot_on(&c, 1).unwrap().state, "notInstalled");
        let (c, _h, _) = ctx(FakeRunner::new().with_programs(&["ollama"]));
        let snap = snapshot_on(&c, 1).unwrap();
        assert_eq!(snap.state, "notRunning");
        assert!(!snap.suggestions.is_empty());
    }

    #[test]
    fn install_notes_follow_the_hardware_and_install_opens_a_terminal() {
        use crate::adapters::hardware::Gpu;
        let nvidia_card =
            "01:00.0 VGA compatible controller: NVIDIA Corporation AD107 [GeForce RTX 4060]\n";
        let (c, _h, _) = ctx(FakeRunner::new().on(&["lspci"], Ok(Output::ok(nvidia_card))));
        let none = Hardware {
            gpus: vec![],
            ram_total_mb: 8000,
            ram_available_mb: 6000,
            swap_free_mb: 0,
            cpu_threads: 8,
            disk_free_mb: Some(90000),
        };
        assert!(
            install_notes(&c, &none)
                .iter()
                .any(|n| n.contains("driver is not working"))
        );
        let working = Hardware {
            gpus: vec![Gpu {
                name: "RTX".into(),
                vendor: "NVIDIA",
                vram_total_mb: 8188,
                vram_free_mb: Some(8000),
            }],
            ..none.clone()
        };
        assert!(
            install_notes(&c, &working)
                .iter()
                .any(|n| n.contains("CUDA"))
        );
        let amd = Hardware {
            gpus: vec![Gpu {
                name: "RX".into(),
                vendor: "AMD",
                vram_total_mb: 8192,
                vram_free_mb: None,
            }],
            ..none.clone()
        };
        let (c2, _h2, _) = ctx(FakeRunner::new());
        assert!(install_notes(&c2, &amd).iter().any(|n| n.contains("ROCm")));
        assert!(install_notes(&c2, &none).iter().any(|n| n.contains("CPU")));

        // Already installed: refuse. Missing curl: say so.
        let (installed, _h3, _) = ctx(FakeRunner::new().with_programs(&["ollama", "curl"]));
        assert!(install_ollama(&installed).is_err());
        let (ok, _h5, fake) = ctx(FakeRunner::new()
            .with_programs(&["curl", "gnome-terminal"])
            .on_match(|_| true, Ok(Output::ok(""))));
        install_ollama(&ok).unwrap();
        assert!(
            fake.calls()
                .iter()
                .any(|c| c.argv().join(" ").contains("https://ollama.com/install.sh"))
        );
        let (no_curl, _h4, _) = ctx(FakeRunner::new().with_programs(&["gnome-terminal"]));
        assert!(install_ollama(&no_curl).is_err());
    }

    #[test]
    fn pull_and_remove_validate_and_run_ollama() {
        let port = serve();
        let (c, _h, fake) = ctx(FakeRunner::new()
            .with_programs(&["ollama"])
            .on(&["ollama"], Ok(Output::ok("ok\n"))));
        assert!(pull(&c, "x; rm -rf /").is_err());
        let id = pull(&c, "qwen3:4b").unwrap();
        assert_eq!(c.tasks.wait(id).unwrap().status, TaskStatus::Succeeded);
        assert!(remove_on(&c, "never-installed:1b", port).is_err());
        let id = remove_on(&c, "llama3.2:1b", port).unwrap();
        assert_eq!(c.tasks.wait(id).unwrap().status, TaskStatus::Succeeded);
        let calls: Vec<Vec<String>> = fake
            .calls()
            .iter()
            .map(|c| c.argv())
            .filter(|a| a.first().is_some_and(|p| p.ends_with("ollama")))
            .collect();
        assert!(
            calls
                .iter()
                .any(|a| a.contains(&"pull".to_string()) && a.contains(&"qwen3:4b".to_string()))
        );
        assert!(
            calls
                .iter()
                .any(|a| a.contains(&"rm".to_string()) && a.contains(&"llama3.2:1b".to_string()))
        );
    }
}
