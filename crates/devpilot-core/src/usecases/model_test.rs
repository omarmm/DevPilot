//! Try an installed model: a short chat, a tool-calling check or a vision check.
//! Everything goes to the local Ollama on 127.0.0.1 and nothing is stored.

use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

use super::{
    Ctx,
    models::{hardware_for_loading, models_dir},
};
use crate::adapters::hardware;
use crate::adapters::local_http::{self, Failure};
use crate::domain::models::{self, Fit, FitLevel, Rating};
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::tasks::TaskId;

const PORT: u16 = 11434;
/// A 16x16 solid red PNG, used to check that a vision model really reads images.
const RED_PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAF0lEQVR4nGP4z8BAEiJN9aiGUQ1DSgMAkPn/Afnh+ngAAAAASUVORK5CYII=";
pub const DEFAULT_PROMPT: &str = "Write a Python function that reverses a string, in one line.";
const MAX_PROMPT: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Chat,
    Tools,
    Vision,
}

impl Kind {
    pub fn parse(text: &str) -> CoreResult<Self> {
        match text {
            "chat" => Ok(Self::Chat),
            "tools" => Ok(Self::Tools),
            "vision" => Ok(Self::Vision),
            _ => Err(CoreError::invalid("Unknown test.")),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub kind: &'static str,
    pub model: String,
    /// The check passed (chat: got an answer; tools: the tool was called; vision: it saw red).
    pub passed: bool,
    pub verdict: String,
    pub reply: String,
    pub tokens_per_second: Option<f64>,
    pub load_seconds: Option<f64>,
    pub prompt_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub gpu_percent: Option<u8>,
    /// How the measured speed feels; absent when too few tokens were produced to tell.
    pub rating: Option<Rating>,
    /// Differences between the memory estimate and what was measured.
    pub notes: Vec<String>,
}

/// The latest chat test of a model, kept so models can be compared on this computer.
#[derive(Debug, Clone, Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LastTest {
    pub tokens_per_second: f64,
    pub rating_level: String,
    pub rating_label: String,
    pub at_unix: u64,
}

const LAST_FILE: &str = ".config/devpilot/model-tests.json";

pub(crate) fn load_last(
    paths: &crate::paths::AppPaths,
) -> std::collections::BTreeMap<String, LastTest> {
    std::fs::read_to_string(paths.home().join(LAST_FILE))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_last(paths: &crate::paths::AppPaths, model: &str, entry: LastTest) {
    let mut all = load_last(paths);
    all.insert(model.to_string(), entry);
    let file = paths.home().join(LAST_FILE);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Best effort: losing a remembered speed is harmless.
    if let Ok(text) = serde_json::to_string_pretty(&all) {
        let _ = std::fs::write(file, text);
    }
}

fn capabilities(port: u16, name: &str) -> CoreResult<Vec<String>> {
    let (status, body) = local_http::post_json(
        port,
        "/api/show",
        &json!({ "model": name }).to_string(),
        Duration::from_secs(5),
    )
    .ok_or_else(|| CoreError::not_found("Ollama is not running."))?;
    if status != 200 {
        return Err(CoreError::not_found("That model is not installed."));
    }
    let info: Value = serde_json::from_str(&body)
        .map_err(|_| CoreError::invalid("Ollama sent an unreadable answer."))?;
    Ok(info["capabilities"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|c| c.as_str().map(String::from))
        .collect())
}

/// A generous limit: loading a large model on a CPU takes minutes.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(600);

fn get_json(port: u16, path: &str) -> Option<Value> {
    let (status, body) = local_http::get(port, path, Duration::from_secs(3))?;
    (status == 200)
        .then(|| serde_json::from_str(&body).ok())
        .flatten()
}

fn out_of_memory(fit: Option<&Fit>) -> CoreError {
    let advice = "Close other programs and try again, or use a smaller model.".to_string();
    CoreError::new(
        ErrorCode::ExternalTool,
        "Ollama stopped while loading this model, probably because memory ran out.",
    )
    .with_hint(match fit {
        Some(f) if f.level == FitLevel::LowMemory => {
            format!("{} Or use a smaller model.", f.detail)
        }
        _ => advice,
    })
}

/// Turn "no answer" into its likely cause. `fit` is the estimate made just before the request.
fn no_answer(failure: Failure, fit: Option<&Fit>) -> CoreError {
    match failure {
        Failure::Unreachable => CoreError::not_found("Ollama is not running."),
        Failure::TimedOut => CoreError::new(
            ErrorCode::Timeout,
            format!(
                "Ollama did not answer within {} minutes.",
                ANSWER_TIMEOUT.as_secs() / 60
            ),
        ),
        Failure::Closed
            if fit.is_some_and(|f| matches!(f.level, FitLevel::LowMemory | FitLevel::TooLarge)) =>
        {
            out_of_memory(fit)
        }
        Failure::Closed => CoreError::new(
            ErrorCode::ExternalTool,
            "Ollama stopped before the model answered. It may have crashed or run out of memory.",
        )
        .with_hint("See why with: journalctl -u ollama -n 50"),
    }
}

/// An error Ollama reported itself. Its runner being killed almost always means memory.
fn refused(why: &str, fit: Option<&Fit>) -> CoreError {
    let lower = why.to_lowercase();
    if lower.contains("signal: killed") || lower.contains("out of memory") {
        let mut err = out_of_memory(fit);
        err.detail = Some(why.to_string());
        return err;
    }
    CoreError::new(ErrorCode::ExternalTool, why.to_string())
}

fn request_for(kind: Kind, name: &str, prompt: &str, caps: &[String]) -> Value {
    let mut body = match kind {
        Kind::Chat => json!({ "messages": [{ "role": "user", "content": prompt }] }),
        Kind::Tools => json!({
            "messages": [{ "role": "user", "content": "What is the weather in Cairo right now? Use the tool." }],
            "tools": [{ "type": "function", "function": {
                "name": "get_weather",
                "description": "Get the current weather for a city",
                "parameters": { "type": "object", "properties": { "city": { "type": "string" } }, "required": ["city"] }
            } }]
        }),
        Kind::Vision => {
            json!({ "messages": [{ "role": "user", "content": "What color is this image? Answer with one word.", "images": [RED_PNG_BASE64] }] })
        }
    };
    body["model"] = json!(name);
    body["stream"] = json!(false);
    // Keep the run short, and skip the long "thinking" phase for models that have one.
    body["options"] =
        json!({ "num_predict": if kind == Kind::Chat { 300 } else { 120 }, "temperature": 0.2 });
    if caps.iter().any(|c| c == "thinking") {
        body["think"] = json!(false);
    }
    body
}

pub fn run(ctx: &Ctx, name: &str, kind: &str, prompt: &str) -> CoreResult<TaskId> {
    run_on(ctx, PORT, name, kind, prompt)
}

pub(crate) fn run_on(
    ctx: &Ctx,
    port: u16,
    name: &str,
    kind: &str,
    prompt: &str,
) -> CoreResult<TaskId> {
    let kind = Kind::parse(kind)?;
    if !crate::domain::models::valid_name(name) {
        return Err(CoreError::invalid("That is not a valid model name."));
    }
    let prompt = prompt.trim();
    if kind == Kind::Chat && (prompt.is_empty() || prompt.chars().count() > MAX_PROMPT) {
        return Err(CoreError::invalid(format!(
            "Write a prompt of up to {MAX_PROMPT} characters."
        )));
    }
    let caps = capabilities(port, name)?;
    match kind {
        Kind::Tools if !caps.iter().any(|c| c == "tools") => {
            return Err(
                CoreError::conflict("This model does not support tool calling.")
                    .with_hint("Pick a model marked Tools."),
            );
        }
        Kind::Vision if !caps.iter().any(|c| c == "vision") => {
            return Err(CoreError::conflict("This model cannot read images.")
                .with_hint("Pick a model marked Vision."));
        }
        _ => {}
    }
    let (name, prompt) = (name.to_string(), prompt.to_string());
    let (runner, paths, dir) = (ctx.runner.clone(), ctx.paths.clone(), models_dir(ctx));
    ctx.tasks.spawn(format!("Test {name}"), "model-test", Some("model-test".into()), move |task| {
        task.progress(None, "Loading the model and waiting for an answer. This can take a few minutes on a CPU.");
        let body = request_for(kind, &name, &prompt, &caps);
        // Estimated before loading: afterwards the model itself has used the free memory.
        let fit = get_json(port, "/api/tags")
            .and_then(|t| t["models"].as_array()?.iter().find(|m| m["name"].as_str() == Some(name.as_str()))?["size"].as_u64())
            .map(|bytes| {
                let hw = hardware::detect(runner.as_ref(), &dir);
                models::fit(bytes / (1024 * 1024), &hardware_for_loading(&hw, get_json(port, "/api/ps").as_ref()))
            });
        let (status, text) = local_http::try_post_json(port, "/api/chat", &body.to_string(), ANSWER_TIMEOUT)
            .map_err(|failure| no_answer(failure, fit.as_ref()))?;
        let reply: Value = serde_json::from_str(&text).map_err(|_| CoreError::invalid("Ollama sent an unreadable answer."))?;
        if status != 200 {
            let why = reply["error"].as_str().unwrap_or("Ollama refused the request.");
            return Err(refused(why, fit.as_ref()));
        }
        let message = &reply["message"];
        let content = message["content"].as_str().unwrap_or_default().trim().to_string();
        let calls = message["tool_calls"].as_array().map(Vec::as_slice).unwrap_or_default();
        let secs = |key: &str| reply[key].as_u64().map(|ns| ns as f64 / 1e9);
        let tokens_per_second = match (reply["eval_count"].as_u64(), secs("eval_duration")) {
            (Some(n), Some(d)) if d > 0.0 => Some((n as f64 / d * 10.0).round() / 10.0),
            _ => None,
        };
        let (passed, verdict, shown) = match kind {
            Kind::Chat => (!content.is_empty(), if content.is_empty() { "The model returned an empty answer.".to_string() } else { "The model answered.".to_string() }, content),
            Kind::Tools => match calls.iter().find(|c| c["function"]["name"] == "get_weather") {
                Some(call) => (true, "Tool calling works: the model called get_weather.".to_string(), format!("get_weather {}", call["function"]["arguments"])),
                None => (false, "The model answered without calling the tool. It may not follow tool instructions reliably.".to_string(), content),
            },
            Kind::Vision => {
                let saw = content.to_lowercase().contains("red");
                (saw, if saw { "Vision works: the model saw the red image.".to_string() } else { "The model did not say red. Its image reading may be unreliable.".to_string() }, content)
            }
        };
        let gpu_percent = get_json(port, "/api/ps")
            .and_then(|ps| {
                ps["models"].as_array()?.iter().find(|m| m["name"].as_str() == Some(name.as_str())).and_then(|m| {
                    let (size, vram) = (m["size"].as_u64()?, m["size_vram"].as_u64()?);
                    (size > 0).then(|| ((vram * 100) / size).min(100) as u8)
                })
            });
        let notes = fit
            .map(|f| models::measured_vs_estimate(f.level, gpu_percent))
            .unwrap_or_default();
        // Fewer than 10 generated tokens is too short to judge speed.
        let rating = tokens_per_second.filter(|_| reply["eval_count"].as_u64().unwrap_or(0) >= 10).map(models::speed_rating);
        if let (Kind::Chat, Some(r), Some(tps)) = (kind, &rating, tokens_per_second) {
            let at_unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            save_last(&paths, &name, LastTest { tokens_per_second: tps, rating_level: r.level.into(), rating_label: r.label.into(), at_unix });
        }
        let result = TestResult {
            rating,
            notes,
            kind: match kind { Kind::Chat => "chat", Kind::Tools => "tools", Kind::Vision => "vision" },
            model: name.clone(),
            passed,
            verdict,
            reply: shown,
            tokens_per_second,
            load_seconds: secs("load_duration").map(|s| (s * 10.0).round() / 10.0),
            prompt_tokens: reply["prompt_eval_count"].as_u64(),
            output_tokens: reply["eval_count"].as_u64(),
            gpu_percent,
        };
        Ok(serde_json::to_value(result).unwrap_or(Value::Null))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::FakeRunner;
    use crate::tasks::{NullSink, TaskManager, TaskStatus};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    fn serve() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut req = String::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    req.push_str(&String::from_utf8_lossy(&buf[..n]));
                    let done = req.split_once("\r\n\r\n").is_some_and(|(h, b)| {
                        h.lines()
                            .find_map(|l| l.strip_prefix("Content-Length: "))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .is_none_or(|len| b.len() >= len)
                    });
                    if n == 0 || done {
                        break;
                    }
                }
                let stats = r#""load_duration":1500000000,"prompt_eval_count":20,"eval_count":40,"eval_duration":2000000000"#;
                // Like Ollama when the kernel kills it: the connection just ends.
                if req.starts_with("POST /api/chat") && req.contains("crash:") {
                    continue;
                }
                let body = if req.starts_with("GET /api/tags") {
                    r#"{"models":[{"name":"crash:huge","size":900000000000000}]}"#.to_string()
                } else if req.starts_with("POST /api/show") && req.contains("tiny") {
                    r#"{"capabilities":["completion"]}"#.to_string()
                } else if req.starts_with("POST /api/show") {
                    r#"{"capabilities":["completion","tools","vision","thinking"]}"#.to_string()
                } else if req.starts_with("POST /api/chat") && req.contains("get_weather") {
                    format!(
                        r#"{{"message":{{"content":"","tool_calls":[{{"function":{{"name":"get_weather","arguments":{{"city":"Cairo"}}}}}}]}},{stats}}}"#
                    )
                } else if req.starts_with("POST /api/chat") && req.contains("\"images\"") {
                    format!(r#"{{"message":{{"content":"Red"}},{stats}}}"#)
                } else if req.starts_with("POST /api/chat") {
                    format!(r#"{{"message":{{"content":"lambda s: s[::-1]"}},{stats}}}"#)
                } else if req.starts_with("GET /api/ps") {
                    r#"{"models":[{"name":"m:1b","size":1000,"size_vram":750}]}"#.to_string()
                } else {
                    "{}".to_string()
                };
                let _ = stream.write_all(
                    format!("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{body}")
                        .as_bytes(),
                );
            }
        });
        port
    }

    fn ctx() -> (Ctx, tempfile::TempDir) {
        let home = tempfile::tempdir().unwrap();
        (
            Ctx {
                runner: Arc::new(FakeRunner::new()),
                paths: AppPaths::new(home.path()),
                tasks: TaskManager::new(Arc::new(NullSink)),
            },
            home,
        )
    }

    fn outcome(c: &Ctx, id: TaskId) -> Value {
        let done = c.tasks.wait(id).unwrap();
        assert_eq!(done.status, TaskStatus::Succeeded, "{:?}", done.error);
        done.result.unwrap()
    }

    #[test]
    fn chat_tools_and_vision_report_what_the_model_did() {
        let port = serve();
        let (c, _h) = ctx();
        let chat = outcome(
            &c,
            run_on(&c, port, "m:1b", "chat", DEFAULT_PROMPT).unwrap(),
        );
        assert_eq!(chat["passed"], true);
        assert_eq!(chat["reply"], "lambda s: s[::-1]");
        assert_eq!(chat["tokensPerSecond"], 20.0);
        assert_eq!(chat["loadSeconds"], 1.5);
        assert_eq!(chat["gpuPercent"], 75);
        assert_eq!(chat["rating"]["level"], "comfortable");
        assert!(load_last(&c.paths)["m:1b"].tokens_per_second > 19.0);
        let tools_before = load_last(&c.paths).len();
        let tools = outcome(&c, run_on(&c, port, "m:1b", "tools", "").unwrap());
        assert_eq!(tools["passed"], true);
        assert!(tools["reply"].as_str().unwrap().contains("Cairo"));
        let vision = outcome(&c, run_on(&c, port, "m:1b", "vision", "").unwrap());
        assert_eq!(vision["passed"], true);
        // Only chat tests are remembered.
        assert_eq!(load_last(&c.paths).len(), tools_before);
    }

    #[test]
    fn a_dropped_connection_is_not_reported_as_a_timeout() {
        let port = serve();
        let (c, _h) = ctx();
        let failed = |name: &str| {
            let done = c
                .tasks
                .wait(run_on(&c, port, name, "chat", "hi").unwrap())
                .unwrap();
            assert_eq!(done.status, TaskStatus::Failed);
            done.error.unwrap()
        };
        let huge = failed("crash:huge");
        assert_eq!(huge.code, ErrorCode::ExternalTool);
        assert!(huge.message.contains("probably because memory ran out"));
        // Unknown size: say what happened without claiming a cause.
        let unknown = failed("crash:unlisted");
        assert_eq!(unknown.code, ErrorCode::ExternalTool);
        assert!(unknown.message.contains("may have crashed"));
        assert!(unknown.hint.unwrap().contains("journalctl -u ollama"));
    }

    #[test]
    fn each_failure_names_its_likely_cause() {
        let fit = |level| Fit {
            level,
            label: "",
            detail: "Needs about 5.8 GB, but only 3.3 GB is free.".into(),
            needs_mb: 5900,
        };
        let low = no_answer(Failure::Closed, Some(&fit(FitLevel::LowMemory)));
        assert!(low.message.contains("memory ran out"));
        assert!(low.hint.unwrap().contains("only 3.3 GB is free"));
        let fine = no_answer(Failure::Closed, Some(&fit(FitLevel::Cpu)));
        assert!(!fine.message.contains("probably"));
        let slow = no_answer(Failure::TimedOut, Some(&fit(FitLevel::LowMemory)));
        assert_eq!(slow.code, ErrorCode::Timeout);
        assert!(slow.message.contains("10 minutes"));
        assert_eq!(
            no_answer(Failure::Unreachable, None).message,
            "Ollama is not running."
        );
        // Ollama survived but its runner was killed.
        let killed = refused("llama runner process has terminated: signal: killed", None);
        assert!(killed.message.contains("memory ran out"));
        assert!(killed.detail.unwrap().contains("signal: killed"));
        assert_eq!(refused("model is broken", None).message, "model is broken");
    }

    #[test]
    fn refuses_unsupported_checks_and_bad_input() {
        let port = serve();
        let (c, _h) = ctx();
        assert!(run_on(&c, port, "tiny:1b", "tools", "").is_err());
        assert!(run_on(&c, port, "tiny:1b", "vision", "").is_err());
        assert!(run_on(&c, port, "m:1b", "chat", "   ").is_err());
        assert!(run_on(&c, port, "m:1b", "chat", &"x".repeat(MAX_PROMPT + 1)).is_err());
        assert!(run_on(&c, port, "m:1b", "rm -rf", "hi").is_err());
        assert!(run_on(&c, port, "bad name;", "chat", "hi").is_err());
        assert!(run_on(&c, 1, "m:1b", "chat", "hi").is_err());
    }

    #[test]
    fn request_skips_thinking_only_for_models_that_have_it() {
        let with = request_for(Kind::Chat, "m", "hi", &["thinking".to_string()]);
        assert_eq!(with["think"], false);
        assert!(
            request_for(Kind::Chat, "m", "hi", &[])
                .get("think")
                .is_none()
        );
        assert_eq!(
            request_for(Kind::Vision, "m", "", &[])["messages"][0]["images"][0],
            RED_PNG_BASE64
        );
    }
}
