//! Headless mode integration tests.
//!
//! These tests verify `arf headless` + `arf ipc` end-to-end without
//! requiring a terminal (PTY/ConPTY). This makes them runnable on
//! Windows CI where ConPTY cursor::position() is problematic.
//!
//! Each test spawns `arf headless`, waits for IPC readiness by monitoring
//! stderr for the "IPC server listening on:" message, then uses
//! `arf ipc eval` / `arf ipc send` CLI commands to interact with R.

use crate::common::poll_until;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

/// Timeout for waiting for IPC server to start.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a process may take to exit after SIGTERM before it is killed.
/// R only notices the signal between evaluations, so a busy session needs the
/// fallback.
#[cfg(unix)]
const GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// How much of each output stream is reported. A stray descendant can keep
/// writing for as long as it lives.
pub(crate) const OUTPUT_LIMIT: u64 = 1024 * 1024;

/// Parse JSON from an IPC output, including stdout/stderr in the panic
/// message on failure for easier debugging.
pub(crate) fn parse_ipc_json(output: &IpcOutput) -> serde_json::Value {
    serde_json::from_str(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "failed to parse JSON: {e}\nstdout: {}\nstderr: {}",
            output.stdout, output.stderr
        )
    })
}

/// Poll `ipc history` until `predicate` returns true or timeout.
pub(crate) fn wait_for_history_until<F>(
    process: &HeadlessProcess,
    extra_args: &[&str],
    timeout: Duration,
    poll_interval: Duration,
    mut predicate: F,
) -> serde_json::Value
where
    F: FnMut(&serde_json::Value) -> bool,
{
    let start = std::time::Instant::now();
    let mut last_json = serde_json::json!({});
    let mut last_error = String::new();
    loop {
        match process.ipc_history(extra_args) {
            Ok(result) if result.success => {
                let json = parse_ipc_json(&result);
                if predicate(&json) {
                    return json;
                }
                last_json = json;
            }
            Ok(result) => {
                last_error = format!("ipc_history returned non-success: {}", result.stderr);
            }
            Err(e) => {
                last_error = format!("ipc_history command failed: {e}");
            }
        }
        if start.elapsed() > timeout {
            panic!(
                "timeout waiting for expected history state; last response: {last_json}; last error: {last_error}"
            );
        }
        std::thread::sleep(poll_interval);
    }
}

/// Run `arf ipc ...` directly and capture output.
pub(crate) fn run_ipc_command(args: &[&str]) -> std::process::Output {
    let bin_path = env!("CARGO_BIN_EXE_arf");
    Command::new(bin_path)
        .args(args)
        .output()
        .expect("run arf ipc")
}

pub(crate) fn run_ipc_command_with_env(
    args: &[&str],
    env_overrides: &[(&str, &str)],
) -> std::process::Output {
    let bin_path = env!("CARGO_BIN_EXE_arf");
    let mut cmd = Command::new(bin_path);
    cmd.args(args);
    for (key, value) in env_overrides {
        cmd.env(key, value);
    }
    cmd.output().expect("run arf ipc")
}

/// Wrapper around a headless arf process.
///
/// Spawns `arf headless` and waits for IPC readiness by monitoring
/// stderr for the "IPC server listening on:" message.
///
/// The value owns the child from the moment it is spawned: dropping it, also
/// while startup is failing, stops and reaps the process and removes the
/// socket and session file the process could not remove itself.
pub(crate) struct HeadlessProcess {
    /// Only reaped by `try_wait` and `kill`, which keep `status` up to date.
    child: Child,
    /// Set once the process has been reaped.
    status: Option<ExitStatus>,
    pub(crate) pid: u32,
    env_overrides: Vec<(String, String)>,
    /// Set once the process has written its session file.
    session: Option<OwnedSession>,
    /// Whether `session` is final.
    ready: bool,
    /// Status messages and visible eval errors.
    stderr: OutputFile,
    /// Visible eval output.
    stdout: OutputFile,
}

impl HeadlessProcess {
    /// Spawn `arf headless` and wait for IPC server to be ready.
    pub(crate) fn spawn() -> Result<Self, String> {
        Self::spawn_with_args(&[])
    }

    /// Spawn `arf headless` with additional R flags and wait for IPC readiness.
    pub(crate) fn spawn_with_args(extra_args: &[&str]) -> Result<Self, String> {
        Self::spawn_inner(extra_args, &[], None, None)
    }

    /// Spawn `arf headless` with additional environment variables.
    pub(crate) fn spawn_with_args_and_env(
        extra_args: &[&str],
        env_overrides: &[(&str, &str)],
    ) -> Result<Self, String> {
        Self::spawn_inner(extra_args, env_overrides, None, None)
    }

    /// Spawn `arf headless` with OS-string arguments.
    #[cfg(unix)]
    pub(crate) fn spawn_with_os_args(extra_args: &[&OsStr]) -> Result<Self, String> {
        Self::spawn_inner_os(extra_args, &[], None, None)
    }

    /// Spawn `arf headless` in a specific working directory.
    pub(crate) fn spawn_with_args_in_dir(
        extra_args: &[&str],
        current_dir: &Path,
    ) -> Result<Self, String> {
        Self::spawn_inner(extra_args, &[], Some(current_dir), None)
    }

    /// Spawn with a custom sessions directory (sets `ARF_IPC_SESSIONS_DIR`).
    pub(crate) fn spawn_with_sessions_dir(sessions_dir: &str) -> Result<Self, String> {
        Self::spawn_inner(&[], &[("ARF_IPC_SESSIONS_DIR", sessions_dir)], None, None)
    }

    /// Spawn with Windows creation flags (e.g., CREATE_NEW_PROCESS_GROUP).
    #[cfg(windows)]
    pub(crate) fn spawn_with_creation_flags(
        extra_args: &[&str],
        flags: u32,
    ) -> Result<Self, String> {
        Self::spawn_inner(extra_args, &[], None, Some(flags))
    }

    fn spawn_inner(
        extra_args: &[&str],
        env_overrides: &[(&str, &str)],
        current_dir: Option<&Path>,
        #[allow(unused)] creation_flags: Option<u32>,
    ) -> Result<Self, String> {
        let extra_args: Vec<&OsStr> = extra_args.iter().map(OsStr::new).collect();
        Self::spawn_inner_os(&extra_args, env_overrides, current_dir, creation_flags)
    }

    fn spawn_inner_os(
        extra_args: &[&OsStr],
        env_overrides: &[(&str, &str)],
        current_dir: Option<&Path>,
        creation_flags: Option<u32>,
    ) -> Result<Self, String> {
        Self::spawn_program(
            Path::new(env!("CARGO_BIN_EXE_arf")),
            STARTUP_TIMEOUT,
            extra_args,
            env_overrides,
            current_dir,
            creation_flags,
        )
    }

    /// Spawn `program` in place of arf, allowing `startup_timeout` for it to
    /// become ready.
    pub(crate) fn spawn_program(
        program: &Path,
        startup_timeout: Duration,
        extra_args: &[&OsStr],
        env_overrides: &[(&str, &str)],
        current_dir: Option<&Path>,
        #[allow(unused)] creation_flags: Option<u32>,
    ) -> Result<Self, String> {
        // When --quiet/--json is used, status messages are suppressed on stderr.
        // When --log-file is used, stderr is redirected to that file. In these cases, fall back to polling for readiness
        // instead of monitoring stderr for the "IPC server listening" message.
        let poll_for_readiness = extra_args.iter().any(|arg| *arg == OsStr::new("--quiet"))
            || extra_args.iter().any(|arg| *arg == OsStr::new("--json"))
            || extra_args
                .iter()
                .any(|arg| *arg == OsStr::new("--log-file"));

        let mut cmd = Command::new(program);
        cmd.arg("headless");
        cmd.env_remove("ARF_CONFIG");
        // Most tests in this module exercise headless execution rather than
        // the eval policy itself. Preserve their pre-policy behavior unless a
        // test explicitly supplies a policy option.
        let has_eval_policy = extra_args.iter().any(|arg| {
            *arg == OsStr::new("--ipc-eval-unrestricted")
                || *arg == OsStr::new("--ipc-eval-allow-function")
        });
        if !has_eval_policy {
            cmd.arg("--ipc-eval-unrestricted");
        }
        for arg in extra_args {
            cmd.arg(arg);
        }
        for (key, value) in env_overrides {
            cmd.env(key, value);
        }
        if let Some(current_dir) = current_dir {
            cmd.current_dir(current_dir);
        }

        let (stderr, stderr_writer) =
            OutputFile::create().map_err(|e| format!("Failed to create stderr file: {e}"))?;
        let (stdout, stdout_writer) =
            OutputFile::create().map_err(|e| format!("Failed to create stdout file: {e}"))?;
        cmd.stdin(Stdio::null());
        cmd.stdout(stdout_writer);
        cmd.stderr(stderr_writer);

        #[cfg(windows)]
        if let Some(flags) = creation_flags {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(flags);
        }

        #[cfg(unix)]
        ensure_shared_socket_dir();
        let child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn arf headless: {e}"))?;
        // Take ownership before anything else can fail or panic.
        let mut process = HeadlessProcess {
            pid: child.id(),
            child,
            env_overrides: env_overrides
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            status: None,
            session: None,
            ready: false,
            stderr,
            stdout,
        };

        let started = Instant::now();
        let ready = if poll_for_readiness {
            process.poll_until_ready(program, startup_timeout)
        } else {
            process.wait_for_ready_message(startup_timeout)
        };
        if let Err(reason) = ready {
            let elapsed = started.elapsed();
            // Stop first, so that the output below is complete.
            process.stop();
            return Err(format!(
                "{reason} (pid {}, after {elapsed:.1?})\nServer stdout:\n{}\nServer stderr:\n{}",
                process.pid,
                process.stdout_output(),
                process.stderr_output()
            ));
        }
        process.remember_session();
        process.ready = true;
        Ok(process)
    }

    /// Wait until the readiness message has been written to stderr.
    fn wait_for_ready_message(&mut self, timeout: Duration) -> Result<(), String> {
        let started = Instant::now();
        let mut position = 0;
        loop {
            if self
                .stderr
                .scan_for("IPC server listening on:", &mut position)
            {
                return Ok(());
            }
            self.check_not_exited()?;
            if started.elapsed() >= timeout {
                return Err("Timeout waiting for headless IPC server to start".to_string());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Wait until an actual RPC (`arf ipc eval "1"`) succeeds.
    ///
    /// Used when the readiness message is not available on stderr (suppressed
    /// in --quiet mode, or redirected in --log-file mode). This ensures R is
    /// fully initialized and `set_r_at_prompt(true)` has been called, unlike
    /// `ipc status` which only checks the session file.
    fn poll_until_ready(&mut self, program: &Path, timeout: Duration) -> Result<(), String> {
        let started = Instant::now();
        let mut last_probe_error = String::new();
        loop {
            self.check_not_exited()?;
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return Err(format!(
                    "Timeout waiting for IPC eval to succeed (polling mode); \
                     last probe error: {last_probe_error}"
                ));
            }
            match self.probe(program, remaining) {
                Ok(()) => return Ok(()),
                // A probe cut short by the deadline says less than its predecessor.
                Err(error) if last_probe_error.is_empty() || started.elapsed() < timeout => {
                    last_probe_error = error;
                }
                Err(_) => {}
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Run one readiness RPC, killing the client if it exceeds `timeout`.
    fn probe(&self, program: &Path, timeout: Duration) -> Result<(), String> {
        let mut command = Command::new(program);
        command.args([
            "ipc",
            "eval",
            "1",
            "--pid",
            &self.pid.to_string(),
            "--timeout",
            "500",
        ]);
        for (key, value) in &self.env_overrides {
            command.env(key, value);
        }
        // Not a pipe: a descendant of the client could keep it open.
        let (stderr, stderr_writer) = OutputFile::create().map_err(|e| e.to_string())?;
        let mut client = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr_writer)
            .spawn()
            .map_err(|e| e.to_string())?;
        let status = poll_until(timeout, Duration::from_millis(10), || {
            client.try_wait().ok().flatten()
        });
        let Some(status) = status else {
            let _ = client.kill();
            let _ = client.wait();
            return Err(format!("probe did not finish within {timeout:.1?}"));
        };
        if status.success() {
            return Ok(());
        }
        Err(format!("{status}: {}", stderr.contents()))
    }

    fn check_not_exited(&mut self) -> Result<(), String> {
        match self.try_wait() {
            Ok(Some(status)) => Err(format!("Headless process exited early with {status}")),
            _ => Ok(()),
        }
    }

    /// Stop and reap the process, then clean up whatever it left behind.
    /// Repeated calls have no effect.
    pub(crate) fn stop(&mut self) {
        if !matches!(self.try_wait(), Ok(Some(_))) {
            #[cfg(unix)]
            self.terminate_gracefully();
            self.kill();
        }
        if let Some(session) = self.session.take() {
            session.remove();
        }
    }

    /// Kill and reap the process, unless it has been reaped already.
    pub(crate) fn kill(&mut self) {
        if self.status.is_none() {
            let _ = self.child.kill();
            self.remember_session();
            self.status = self.child.wait().ok();
        }
    }

    /// Reap the process if it has exited, and return its status.
    pub(crate) fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        if self.status.is_none() {
            self.remember_session();
            self.status = self.child.try_wait()?;
        }
        Ok(self.status)
    }

    /// Let arf run its own shutdown, which removes its socket and session file.
    /// Windows has no equivalent which works without a new process group.
    #[cfg(unix)]
    fn terminate_gracefully(&mut self) {
        use nix::sys::signal::{Signal, kill};

        // The child has not been reaped, so the PID cannot have been reused.
        if kill(nix::unistd::Pid::from_raw(self.pid as i32), Signal::SIGTERM).is_ok() {
            poll_until(GRACEFUL_STOP_TIMEOUT, Duration::from_millis(10), || {
                self.try_wait().ok().flatten()
            });
        }
    }

    /// Path of the session file this process writes.
    fn session_file(&self) -> Option<PathBuf> {
        const VARIABLE: &str = "ARF_IPC_SESSIONS_DIR";
        let sessions_dir = self
            .env_overrides
            .iter()
            .rev()
            .find(|(key, _)| key == VARIABLE)
            .map(|(_, value)| value.into())
            .or_else(|| std::env::var_os(VARIABLE))
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::cache_dir().map(|dir| dir.join("arf").join("sessions")))?;
        Some(sessions_dir.join(format!("{}.json", self.pid)))
    }

    /// Identify the files to remove. Only valid until the process is reaped,
    /// because another process may get its PID afterwards.
    ///
    /// During startup, this may find the file of a dead process which had the
    /// same PID, until arf overwrites it. Once arf is ready it has written its
    /// own file and changes neither identity, so any later change is somebody
    /// else's.
    fn remember_session(&mut self) {
        if self.ready {
            return;
        }
        let session = self
            .session_file()
            .and_then(|path| OwnedSession::new(path, self.pid));
        if session.is_some() {
            self.session = session;
        }
    }

    /// Run `arf ipc eval <code> --pid <pid>` and return (stdout, stderr, success).
    pub(crate) fn ipc_eval(&self, code: &str) -> Result<IpcOutput, String> {
        let bin_path = env!("CARGO_BIN_EXE_arf");

        let mut cmd = Command::new(bin_path);
        cmd.args(["ipc", "eval", code, "--pid", &self.pid.to_string()]);
        for (key, value) in &self.env_overrides {
            cmd.env(key, value);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Failed to run arf ipc eval: {e}"))?;

        Ok(IpcOutput {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            success: output.status.success(),
            exit_code: output.status.code(),
        })
    }

    /// Run `arf ipc call <handler> --pid <pid>` with JSON arguments and timeouts.
    pub(crate) fn ipc_call(
        &self,
        handler: &str,
        args: &str,
        queue_timeout_ms: Option<u64>,
        execution_timeout_ms: Option<u64>,
    ) -> Result<IpcOutput, String> {
        let bin_path = env!("CARGO_BIN_EXE_arf");
        let mut cmd = Command::new(bin_path);
        cmd.args([
            "ipc",
            "call",
            handler,
            "--args",
            args,
            "--pid",
            &self.pid.to_string(),
        ]);
        if let Some(timeout) = queue_timeout_ms {
            cmd.args(["--queue-timeout", &timeout.to_string()]);
        }
        if let Some(timeout) = execution_timeout_ms {
            cmd.args(["--execution-timeout", &timeout.to_string()]);
        }
        for (key, value) in &self.env_overrides {
            cmd.env(key, value);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Failed to run arf ipc call: {e}"))?;

        Ok(IpcOutput {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            success: output.status.success(),
            exit_code: output.status.code(),
        })
    }

    /// Run `arf ipc eval <code> --pid <pid> --visible` and return output.
    pub(crate) fn ipc_eval_visible(&self, code: &str) -> Result<IpcOutput, String> {
        let bin_path = env!("CARGO_BIN_EXE_arf");

        let mut cmd = Command::new(bin_path);
        cmd.args([
            "ipc",
            "eval",
            code,
            "--pid",
            &self.pid.to_string(),
            "--visible",
        ]);
        for (key, value) in &self.env_overrides {
            cmd.env(key, value);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Failed to run arf ipc eval --visible: {e}"))?;

        Ok(IpcOutput {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            success: output.status.success(),
            exit_code: output.status.code(),
        })
    }

    /// Run `arf ipc eval <code> --pid <pid> --timeout <ms>` and return output.
    pub(crate) fn ipc_eval_with_timeout(
        &self,
        code: &str,
        timeout_ms: u64,
    ) -> Result<IpcOutput, String> {
        let bin_path = env!("CARGO_BIN_EXE_arf");

        let mut cmd = Command::new(bin_path);
        cmd.args([
            "ipc",
            "eval",
            code,
            "--pid",
            &self.pid.to_string(),
            "--timeout",
            &timeout_ms.to_string(),
        ]);
        for (key, value) in &self.env_overrides {
            cmd.env(key, value);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Failed to run arf ipc eval --timeout: {e}"))?;

        Ok(IpcOutput {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            success: output.status.success(),
            exit_code: output.status.code(),
        })
    }

    /// Run `arf ipc send <code> --pid <pid>` and return output.
    pub(crate) fn ipc_send(&self, code: &str) -> Result<IpcOutput, String> {
        let bin_path = env!("CARGO_BIN_EXE_arf");

        let mut cmd = Command::new(bin_path);
        cmd.args(["ipc", "send", code, "--pid", &self.pid.to_string()]);
        for (key, value) in &self.env_overrides {
            cmd.env(key, value);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Failed to run arf ipc send: {e}"))?;

        Ok(IpcOutput {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            success: output.status.success(),
            exit_code: output.status.code(),
        })
    }

    /// Run `arf ipc session --pid <pid>` and return output.
    pub(crate) fn ipc_session(&self) -> Result<IpcOutput, String> {
        let bin_path = env!("CARGO_BIN_EXE_arf");

        let mut cmd = Command::new(bin_path);
        cmd.args(["ipc", "session", "--pid", &self.pid.to_string()]);
        for (key, value) in &self.env_overrides {
            cmd.env(key, value);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Failed to run arf ipc session: {e}"))?;

        Ok(IpcOutput {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            success: output.status.success(),
            exit_code: output.status.code(),
        })
    }

    /// Run `arf ipc history --pid <pid>` with optional extra args and return output.
    pub(crate) fn ipc_history(&self, extra_args: &[&str]) -> Result<IpcOutput, String> {
        let bin_path = env!("CARGO_BIN_EXE_arf");
        let pid_str = self.pid.to_string();

        let mut args = vec!["ipc", "history", "--pid", &pid_str];
        args.extend_from_slice(extra_args);

        let mut cmd = Command::new(bin_path);
        cmd.args(&args);
        for (key, value) in &self.env_overrides {
            cmd.env(key, value);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Failed to run arf ipc history: {e}"))?;

        Ok(IpcOutput {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            success: output.status.success(),
            exit_code: output.status.code(),
        })
    }

    /// Run `arf ipc shutdown --pid <pid>` and return output.
    pub(crate) fn ipc_shutdown(&self) -> Result<IpcOutput, String> {
        let bin_path = env!("CARGO_BIN_EXE_arf");

        let mut cmd = Command::new(bin_path);
        cmd.args(["ipc", "shutdown", "--pid", &self.pid.to_string()]);
        for (key, value) in &self.env_overrides {
            cmd.env(key, value);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Failed to run arf ipc shutdown: {e}"))?;

        Ok(IpcOutput {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            success: output.status.success(),
            exit_code: output.status.code(),
        })
    }

    /// Wait for the headless process to exit, with a timeout.
    /// Returns the `ExitStatus` on success.
    pub(crate) fn wait_for_exit(&mut self, timeout: Duration) -> Result<ExitStatus, String> {
        let start = std::time::Instant::now();
        loop {
            match self.try_wait() {
                Ok(Some(status)) => return Ok(status),
                Ok(None) => {
                    if start.elapsed() > timeout {
                        return Err("Process did not exit within timeout".to_string());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(format!("Error waiting for process: {e}")),
            }
        }
    }

    /// Get the headless process's stderr output collected so far.
    pub(crate) fn stderr_output(&self) -> String {
        self.stderr.contents()
    }

    /// Get the headless process's stdout output collected so far.
    pub(crate) fn stdout_output(&self) -> String {
        self.stdout.contents()
    }

    /// Get all output (stdout + stderr) from the headless process.
    pub(crate) fn server_output(&self) -> String {
        format!("{}{}", self.stdout_output(), self.stderr_output())
    }
}

impl Drop for HeadlessProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Create the socket directory shared by all sessions, if there is one.
///
/// A session which had to create the directory removes it on exit when it is
/// empty. Another session starting at that moment then fails to bind its
/// socket, so no session under test may be the one to create it.
#[cfg(unix)]
fn ensure_shared_socket_dir() {
    use std::os::unix::fs::DirBuilderExt;

    if let Some(runtime_dir) = dirs::runtime_dir() {
        // Usually it exists already. arf reports any other problem itself.
        let _ = std::fs::DirBuilder::new()
            .mode(0o700)
            .create(runtime_dir.join("arf"));
    }
}

/// Receives what a process writes to stdout or stderr.
///
/// Unlike a pipe, a file needs no reader thread, and descendants which
/// inherited it can neither delay reading it nor block when nobody does.
pub(crate) struct OutputFile {
    file: Mutex<File>,
    /// Removes the file on drop.
    _path: tempfile::TempPath,
}

impl OutputFile {
    /// Create the file, and return a handle to pass to the process.
    pub(crate) fn create() -> std::io::Result<(Self, File)> {
        let (file, path) = tempfile::NamedTempFile::new()?.into_parts();
        // Opened separately, because a duplicated handle would share its
        // position with `file`.
        let writer = File::options().append(true).open(&path)?;
        let output = Self {
            file: Mutex::new(file),
            _path: path,
        };
        Ok((output, writer))
    }

    /// Everything written so far, without the middle part if that exceeds
    /// [`OUTPUT_LIMIT`]. The last line may still be incomplete.
    pub(crate) fn contents(&self) -> String {
        let mut file = self.file.lock().unwrap_or_else(|error| error.into_inner());
        Self::read_bounded(&mut file)
            .unwrap_or_else(|error| format!("[failed to read output: {error}]\n"))
    }

    fn read_bounded(file: &mut File) -> std::io::Result<String> {
        let length = file.metadata()?.len();
        let mut read = |start, length| {
            Self::read_part(file, start, length)
                .map(|part| String::from_utf8_lossy(&part).into_owned())
        };
        if length <= OUTPUT_LIMIT {
            return read(0, length);
        }
        let half = OUTPUT_LIMIT / 2;
        let start = read(0, half)?;
        let end = read(length - half, half)?;
        Ok(format!("{start}\n[output truncated]\n{end}"))
    }

    fn read_part(file: &mut File, start: u64, length: u64) -> std::io::Result<Vec<u8>> {
        let mut part = Vec::new();
        file.seek(SeekFrom::Start(start))?;
        file.take(length).read_to_end(&mut part)?;
        Ok(part)
    }

    /// Look for `text` in the next part of the output, and advance `position`
    /// for the next call. Unlike [`Self::contents`], this skips nothing.
    pub(crate) fn scan_for(&self, text: &str, position: &mut u64) -> bool {
        let mut file = self.file.lock().unwrap_or_else(|error| error.into_inner());
        let part = Self::read_part(&mut file, *position, OUTPUT_LIMIT).unwrap_or_default();
        // Text at the end of this part may continue in the next one.
        *position += part.len().saturating_sub(text.len() - 1) as u64;
        part.windows(text.len())
            .any(|window| window == text.as_bytes())
    }
}

/// The session file of a process and the socket named in it.
struct OwnedSession {
    path: PathBuf,
    pid: u32,
    started_at: String,
    #[cfg(unix)]
    socket: Option<OwnedSocket>,
}

impl OwnedSession {
    fn new(path: PathBuf, pid: u32) -> Option<Self> {
        let session: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
        if session["pid"] != pid {
            return None;
        }
        Some(Self {
            pid,
            started_at: session["started_at"].as_str()?.to_string(),
            #[cfg(unix)]
            socket: OwnedSocket::new(session["socket_path"].as_str()?.into()),
            path,
        })
    }

    /// Remove both files, unless another process has replaced them.
    fn remove(&self) {
        #[cfg(unix)]
        if let Some(socket) = &self.socket {
            socket.remove();
        }
        if Self::new(self.path.clone(), self.pid)
            .is_some_and(|current| current.started_at == self.started_at)
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// A socket file, identified so that a replacement at its path is not removed.
#[cfg(unix)]
pub(crate) struct OwnedSocket {
    path: PathBuf,
    identity: (u64, u64),
}

#[cfg(unix)]
impl OwnedSocket {
    pub(crate) fn new(path: PathBuf) -> Option<Self> {
        let identity = Self::identity(&path)?;
        Some(Self { path, identity })
    }

    fn identity(path: &Path) -> Option<(u64, u64)> {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};

        let metadata = path.symlink_metadata().ok()?;
        metadata
            .file_type()
            .is_socket()
            .then(|| (metadata.dev(), metadata.ino()))
    }

    pub(crate) fn remove(&self) {
        if Self::identity(&self.path) != Some(self.identity)
            || std::fs::remove_file(&self.path).is_err()
        {
            return;
        }
        // Without XDG_RUNTIME_DIR, arf creates a directory for each socket.
        // This only succeeds when it is empty.
        if let Some(parent) = self.path.parent()
            && parent.parent() == Some(std::env::temp_dir().as_path())
            && parent
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("arf-"))
        {
            let _ = std::fs::remove_dir(parent);
        }
    }
}

/// Output from an `arf ipc` CLI command.
#[derive(Debug)]
pub(crate) struct IpcOutput {
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) success: bool,
    pub(crate) exit_code: Option<i32>,
}

// ===========================================================================
// Tests
// ===========================================================================
