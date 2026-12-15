#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct IpcArgs {
    #[usage(subcommand)]
    pub(crate) action: IpcAction,
}

#[derive(usage_rs::Subcommands, Debug)]
pub(crate) enum IpcAction {
    /// List active arf sessions as JSON
    ///
    /// Returns a JSON object with a `sessions` array. Each entry contains
    /// pid, r_version, r_home, socket_path, cwd, started_at, session_type,
    /// log_file, and history_session_id.
    /// Returns `{"sessions": []}` when no sessions are running (exit 0).
    #[usage(after_long_help = "\
Examples:
  List all sessions:
    $ arf ipc list

  Extract PIDs with jq:
    $ arf ipc list | jq '.sessions[].pid'")]
    List,
    /// Bridge a long-lived IPC connection over stdin/stdout for editors and agents
    ///
    /// Sends attach automatically, then relays newline-delimited JSON-RPC.
    /// Ends on stdin EOF, server disconnect, output failure, or SIGINT/SIGTERM.
    /// To watch events only, run from a terminal and keep stdin open.
    #[usage(after_long_help = r#"Examples:
  Watch execution completion events from a terminal (Ctrl+C exits the bridge):
    $ arf ipc attach --subscribe arf.execution_completed

  Connect an editor or agent to a specific session:
    $ arf ipc attach --pid 12345 --subscribe arf.execution_completed

Keep stdin open while waiting for responses or events. Closing stdin ends the
bridge immediately; outstanding responses may be lost. The R session keeps
running when the bridge exits."#)]
    Attach(IpcAttachArgs),
    /// Evaluate R code and return captured output as JSON
    ///
    /// Returns a JSON object with stdout, stderr, value, and error fields.
    /// All fields are always present (null when not applicable). In silent
    /// mode (the default), the printed result appears in value rather than
    /// stdout. R evaluation errors are included in the error field with
    /// exit code 0 — they are a normal response, not an IPC failure.
    #[usage(after_long_help = "\
Examples:
  Silent evaluation only runs allowlisted calls, so start the server with the
  ones these examples use:
    $ arf headless --ipc-eval-allow-function '+' \\
        --ipc-eval-allow-function 'Sys.sleep' \\
        --ipc-eval-allow-function 'getwd' &

  Evaluate an expression:
    $ arf ipc eval '1 + 1'

  Pipe code via stdin:
    $ echo '1 + 1' | arf ipc eval

  Bound the wait for a reply without cancelling the R evaluation:
    $ arf ipc eval --timeout 10000 'Sys.sleep(5); 42'

  Request an interrupt after 1 second of execution, with time for the reply:
    $ arf ipc eval --execution-timeout 1000 --timeout 10000 'Sys.sleep(30)'

  Run it where the session shows it, which is why it needs no allowlist entry:
    $ arf ipc eval --visible 'cat(\"hello\\n\")'

  Target a specific session when multiple are running:
    $ arf ipc eval --pid 12345 'getwd()'

  Extract the value with jq:
    $ arf ipc eval '1 + 1' | jq -r '.value'")]
    Eval(IpcEvalArgs),
    /// Call an exposed R handler with JSON arguments
    #[usage(after_long_help = r#"Examples:
  Call a handler with a JSON object:
    $ arf ipc call workspace/list --args '{"path":"."}'

  Set independent queue and execution limits:
    $ arf ipc call workspace/inspect --args '{}' --queue-timeout 5000 --execution-timeout 1000

  Target a specific session:
    $ arf ipc call workspace/list --pid 12345"#)]
    Call(IpcCallArgs),
    /// Send code as user input to a running session
    ///
    /// Unlike `eval`, the code is executed as if the user typed it at the
    /// prompt. Output goes to the session's output streams (the REPL
    /// terminal or headless stdout/log file) and is not captured in the
    /// IPC response. Returns JSON `{"accepted": true}` on success.
    #[usage(after_long_help = "\
Examples:
  Send code that appears in the session output:
    $ arf ipc send 'library(dplyr)'

  Pipe code via stdin:
    $ echo 'library(dplyr)' | arf ipc send

  Target a specific session:
    $ arf ipc send --pid 12345 'print(mtcars)'")]
    Send(IpcSendArgs),
    /// Get session information as JSON (arf + R environment)
    ///
    /// Returns structured session information including arf version, OS,
    /// log file path (if any), and R environment details (loaded namespaces,
    /// attached packages, library paths, locale, working directory, etc.).
    ///
    /// Unlike `eval "sessionInfo()"`, this returns machine-readable JSON
    /// that can be piped to jq or consumed by AI agents without parsing
    /// human-readable text output. When R is busy, arf-side information is
    /// still returned with `r` set to null and `r_unavailable_reason`
    /// / `hint` fields explaining the situation. The `log_file` field is
    /// null when no dedicated log file is configured (logging to stderr
    /// without redirection). The JSON shape is always consistent — check
    /// `r` for null to determine availability.
    ///
    /// Output is pretty-printed when writing to a terminal, and compact
    /// JSON when piped to another program.
    #[usage(after_long_help = "\
Examples:
  Get session info (pretty-printed on terminal):
    $ arf ipc session

  Extract R version with jq:
    $ arf ipc session | jq -r '.r.version'

  Check loaded namespaces:
    $ arf ipc session | jq '.r.loaded_namespaces'")]
    Session(IpcSessionArgs),
    /// Shut down a running arf headless session (returns JSON `{"accepted": true}`)
    #[usage(after_long_help = "\
Examples:
  Shut down the only running session:
    $ arf ipc shutdown

  Shut down a specific session:
    $ arf ipc shutdown --pid 12345")]
    Shutdown(IpcShutdownArgs),
    /// Interrupt the active IPC evaluation in a running session
    ///
    /// Returns JSON with `accepted` and, when accepted, the targeted
    /// `execution_id`. An omitted execution ID targets the execution active
    /// when the server receives this request.
    #[usage(after_long_help = "\
Examples:
  Interrupt the active IPC evaluation:
    $ arf ipc interrupt

  Interrupt a specific execution in a session:
    $ arf ipc interrupt --pid 12345 --execution-id 7")]
    Interrupt(IpcInterruptArgs),
    /// Query command history from a running session
    ///
    /// Returns history entries as JSON, newest first. Output is
    /// pretty-printed when writing to a terminal and compact when piped.
    /// Only completed commands are recorded; a currently executing
    /// command will not appear until it finishes.
    #[usage(after_long_help = "\
Examples:
  Show recent history (default 50 entries):
    $ arf ipc history

  Show last 10 entries:
    $ arf ipc history --limit 10

  Search for commands containing 'dplyr':
    $ arf ipc history --grep dplyr

  Filter by working directory:
    $ arf ipc history --cwd /path/to/project

  Show entries since a date:
    $ arf ipc history --since 2026-03-29

  Include history from all sessions (not just current):
    $ arf ipc history --all-sessions

  Combine filters:
    $ arf ipc history --grep 'library' --limit 20

  Extract commands with jq:
    $ arf ipc history | jq -r '.entries[].command'")]
    History(IpcHistoryArgs),
    /// Search and retrieve installed R help pages
    RHelp(RHelpArgs),
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct IpcAttachArgs {
    /// PID of the target arf session (optional if only one session is running)
    #[usage(long)]
    pub(crate) pid: Option<u32>,
    /// Initial event subscription pattern (repeat for multiple patterns)
    #[usage(long, var)]
    pub(crate) subscribe: Vec<String>,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct IpcEvalArgs {
    /// Request a cooperative interrupt after this many milliseconds of execution
    #[usage(long)]
    pub(crate) execution_timeout: Option<TimeoutMs>,
    /// R code to evaluate (reads from stdin if omitted)
    pub(crate) code: Option<String>,
    /// PID of the target arf session (optional if only one session is running)
    #[usage(long)]
    pub(crate) pid: Option<u32>,
    /// Also show output in the session (REPL or headless stdout)
    #[usage(long)]
    pub(crate) visible: bool,
    /// Timeout in milliseconds for waiting for the response (default: 300000 = 5 minutes).
    /// This does NOT cancel the R evaluation — long-running code keeps R busy after timeout.
    #[usage(long)]
    pub(crate) timeout: Option<u64>,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct IpcCallArgs {
    /// Name of the exposed handler
    pub(crate) handler: String,
    /// JSON arguments (defaults to null)
    #[usage(long, default = "null")]
    pub(crate) args: String,
    /// Maximum time in milliseconds to wait for the handler to start
    #[usage(long, alias = "queue-timeout-ms")]
    pub(crate) queue_timeout: Option<TimeoutMs>,
    /// Maximum handler execution time in milliseconds
    #[usage(long, alias = "execution-timeout-ms")]
    pub(crate) execution_timeout: Option<TimeoutMs>,
    /// PID of the target arf session (optional if only one session is running)
    #[usage(long)]
    pub(crate) pid: Option<u32>,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct IpcSendArgs {
    /// R code to send (reads from stdin if omitted)
    pub(crate) code: Option<String>,
    /// PID of the target arf session (optional if only one session is running)
    #[usage(long)]
    pub(crate) pid: Option<u32>,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct IpcSessionArgs {
    /// PID of the target arf session (optional if only one session is running)
    #[usage(long)]
    pub(crate) pid: Option<u32>,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct IpcShutdownArgs {
    /// PID of the target arf session (optional if only one session is running)
    #[usage(long)]
    pub(crate) pid: Option<u32>,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct IpcInterruptArgs {
    /// PID of the target arf session (optional if only one session is running)
    #[usage(long)]
    pub(crate) pid: Option<u32>,
    /// Interrupt only this active execution ID
    #[usage(long)]
    pub(crate) execution_id: Option<u64>,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct IpcHistoryArgs {
    /// Maximum number of entries to return (must be positive)
    #[usage(long, default = "50")]
    pub(crate) limit: HistoryLimit,
    /// Include entries from all sessions, not just the current one
    #[usage(long)]
    pub(crate) all_sessions: bool,
    /// Filter entries by exact working directory
    #[usage(long)]
    pub(crate) cwd: Option<String>,
    /// Filter entries whose command contains this substring
    #[usage(long)]
    pub(crate) grep: Option<String>,
    /// Only return entries after this timestamp (RFC 3339 or YYYY-MM-DD)
    #[usage(long)]
    pub(crate) since: Option<String>,
    /// PID of the target arf session (optional if only one session is running)
    #[usage(long)]
    pub(crate) pid: Option<u32>,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct RHelpArgs {
    #[usage(subcommand)]
    pub(crate) action: RHelpAction,
}

#[derive(usage_rs::Subcommands, Debug)]
pub(crate) enum RHelpAction {
    /// Search installed R help topics without evaluating R
    #[usage(after_long_help = "\
Examples:
  Search topics and aliases:
    $ arf ipc r-help search --query linear

  List topics from one package:
    $ arf ipc r-help search --package stats --limit 20")]
    Search(RHelpSearchArgs),
    /// Get one R help page as Markdown without evaluating R
    #[usage(after_long_help = "\
Examples:
  Get a topic:
    $ arf ipc r-help show mean

  Select a package when the topic is ambiguous:
    $ arf ipc r-help show mean --package base

  Resolve unqualified links relative to a package:
    $ arf ipc r-help show lm --current-package stats")]
    Show(RHelpShowArgs),
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct RHelpSearchArgs {
    /// Fuzzy search topic, aliases, help key, package::name, and title (smart case)
    #[usage(long)]
    pub(crate) query: Option<String>,
    /// Restrict results to this exact package name
    #[usage(long)]
    pub(crate) package: Option<String>,
    /// Maximum number of results (default 50, maximum 200)
    #[usage(long, default = "50")]
    pub(crate) limit: HelpTopicsLimit,
    /// PID of the target arf session (optional if only one session is running)
    #[usage(long)]
    pub(crate) pid: Option<u32>,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct RHelpShowArgs {
    /// Help topic name
    pub(crate) topic: String,
    /// Restrict lookup to this exact package name
    #[usage(long)]
    pub(crate) package: Option<String>,
    /// Prefer this package for unqualified topic references
    #[usage(long)]
    pub(crate) current_package: Option<String>,
    /// Select a candidate's help database key (requires --package)
    #[usage(long, requires("--package"))]
    pub(crate) help_key: Option<String>,
    /// PID of the target arf session (optional if only one session is running)
    #[usage(long)]
    pub(crate) pid: Option<u32>,
}

/// A timeout in milliseconds between 1 and 300000.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TimeoutMs(pub(crate) u64);

impl std::str::FromStr for TimeoutMs {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let millis = value.parse::<u64>().map_err(|error| error.to_string())?;
        if (1..=300_000).contains(&millis) {
            Ok(Self(millis))
        } else {
            Err(format!("{millis} is not in 1..=300000"))
        }
    }
}

/// A positive number of history entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HistoryLimit(pub(crate) i64);

impl std::str::FromStr for HistoryLimit {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let limit = value.parse::<i64>().map_err(|error| error.to_string())?;
        if limit >= 1 {
            Ok(Self(limit))
        } else {
            Err(format!("{limit} is not in 1.."))
        }
    }
}

/// A number of help topics between 1 and 200.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HelpTopicsLimit(pub(crate) usize);

impl std::str::FromStr for HelpTopicsLimit {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let limit = value
            .parse::<usize>()
            .map_err(|error| format!("invalid help topic limit: {error}"))?;
        if (1..=200).contains(&limit) {
            Ok(Self(limit))
        } else {
            Err("help topic limit must be between 1 and 200".to_owned())
        }
    }
}
