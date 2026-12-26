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
use std::hash::{BuildHasher, RandomState};
use std::io::{BufRead, PipeWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Timeout for waiting for IPC server to start.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a process may take to exit after SIGTERM before it is killed.
/// R only notices the signal between evaluations, so a busy session needs the
/// fallback.
#[cfg(unix)]
const GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_secs(2);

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
    pub(crate) child: Child,
    pub(crate) pid: u32,
    env_overrides: Vec<(String, String)>,
    /// Socket named in the session file. Remembered because any `arf ipc`
    /// command may prune that file as soon as the process is dead.
    #[cfg(unix)]
    socket: Option<OwnedSocket>,
    /// Status messages and visible eval errors.
    stderr: OutputReader,
    /// Visible eval output.
    stdout: OutputReader,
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
        // When --log-file is used, stderr is redirected to the file, so the
        // pipe is disconnected. In these cases, fall back to polling for readiness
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

        // Channel to signal IPC readiness (used when stderr is available)
        let (ready_tx, ready_rx) = mpsc::channel::<()>();
        let mut ready_tx = Some(ready_tx);
        let (stderr, stderr_pipe) = OutputReader::start(move |line| {
            if line.contains("IPC server listening on:")
                && let Some(tx) = ready_tx.take()
            {
                let _ = tx.send(());
            }
        })
        .map_err(|e| format!("Failed to create stderr pipe: {e}"))?;
        let (stdout, stdout_pipe) = OutputReader::start(|_| {})
            .map_err(|e| format!("Failed to create stdout pipe: {e}"))?;
        cmd.stdin(Stdio::null());
        cmd.stdout(stdout_pipe);
        cmd.stderr(stderr_pipe);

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
            #[cfg(unix)]
            socket: None,
            stderr,
            stdout,
        };

        let started = Instant::now();
        let ready = if poll_for_readiness {
            process.poll_until_ready(program, startup_timeout)
        } else {
            process.wait_for_ready_message(&ready_rx, startup_timeout)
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
        #[cfg(unix)]
        process.remember_socket();
        Ok(process)
    }

    /// Wait until the stderr reader has seen the readiness message.
    fn wait_for_ready_message(
        &mut self,
        ready: &mpsc::Receiver<()>,
        timeout: Duration,
    ) -> Result<(), String> {
        let started = Instant::now();
        loop {
            let remaining = timeout.saturating_sub(started.elapsed());
            match ready.recv_timeout(remaining.min(Duration::from_millis(100))) {
                Ok(()) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => self.check_not_exited()?,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("Failed to read stderr of the headless process".to_string());
                }
            }
            if started.elapsed() >= timeout {
                return Err("Timeout waiting for headless IPC server to start".to_string());
            }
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
                Err(error) => last_probe_error = error,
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
        // The error report is far smaller than a pipe buffer, so it can be
        // read after the client has exited.
        let mut client = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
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
        let mut stderr = Vec::new();
        if let Some(mut pipe) = client.stderr.take() {
            let _ = pipe.read_to_end(&mut stderr);
        }
        Err(format!("{status}: {}", String::from_utf8_lossy(&stderr)))
    }

    fn check_not_exited(&mut self) -> Result<(), String> {
        match self.child.try_wait() {
            Ok(Some(status)) => Err(format!("Headless process exited early with {status}")),
            _ => Ok(()),
        }
    }

    /// Stop and reap the process, then clean up whatever it left behind.
    fn stop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            #[cfg(unix)]
            {
                self.remember_socket();
                self.terminate_gracefully();
            }
            // Both are no-ops for a child which has already been reaped.
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        self.stderr.finish();
        self.stdout.finish();
        self.remove_leftovers();
    }

    /// Let arf run its own shutdown, which removes its socket and session file.
    /// Windows has no equivalent which works without a new process group.
    #[cfg(unix)]
    fn terminate_gracefully(&mut self) {
        use nix::sys::signal::{Signal, kill};

        // The child has not been reaped, so the PID cannot have been reused.
        if kill(nix::unistd::Pid::from_raw(self.pid as i32), Signal::SIGTERM).is_ok() {
            poll_until(GRACEFUL_STOP_TIMEOUT, Duration::from_millis(10), || {
                self.child.try_wait().ok().flatten()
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

    #[cfg(unix)]
    fn remember_socket(&mut self) {
        let socket = self
            .session_file()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|contents| serde_json::from_slice::<serde_json::Value>(&contents).ok())
            .filter(|session| session["pid"] == self.pid)
            .and_then(|session| OwnedSocket::new(session["socket_path"].as_str()?.into()));
        if socket.is_some() {
            self.socket = socket;
        }
    }

    /// Remove the socket and session file of a process which could not do so
    /// itself. The process must have been reaped.
    fn remove_leftovers(&self) {
        #[cfg(unix)]
        {
            use nix::errno::Errno;

            if let Some(socket) = &self.socket {
                socket.remove();
            }
            // Leave the files alone in case another process got the same PID.
            let pid = nix::unistd::Pid::from_raw(self.pid as i32);
            if nix::sys::signal::kill(pid, None) != Err(Errno::ESRCH) {
                return;
            }
        }
        // On Windows the open handle in `child` prevents reuse of the PID.
        if let Some(path) = self.session_file() {
            let _ = std::fs::remove_file(path);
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
            match self.child.try_wait() {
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
        self.stderr.output()
    }

    /// Get the headless process's stdout output collected so far.
    pub(crate) fn stdout_output(&self) -> String {
        self.stdout.output()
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

/// Collects what a process writes to a pipe.
///
/// The pipe need not reach EOF when the process exits, because a descendant
/// may have inherited it. Keeping a write end allows ending the output with a
/// marker instead, so that the reader thread can always be joined.
pub(crate) struct OutputReader {
    output: Arc<Mutex<String>>,
    writer: PipeWriter,
    end_marker: String,
    thread: Option<thread::JoinHandle<()>>,
}

impl OutputReader {
    /// Start reading, and return the write end to pass to the process.
    pub(crate) fn start(
        mut on_line: impl FnMut(&str) + Send + 'static,
    ) -> std::io::Result<(Self, PipeWriter)> {
        // Random, so that the process cannot write it by accident.
        let random = RandomState::new();
        let end_marker = format!(
            "\0end of output {:016x}{:016x}\0\n",
            random.hash_one(0),
            random.hash_one(1)
        );
        let marker = end_marker.clone();
        let (pipe, writer) = std::io::pipe()?;
        let process_writer = writer.try_clone()?;
        let output = Arc::new(Mutex::new(String::new()));
        let collected = Arc::clone(&output);
        let thread = thread::spawn(move || {
            let mut reader = std::io::BufReader::new(pipe);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                if !matches!(reader.read_until(b'\n', &mut buf), Ok(1..)) {
                    break;
                }
                // The marker follows directly after an unterminated last line.
                let (line, ended) = match buf.strip_suffix(marker.as_bytes()) {
                    Some(line) => (line, true),
                    None => (buf.as_slice(), false),
                };
                let line = String::from_utf8_lossy(line);
                if let Ok(mut collected) = collected.lock() {
                    collected.push_str(&line);
                }
                on_line(&line);
                if ended {
                    break;
                }
            }
        });
        let reader = Self {
            output,
            writer,
            end_marker,
            thread: Some(thread),
        };
        Ok((reader, process_writer))
    }

    /// Collect everything written so far, then stop the reader.
    pub(crate) fn finish(&mut self) {
        if let Some(thread) = self.thread.take() {
            // This only fails if the reader has already stopped.
            let _ = self.writer.write_all(self.end_marker.as_bytes());
            let _ = thread.join();
        }
    }

    pub(crate) fn output(&self) -> String {
        self.output.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

impl Drop for OutputReader {
    fn drop(&mut self) {
        self.finish();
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
