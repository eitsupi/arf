use std::path::PathBuf;

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct HeadlessArgs {
    #[usage(flatten)]
    pub(crate) r_source: super::shared::RSourceArgs,

    /// Bind IPC socket to a specific path instead of the default.
    /// On Unix, ensure the parent directory is user-private (mode 0700)
    /// to avoid a brief permission window before the socket is restricted.
    ///
    /// Unix: filesystem path (e.g. /tmp/my-arf.sock)
    /// Windows: named pipe path (e.g. \\.\pipe\my-arf)
    // NOTE: FilePath is not ideal on Windows (named pipes aren't filesystem
    // paths), but using cfg_attr to vary the hint per platform would cause
    // shell completion snapshots to differ across machines.
    #[usage(long = "ipc-bind", value_hint = usage_rs::ValueHint::FilePath)]
    pub(crate) bind: Option<String>,

    /// Write server PID to a file (removed on shutdown)
    #[usage(long = "ipc-pid-file", value_hint = usage_rs::ValueHint::FilePath)]
    pub(crate) pid_file: Option<PathBuf>,

    /// Add an exact function target to the IPC evaluate allowlist. May be
    /// repeated; package-qualified targets use `package::function`.
    #[usage(long = "ipc-eval-allow-function", var)]
    pub(crate) ipc_eval_allow_function: Vec<String>,

    /// Disable the IPC evaluate allowlist for this server startup only.
    #[usage(long = "ipc-eval-unrestricted")]
    pub(crate) ipc_eval_unrestricted: bool,

    /// Expose a named list of R functions to IPC clients.
    ///
    /// Evaluate EXPRESSION after startup profiles; it must return a named list
    /// of functions. Exposure failures abort startup.
    #[usage(long = "ipc-expose", value_name = "EXPRESSION")]
    pub(crate) ipc_expose: Option<String>,

    /// Suppress status messages on stderr (IPC path, ready, shutdown)
    #[usage(long)]
    pub(crate) quiet: bool,

    /// Print session info as JSON to stdout when ready
    ///
    /// Outputs a JSON object with pid, socket_path, r_version, etc.
    /// Implies --quiet (suppresses status messages on stderr).
    /// Pretty-printed when stdout is a terminal, compact when piped.
    #[usage(long)]
    pub(crate) json: bool,

    /// Redirect log output to a file instead of stderr
    #[usage(long = "log-file", value_hint = usage_rs::ValueHint::FilePath)]
    pub(crate) log_file: Option<PathBuf>,

    #[usage(flatten)]
    pub(crate) r_compat: super::shared::RCompatArgs,

    #[usage(flatten)]
    pub(crate) history: super::shared::HistoryOptions,
}
