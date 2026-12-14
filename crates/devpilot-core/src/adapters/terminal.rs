//! Opening commands in a visible terminal emulator — one list, used everywhere
//! (replaces three divergent copies in the legacy app).

use std::path::Path;

use crate::error::{CoreError, CoreResult};
use crate::process::{CommandSpec, Runner, shell_quote};

pub const TERMINALS: &[&str] = &[
    "x-terminal-emulator",
    "gnome-terminal",
    "mate-terminal",
    "xfce4-terminal",
    "konsole",
    "kitty",
    "alacritty",
    "wezterm",
];

/// Build the argv that runs `script` (a POSIX shell snippet built only from quoted
/// values) in `terminal`, keeping the window open until a key is pressed.
pub fn command_for(terminal: &str, path: &str, script: &str) -> CommandSpec {
    let wrapped = format!(
        "{script}; rc=$?; printf '\\n\\nFinished (exit code %s). ' \"$rc\"; read -r -n 1 -s -p 'Press any key to close…'"
    );
    let spec = CommandSpec::new(path);
    match terminal {
        "gnome-terminal" | "mate-terminal" => spec.args(["--", "bash", "-lc", &wrapped]),
        "xfce4-terminal" => spec
            .arg("--command")
            .arg(format!("bash -lc {}", shell_quote(&wrapped))),
        "kitty" => spec.args(["bash", "-lc", &wrapped]),
        "wezterm" => spec.args(["start", "--", "bash", "-lc", &wrapped]),
        _ => spec.args(["-e", "bash", "-lc", &wrapped]),
    }
}

/// Script that changes into `dir` and runs `argv`, every part shell-quoted.
pub fn script_in_dir(dir: &Path, argv: &[&str]) -> String {
    let cmd = argv
        .iter()
        .map(|a| shell_quote(a))
        .collect::<Vec<_>>()
        .join(" ");
    format!("cd -- {} && {cmd}", shell_quote(&dir.to_string_lossy()))
}

pub fn find(runner: &dyn Runner) -> CoreResult<(String, String)> {
    TERMINALS
        .iter()
        .find_map(|t| {
            runner
                .which(t)
                .map(|p| (t.to_string(), p.to_string_lossy().into_owned()))
        })
        .ok_or_else(|| {
            CoreError::not_found("No supported terminal emulator was found.")
                .with_hint(format!("Install one of: {}.", TERMINALS.join(", ")))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_quotes_directory_and_arguments() {
        let s = script_in_dir(Path::new("/home/u/my project; rm -rf ~"), &["claude"]);
        assert_eq!(s, "cd -- '/home/u/my project; rm -rf ~' && claude");
    }

    #[test]
    fn terminal_argv_shapes() {
        assert_eq!(
            command_for("gnome-terminal", "/usr/bin/gnome-terminal", "true").args[..3],
            ["--", "bash", "-lc"]
        );
        assert_eq!(
            command_for("konsole", "/usr/bin/konsole", "true").args[0],
            "-e"
        );
        assert!(
            command_for("xfce4-terminal", "/usr/bin/xfce4-terminal", "true").args[1]
                .starts_with("bash -lc '")
        );
    }
}
