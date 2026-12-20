//! Read-only diagnostics: print a section snapshot as JSON with its timing.
//! Usage: cargo run -p devpilot-core --example snapshot -- <overview|environment|databases|agents|toolkit|git|ssh-diagnostics|projects|backups>

use std::sync::Arc;
use std::time::Instant;

use devpilot_core::paths::AppPaths;
use devpilot_core::process::SystemRunner;
use devpilot_core::tasks::{NullSink, TaskManager};
use devpilot_core::usecases::{self, Ctx};

fn main() {
    let section = std::env::args().nth(1).unwrap_or_else(|| "overview".into());
    let paths = AppPaths::from_env().expect("HOME is not set");
    let ctx = Ctx {
        runner: Arc::new(SystemRunner::new(paths.extra_bin_dirs())),
        paths,
        tasks: TaskManager::new(Arc::new(NullSink)),
    };
    let started = Instant::now();
    let value = match section.as_str() {
        "overview" => serde_json::to_value(usecases::overview::snapshot(&ctx)),
        "environment" => serde_json::to_value(usecases::environment::snapshot(&ctx)),
        "databases" => serde_json::to_value(usecases::databases::snapshot(&ctx)),
        "agents" => serde_json::to_value(usecases::agents::snapshot(&ctx)),
        "toolkit" => serde_json::to_value(usecases::toolkit::snapshot(&ctx)),
        "git" => serde_json::to_value(usecases::git::snapshot(&ctx)),
        "ssh-diagnostics" => serde_json::to_value(usecases::git::ssh_diagnostics(&ctx)),
        "projects" => serde_json::to_value(usecases::projects::snapshot(&ctx)),
        "backups" => serde_json::to_value(usecases::backups::list(&ctx)),
        other => {
            eprintln!("unknown section {other}");
            std::process::exit(2);
        }
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&value.expect("serialize")).unwrap()
    );
    eprintln!(
        "{section}: {:.0} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
}
