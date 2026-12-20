//! The single gateway to external programs (ADR-0004).
//!
//! * argv only — there is no API that accepts a shell string;
//! * explicit environment allow-list plus per-command variables;
//! * mandatory timeout for probes, cooperative cancellation for tasks;
//! * privileged commands are expressed as [`Privilege::Admin`] and run through `pkexec`;
//! * the loggable rendering of a command masks arguments marked secret.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::cancel::CancelToken;
use crate::error::{CoreError, CoreResult, ErrorCode};

/// Variables passed through from DevPilot's own environment. Everything else is dropped.
const ENV_ALLOW: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TERM",
    "LANG",
    "LANGUAGE",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    "DBUS_SESSION_BUS_ADDRESS",
    "SSH_AUTH_SOCK",
    "SSH_AGENT_PID",
    "NVM_DIR",
    "CLAUDE_MEM_DATA_DIR",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Privilege {
    #[default]
    User,
    /// Run through `pkexec` (polkit authentication dialog).
    Admin,
}

#[derive(Debug, Clone, Default)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    secret_args: Vec<usize>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
    pub stdin: Option<String>,
    pub timeout: Option<Duration>,
    pub privilege: Privilege,
}

impl CommandSpec {
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            ..Default::default()
        }
    }
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }
    /// An argument that must never appear in logs or task output.
    pub fn secret_arg(mut self, arg: impl Into<String>) -> Self {
        self.secret_args.push(self.args.len());
        self.args.push(arg.into());
        self
    }
    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }
    /// Stable, English, UTF-8 output for parsers (apt, systemctl, … are localised otherwise).
    pub fn c_locale(self) -> Self {
        self.env("LC_ALL", "C.UTF-8").env("LANG", "C.UTF-8")
    }
    pub fn cwd(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cwd = Some(dir.into());
        self
    }
    /// Data sent on standard input (used for passwords — never put them in argv).
    pub fn stdin(mut self, data: impl Into<String>) -> Self {
        self.stdin = Some(data.into());
        self
    }
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
    pub fn timeout_secs(self, secs: u64) -> Self {
        self.timeout(Duration::from_secs(secs))
    }
    pub fn admin(mut self) -> Self {
        self.privilege = Privilege::Admin;
        self
    }

    /// The argv actually executed (with `pkexec` prepended for admin commands).
    pub fn argv(&self) -> Vec<String> {
        let mut argv = Vec::with_capacity(self.args.len() + 2);
        if self.privilege == Privilege::Admin {
            argv.push("pkexec".to_string());
        }
        argv.push(self.program.clone());
        argv.extend(self.args.iter().cloned());
        argv
    }

    /// Shell-quoted rendering safe to show to users and write to logs.
    pub fn display(&self) -> String {
        let mut parts = Vec::new();
        if self.privilege == Privilege::Admin {
            parts.push("pkexec".to_string());
        }
        parts.push(shell_quote(&self.program));
        for (index, arg) in self.args.iter().enumerate() {
            if self.secret_args.contains(&index) {
                parts.push("'••••••'".to_string());
            } else {
                parts.push(shell_quote(arg));
            }
        }
        parts.join(" ")
    }
}

/// POSIX shell quoting for display purposes.
pub fn shell_quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./_-".contains(c))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\"'\"'"))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    /// Exit code; `None` when terminated by a signal.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn ok(stdout: impl Into<String>) -> Self {
        Self {
            code: Some(0),
            stdout: stdout.into(),
            stderr: String::new(),
        }
    }
    pub fn fail(code: i32, stderr: impl Into<String>) -> Self {
        Self {
            code: Some(code),
            stdout: String::new(),
            stderr: stderr.into(),
        }
    }
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
    pub fn combined(&self) -> String {
        match (self.stdout.trim().is_empty(), self.stderr.trim().is_empty()) {
            (false, false) => format!("{}\n{}", self.stdout.trim_end(), self.stderr.trim_end()),
            (false, true) => self.stdout.clone(),
            _ => self.stderr.clone(),
        }
    }
    /// Converts a non-zero exit into a structured error carrying the tool output.
    pub fn check(self, what: &str) -> CoreResult<Output> {
        if self.success() {
            Ok(self)
        } else {
            let code = self.code.map_or("signal".to_string(), |c| c.to_string());
            Err(CoreError::new(
                ErrorCode::ExternalTool,
                format!("{what} failed (exit {code})."),
            )
            .with_detail(self.combined()))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

pub type LineSink<'a> = &'a mut dyn FnMut(Stream, &str);

pub trait Runner: Send + Sync {
    /// Run to completion and capture output.
    fn run(&self, spec: &CommandSpec) -> CoreResult<Output> {
        self.stream(spec, &CancelToken::new(), &mut |_, _| {})
    }
    /// Run, delivering each output line to `on_line` as it arrives; honours `cancel`.
    fn stream(
        &self,
        spec: &CommandSpec,
        cancel: &CancelToken,
        on_line: LineSink<'_>,
    ) -> CoreResult<Output>;
    /// Locate an executable on DevPilot's search path.
    fn which(&self, program: &str) -> Option<PathBuf>;
    /// Start a program that outlives the call (terminal windows).
    fn spawn_detached(&self, spec: &CommandSpec) -> CoreResult<()> {
        self.run(spec).map(|_| ())
    }
}

/// Real implementation backed by `std::process`.
#[derive(Debug, Clone)]
pub struct SystemRunner {
    extra_path: Vec<PathBuf>,
}

impl SystemRunner {
    /// `extra_path` is searched before `$PATH` (user-level installers put binaries in
    /// `~/.local/bin`, `~/.opencode/bin`, … which GUI sessions often lack).
    pub fn new(extra_path: Vec<PathBuf>) -> Self {
        Self { extra_path }
    }

    fn search_path(&self) -> Vec<PathBuf> {
        let mut dirs = self.extra_path.clone();
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        dirs
    }

    fn path_value(&self) -> OsString {
        std::env::join_paths(self.search_path()).unwrap_or_default()
    }

    fn build(&self, spec: &CommandSpec) -> CoreResult<Command> {
        let argv = spec.argv();
        let program = if argv[0].contains('/') {
            PathBuf::from(&argv[0])
        } else {
            self.which(&argv[0]).ok_or_else(|| {
                CoreError::not_found(format!("`{}` is not installed or not on PATH.", argv[0]))
                    .with_hint(if argv[0] == "pkexec" {
                        "Install policykit-1 to allow administrator actions."
                    } else {
                        "Install it, then refresh."
                    })
            })?
        };
        let mut command = Command::new(program);
        command.args(&argv[1..]);
        command.env_clear();
        for key in ENV_ALLOW {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        command.env("PATH", self.path_value());
        for (key, value) in &spec.env {
            command.env(key, value);
        }
        if let Some(dir) = &spec.cwd {
            command.current_dir(dir);
        }
        command
            .stdin(if spec.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Own process group so cancellation can terminate the whole tree.
            .process_group(0);
        Ok(command)
    }
}

fn pump<R: Read + Send + 'static>(
    reader: R,
    stream: Stream,
    tx: mpsc::Sender<(Stream, String)>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx
                        .send((stream, String::from_utf8_lossy(&buf).into_owned()))
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    })
}

fn signal_group(pid: u32, signal: i32) {
    // SAFETY: plain syscall; a negative pid addresses the process group we created.
    unsafe {
        libc::kill(-(pid as i32), signal);
    }
}

impl Runner for SystemRunner {
    fn spawn_detached(&self, spec: &CommandSpec) -> CoreResult<()> {
        let mut command = self.build(spec)?;
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = command.spawn()?;
        // Reap in the background so closed terminals do not stay as zombies.
        thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }

    fn stream(
        &self,
        spec: &CommandSpec,
        cancel: &CancelToken,
        on_line: LineSink<'_>,
    ) -> CoreResult<Output> {
        let mut child = self.build(spec)?.spawn().map_err(|err| {
            CoreError::from(err).with_hint(format!("Could not start `{}`.", spec.program))
        })?;
        let pid = child.id();
        if let (Some(data), Some(mut stdin)) = (spec.stdin.clone(), child.stdin.take()) {
            thread::spawn(move || {
                let _ = stdin.write_all(data.as_bytes());
            });
        }
        let (tx, rx) = mpsc::channel();
        let readers = [
            pump(
                child.stdout.take().expect("piped stdout"),
                Stream::Stdout,
                tx.clone(),
            ),
            pump(
                child.stderr.take().expect("piped stderr"),
                Stream::Stderr,
                tx,
            ),
        ];
        let deadline = spec.timeout.map(|t| Instant::now() + t);
        let (mut stdout, mut stderr) = (String::new(), String::new());
        let mut drain = |stream: Stream, line: String, on_line: &mut dyn FnMut(Stream, &str)| {
            on_line(stream, line.trim_end_matches(['\n', '\r']));
            match stream {
                Stream::Stdout => stdout.push_str(&line),
                Stream::Stderr => stderr.push_str(&line),
            }
        };
        let mut stop_reason: Option<ErrorCode> = None;
        let status = loop {
            loop {
                match rx.recv_timeout(Duration::from_millis(15)) {
                    Ok((stream, line)) => {
                        drain(stream, line, on_line);
                        if cancel.is_cancelled() || deadline.is_some_and(|d| Instant::now() >= d) {
                            break;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    // Pipes closed but the process may still be running: poll gently.
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        thread::sleep(Duration::from_millis(15));
                        break;
                    }
                }
            }
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if stop_reason.is_none() {
                if cancel.is_cancelled() {
                    stop_reason = Some(ErrorCode::Cancelled);
                } else if deadline.is_some_and(|d| Instant::now() >= d) {
                    stop_reason = Some(ErrorCode::Timeout);
                }
                if stop_reason.is_some() {
                    signal_group(pid, libc::SIGTERM);
                    let grace = Instant::now() + Duration::from_secs(3);
                    while Instant::now() < grace && child.try_wait()?.is_none() {
                        thread::sleep(Duration::from_millis(25));
                    }
                    if child.try_wait()?.is_none() {
                        signal_group(pid, libc::SIGKILL);
                        let _ = child.kill();
                    }
                }
            }
        };
        for reader in readers {
            let _ = reader.join();
        }
        while let Ok((stream, line)) = rx.try_recv() {
            drain(stream, line, on_line);
        }
        let output = Output {
            code: status.code(),
            stdout,
            stderr,
        };
        match stop_reason {
            Some(ErrorCode::Cancelled) => {
                Err(CoreError::cancelled().with_detail(output.combined()))
            }
            Some(code) => Err(CoreError::new(
                code,
                format!("`{}` did not finish in time.", spec.program),
            )
            .with_hint("Check that the tool is not waiting for input, then retry.")
            .with_detail(output.combined())),
            None => Ok(output),
        }
    }

    fn which(&self, program: &str) -> Option<PathBuf> {
        if program.contains('/') {
            let path = PathBuf::from(program);
            return is_executable(&path).then_some(path);
        }
        self.search_path()
            .into_iter()
            .map(|dir| dir.join(program))
            .find(|p| is_executable(p))
    }
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

type Matcher = Box<dyn Fn(&CommandSpec) -> bool + Send + Sync>;

/// Scriptable [`Runner`] for tests: rules are matched in order, every call is recorded.
#[derive(Default)]
pub struct FakeRunner {
    rules: Mutex<Vec<(Matcher, CoreResult<Output>)>>,
    available: Mutex<Vec<String>>,
    calls: Arc<Mutex<VecDeque<CommandSpec>>>,
}

impl FakeRunner {
    pub fn new() -> Self {
        Self::default()
    }
    /// Respond to commands whose argv (including `pkexec` for admin commands) starts with `prefix`.
    pub fn on(self, prefix: &[&str], result: CoreResult<Output>) -> Self {
        let prefix: Vec<String> = prefix.iter().map(|s| s.to_string()).collect();
        self.on_match(move |spec| spec.argv().starts_with(&prefix), result)
    }
    pub fn on_match(
        self,
        matcher: impl Fn(&CommandSpec) -> bool + Send + Sync + 'static,
        result: CoreResult<Output>,
    ) -> Self {
        self.rules.lock().unwrap().push((Box::new(matcher), result));
        self
    }
    /// Declare programs that `which` should find (as `/usr/bin/<name>`).
    pub fn with_programs(self, programs: &[&str]) -> Self {
        self.available
            .lock()
            .unwrap()
            .extend(programs.iter().map(|s| s.to_string()));
        self
    }
    pub fn calls(&self) -> Vec<CommandSpec> {
        self.calls.lock().unwrap().iter().cloned().collect()
    }
}

impl Runner for FakeRunner {
    fn stream(
        &self,
        spec: &CommandSpec,
        cancel: &CancelToken,
        on_line: LineSink<'_>,
    ) -> CoreResult<Output> {
        self.calls.lock().unwrap().push_back(spec.clone());
        if cancel.is_cancelled() {
            return Err(CoreError::cancelled());
        }
        let rules = self.rules.lock().unwrap();
        let result = rules
            .iter()
            .find(|(matcher, _)| matcher(spec))
            .map(|(_, result)| result.clone())
            .unwrap_or_else(|| {
                Err(CoreError::not_found(format!(
                    "FakeRunner: no rule for `{}`",
                    spec.display()
                )))
            });
        if let Ok(output) = &result {
            for line in output.stdout.lines() {
                on_line(Stream::Stdout, line);
            }
            for line in output.stderr.lines() {
                on_line(Stream::Stderr, line);
            }
        }
        result
    }

    fn which(&self, program: &str) -> Option<PathBuf> {
        self.available
            .lock()
            .unwrap()
            .iter()
            .any(|p| p == program)
            .then(|| PathBuf::from(format!("/usr/bin/{program}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runner() -> SystemRunner {
        SystemRunner::new(vec![])
    }

    #[test]
    fn display_masks_secret_arguments_and_quotes() {
        let spec = CommandSpec::new("mysql")
            .arg("-u")
            .arg("root user")
            .secret_arg("hunter2")
            .admin();
        assert_eq!(spec.display(), "pkexec mysql -u 'root user' '••••••'");
        assert_eq!(spec.argv()[0], "pkexec");
        assert!(spec.argv().contains(&"hunter2".to_string()));
    }

    #[test]
    fn arguments_are_never_interpreted_by_a_shell() {
        let out = runner()
            .run(&CommandSpec::new("printf").args(["%s", "$(echo pwned); `id`"]))
            .unwrap();
        assert_eq!(out.stdout, "$(echo pwned); `id`");
    }

    #[test]
    fn captures_exit_code_stdout_and_stderr() {
        let out = runner()
            .run(&CommandSpec::new("sh").args(["-c", "echo out; echo err >&2; exit 3"]))
            .unwrap();
        assert_eq!(out.code, Some(3));
        assert_eq!(out.stdout, "out\n");
        assert_eq!(out.stderr, "err\n");
        assert_eq!(out.check("demo").unwrap_err().code, ErrorCode::ExternalTool);
    }

    #[test]
    fn stdin_is_delivered() {
        let out = runner()
            .run(&CommandSpec::new("cat").stdin("secret-on-stdin"))
            .unwrap();
        assert_eq!(out.stdout, "secret-on-stdin");
    }

    #[test]
    fn environment_is_filtered_to_the_allow_list() {
        // SAFETY: test-only; no other thread in this test reads this variable.
        unsafe { std::env::set_var("DEVPILOT_TEST_LEAK", "should-not-pass") };
        let out = runner()
            .run(&CommandSpec::new("env").env("EXPLICIT", "yes"))
            .unwrap();
        assert!(!out.stdout.contains("DEVPILOT_TEST_LEAK"));
        assert!(out.stdout.contains("EXPLICIT=yes"));
    }

    #[test]
    fn timeout_kills_the_process_group() {
        let started = Instant::now();
        let err = runner()
            .run(
                &CommandSpec::new("sh")
                    .args(["-c", "sleep 30 & sleep 30"])
                    .timeout(Duration::from_millis(200)),
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Timeout);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn cancellation_stops_a_streaming_command_and_keeps_partial_output() {
        let cancel = CancelToken::new();
        let mut lines = Vec::new();
        let canceller = cancel.clone();
        let err = runner()
            .stream(
                &CommandSpec::new("sh").args(["-c", "echo first; sleep 30; echo never"]),
                &cancel,
                &mut |_, line| {
                    lines.push(line.to_string());
                    canceller.cancel();
                },
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Cancelled);
        assert_eq!(lines, vec!["first"]);
    }

    #[test]
    fn missing_program_is_a_not_found_error_with_hint() {
        let err = runner()
            .run(&CommandSpec::new("definitely-not-a-devpilot-tool"))
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
        assert!(err.hint.is_some());
    }

    #[test]
    fn fake_runner_matches_prefixes_and_records_calls() {
        let fake = FakeRunner::new().on(&["pkexec", "systemctl", "start"], Ok(Output::ok("")));
        assert!(
            fake.run(
                &CommandSpec::new("systemctl")
                    .args(["start", "mysql"])
                    .admin()
            )
            .is_ok()
        );
        assert!(
            fake.run(&CommandSpec::new("systemctl").args(["start", "mysql"]))
                .is_err()
        );
        assert_eq!(fake.calls().len(), 2);
    }
}
