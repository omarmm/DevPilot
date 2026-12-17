//! Shared plumbing for Phase 3 actions: command tasks and visible terminals.

use std::path::Path;

use serde_json::{Value, json};

use super::Ctx;
use crate::adapters::terminal;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::process::{CommandSpec, Output, Privilege, Runner};
use crate::tasks::{TaskContext, TaskId};

pub(crate) fn require(ctx: &Ctx, program: &str, hint: &str) -> CoreResult<String> {
    ctx.runner
        .which(program)
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| {
            CoreError::not_found(format!("`{program}` is not installed.")).with_hint(hint)
        })
}

/// Run one command inside a task, streaming its output to the task log.
pub(crate) fn run_logged(
    task: &TaskContext,
    runner: &dyn Runner,
    spec: &CommandSpec,
    what: &str,
) -> CoreResult<Output> {
    task.check_cancelled()?;
    task.line(&format!("$ {}", spec.display()));
    let admin = spec.privilege == Privilege::Admin || spec.program == "pkexec";
    task.progress(
        None,
        if admin {
            "Waiting for administrator authorization…".to_string()
        } else {
            format!("Running {what}…")
        },
    );
    let output = runner.stream(spec, task.cancel_token(), &mut |_, line| task.line(line))?;
    // pkexec reserves 126/127 for a dismissed or refused authorization dialog.
    if admin && matches!(output.code, Some(126) | Some(127)) {
        return Err(CoreError::new(
            ErrorCode::PermissionDenied,
            "Administrator authorization was cancelled or denied.",
        ));
    }
    output.check(what)
}

/// Spawn a task that runs a single command.
pub(crate) fn command_task(
    ctx: &Ctx,
    title: impl Into<String>,
    kind: &str,
    spec: CommandSpec,
    what: &str,
) -> CoreResult<TaskId> {
    if spec.privilege == Privilege::Admin {
        require(ctx, "pkexec", "Install the policykit-1 package.")?;
    }
    let runner = ctx.runner.clone();
    let what = what.to_string();
    // APT actions from any page share one lock.
    let resource = if spec.program == "apt-get" {
        "apt"
    } else {
        kind
    };
    ctx.tasks
        .spawn(title, kind, Some(resource.into()), move |task| {
            run_logged(task, runner.as_ref(), &spec, &what)?;
            Ok(json!(Value::Null))
        })
}

/// Run a quoted shell script in a visible terminal that stays open.
#[allow(dead_code)]
pub(crate) fn open_terminal(ctx: &Ctx, dir: &Path, script: &str) -> CoreResult<()> {
    let (name, path) = terminal::find(ctx.runner.as_ref())?;
    ctx.runner
        .spawn_detached(&terminal::command_for(&name, &path, script).cwd(dir))
}
