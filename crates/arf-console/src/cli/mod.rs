//! Command-line interface definition using usage-rs.

mod completions;
mod config;
mod headless;
mod history;
mod ipc;
mod r_args;
mod resolve;
mod shared;

pub(crate) use config::{ConfigAction, ConfigCheckArgs, ConfigInitArgs};
pub(crate) use history::{
    HistoryAction, HistoryExportArgs, HistoryImportArgs, HistoryMigrateArgs, ImportSource,
};
pub(crate) use ipc::{
    IpcAction, IpcAttachArgs, IpcCallArgs, IpcEvalArgs, IpcHistoryArgs, IpcInterruptArgs,
    IpcSendArgs, IpcSessionArgs, IpcShutdownArgs, RHelpAction, RHelpSearchArgs, RHelpShowArgs,
};
pub(crate) use r_args::RArgsBuilder;
pub(crate) use resolve::RCommand;
pub(crate) use shared::RSourceArgs;

use std::path::PathBuf;

/// Print a command-line usage error and exit with the usage-error status 2.
///
/// `path` is the selected subcommand path (empty for the console), used to
/// point at the help page that describes the command.
pub(crate) fn exit_usage_error(message: impl std::fmt::Display, path: &str) -> ! {
    let command = if path.is_empty() {
        "arf".to_owned()
    } else {
        format!("arf {path}")
    };
    eprintln!("error: {message}\n\nFor more information, try '{command} --help'.");
    std::process::exit(2)
}

/// A cross-platform R console written in Rust.
#[derive(usage_rs::Cli, Debug)]
#[usage(
    bin = "arf",
    version,
    completion,
    unknown_flags = "error",
    args_override_self = false
)]
pub struct Cli {
    /// Evaluate R expression and exit
    #[usage(short = 'e', long = "eval")]
    pub eval: Option<String>,

    /// [R] Take input from FILE
    #[usage(short = 'f', long = "file", value_hint = usage_rs::ValueHint::FilePath, conflicts("--eval"), hide_short_help)]
    pub file: Option<PathBuf>,

    /// Set reprex mode (off, on, or format).
    ///
    /// Config: startup.reprex
    #[usage(long, value_enum, value_name = "MODE")]
    pub reprex: Option<crate::config::ReprexMode>,

    /// Shared R source options
    #[usage(flatten)]
    pub r_source: shared::RSourceArgs,

    /// Suppress the startup banner
    ///
    /// Config: show_banner
    #[usage(long)]
    pub no_banner: bool,

    // R-compatible flags; see shared::RCompatArgs.
    #[usage(flatten)]
    pub r_compat: shared::RCompatArgs,

    /// [R] Don't print R startup message
    #[usage(short = 'q', long = "quiet", alias = "silent", hide_short_help)]
    pub quiet: bool,

    /// [R] Don't save workspace at end of session (default)
    #[usage(long = "no-save", hide_short_help)]
    pub no_save: bool,

    /// [R] Save workspace at end of session
    #[usage(long = "save", conflicts("--no-save"), hide_short_help)]
    pub save: bool,

    /// [R] Don't restore previously saved objects (default)
    #[usage(long = "no-restore", hide_short_help)]
    pub no_restore: bool,

    /// [R] Don't restore previously saved objects
    #[usage(long = "no-restore-data", hide_short_help)]
    pub no_restore_data: bool,

    /// [R] Restore previously saved objects
    #[usage(
        long = "restore-data",
        conflicts("--no-restore", "--no-restore-data"),
        hide_short_help
    )]
    pub restore_data: bool,

    /// [R] Force R to run interactively (no-op, always interactive)
    #[usage(long = "interactive", hide)]
    pub interactive: bool,

    /// [R] Don't echo input (no-op, arf controls its own echo)
    #[usage(long = "no-echo", hide_short_help)]
    pub no_echo: bool,

    /// [R] Combine --quiet --no-save --no-restore (deprecated in R 4.0, use --no-echo)
    #[usage(long = "slave", hide)]
    pub slave: bool,

    /// [R] Restore previously saved objects (opposite of --no-restore)
    #[usage(long = "restore", conflicts("--no-restore", "--no-restore-data"), hide)]
    pub restore: bool,

    /// [R] Print more information about progress (no-op)
    #[usage(long = "verbose", hide)]
    pub verbose: bool,

    /// [R] Specify encoding to be used for stdin (no-op)
    #[usage(long = "encoding", hide)]
    pub encoding: Option<String>,

    /// [R] Run R through debugger NAME (no-op)
    #[usage(short = 'd', long = "debugger", hide)]
    pub debugger: Option<String>,

    /// [R] Pass ARGS as arguments to the debugger (no-op)
    #[usage(long = "debugger-args", hide)]
    pub debugger_args: Option<String>,

    /// [R] Use TYPE as GUI (no-op)
    #[usage(short = 'g', long = "gui", hide)]
    pub gui: Option<String>,

    /// [R] Specify a sub-architecture (no-op)
    #[usage(long = "arch", hide)]
    pub arch: Option<String>,

    /// [R] In R, skip the rest of the command line.
    /// arf accepts this flag for compatibility but does NOT consume trailing arguments;
    /// unknown flags after --args will still cause a parse error.
    #[usage(long = "args", hide)]
    pub r_args_marker: bool,

    /// [R] Don't use readline (no-op)
    #[usage(long = "no-readline", hide)]
    pub no_readline: bool,

    /// [R] Don't restore history (no-op)
    #[usage(long = "no-restore-history", hide)]
    pub no_restore_history: bool,

    /// Enable IPC server for external tool access (AI agents, vscode-R, etc.)
    ///
    /// Starts the IPC server alongside the interactive REPL, allowing
    /// external tools to call `arf ipc eval`, `arf ipc send`, etc.
    /// For headless (no REPL) usage, see `arf headless` instead.
    #[usage(long = "with-ipc")]
    pub with_ipc: bool,

    /// Expose a named list of R functions to IPC clients.
    ///
    /// Evaluate EXPRESSION after startup profiles; it must return a named list
    /// of functions. Requires --with-ipc. Exposure failures abort startup.
    #[usage(long = "ipc-expose", value_name = "EXPRESSION")]
    pub ipc_expose: Option<String>,

    /// Bind IPC socket to a specific path instead of the default (requires --with-ipc)
    ///
    /// Unix: filesystem path (e.g. /tmp/my-arf.sock)
    /// Windows: named pipe path (e.g. \\.\pipe\my-arf)
    #[usage(long = "ipc-bind", value_hint = usage_rs::ValueHint::FilePath)]
    pub ipc_bind: Option<String>,

    /// Write server PID to a file on startup (requires --with-ipc)
    ///
    /// The file is removed when the REPL exits. Startup fails if the file
    /// cannot be written, so the editor is guaranteed to own the session or
    /// get an error — there is no silent fallback.
    #[usage(long = "ipc-pid-file", value_hint = usage_rs::ValueHint::FilePath)]
    pub ipc_pid_file: Option<PathBuf>,

    /// Add an exact function target to the IPC evaluate allowlist. May be
    /// repeated; package-qualified targets use `package::function`.
    #[usage(long = "ipc-eval-allow-function", var)]
    pub ipc_eval_allow_function: Vec<String>,

    /// Disable the IPC evaluate allowlist for this server startup only.
    #[usage(long = "ipc-eval-unrestricted")]
    pub ipc_eval_unrestricted: bool,

    /// Disable auto-matching of brackets and quotes (for testing)
    #[usage(long = "no-auto-match", hide)]
    pub no_auto_match: bool,

    /// Disable completion menu (for testing)
    #[usage(long = "no-completion", hide)]
    pub no_completion: bool,

    #[usage(flatten)]
    pub history: shared::HistoryOptions,

    /// Subcommands
    #[usage(subcommand)]
    pub command: Option<Commands>,
}

#[derive(usage_rs::Subcommands, Debug)]
pub enum Commands {
    /// Generate shell completion scripts
    Completions(completions::CompletionsArgs),
    /// Configuration management
    Config(config::ConfigArgs),
    /// History management
    History(history::HistoryArgs),
    /// Interact with a running arf session via IPC
    ///
    /// Evaluate R code, send user input, or query session info in a running
    /// arf instance. The target session must have IPC enabled — via
    /// `arf headless`, `arf --with-ipc`, or the `:ipc start` meta command.
    #[usage(after_long_help = "\
Quick start:
    # 1. Start a headless session (or use --with-ipc with the REPL)
    $ arf headless --ipc-eval-allow-function '+' &

    # 2. Check the session is running
    $ arf ipc list

    # 3. Evaluate R code and get structured JSON output
    $ arf ipc eval '1 + 1'

    # 4. Check session status (R version, loaded packages, etc.)
    $ arf ipc session

    # 5. Shut down when done
    $ arf ipc shutdown

Single-shot commands output JSON to stdout (pretty-printed on terminal, compact \
when piped). The attach bridge always emits newline-delimited JSON-RPC. \
Errors are written to stderr as JSON. Exit codes: \
0 = success, 2 = client-side failure (transport error or missing/unreadable \
code input), 3 = session error, 4 = protocol error.

Session discovery:
  By default, sessions are discovered from the platform cache directory.
  Set ARF_IPC_SESSIONS_DIR to explicitly override the session metadata \
directory for all IPC writers (`arf headless`, `--with-ipc`, `:ipc start`) \
and `arf ipc` readers.")]
    Ipc(ipc::IpcArgs),
    /// Run R with IPC server only (no interactive REPL)
    ///
    /// Starts R and an IPC server without the interactive console.
    /// Useful for AI agents that only need IPC access, or for
    /// CI environments where a terminal is not available.
    /// Exit with Ctrl+C or `arf ipc shutdown`.
    #[usage(after_long_help = "\
Examples:
  Start headless and evaluate R code:
    $ arf headless --ipc-eval-allow-function '+' --ipc-eval-allow-function 'Sys.time' &
    # (wait for the server to be ready)
    $ arf ipc eval '1 + 1'

  CI usage with JSON output:
    $ arf headless --json | jq -r .socket_path

  Run with logging to a file:
    $ arf headless --log-file arf.log --ipc-pid-file arf.pid

  Use a custom socket path:
    $ arf headless --ipc-bind /tmp/my-arf.sock --ipc-pid-file arf.pid \\
        --ipc-eval-allow-function 'Sys.time' &
    $ arf ipc eval --pid $(cat arf.pid) 'Sys.time()'

  Shut down a headless session:
    $ arf ipc shutdown")]
    // Boxed to keep this variant from dominating the size of the whole enum.
    Headless(Box<headless::HeadlessArgs>),
    /// R source resolution commands
    R(resolve::RArgs),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    /// Parse a full argv, including the program name.
    fn parse(argv: &[&str]) -> Result<Cli, String> {
        let words: Vec<&OsStr> = argv.iter().map(OsStr::new).collect();
        Cli::try_parse_from(&words).map_err(|error| format!("{error:?}"))
    }

    /// Render the long help page of a subcommand path without styling.
    fn help_page(subcommand_path: &[&str]) -> String {
        let mut command = Cli::command();
        for &name in subcommand_path {
            command = command
                .subcommands
                .iter()
                .find(|subcommand| subcommand.name == name)
                .expect("Subcommand not found");
        }
        without_version(
            &Cli::render_help_styled(command, true, usage_rs::help::Style::PLAIN)
                .expect("help page should render"),
        )
    }

    /// Keep snapshots stable across releases.
    fn without_version(text: &str) -> String {
        text.replace(env!("CARGO_PKG_VERSION"), "[VERSION]")
    }

    /// The portable spec documents every command, flag, choice, and
    /// completion hint in one reviewable file.
    #[test]
    fn test_usage_spec_snapshot() {
        insta::with_settings!({snapshot_path => "../snapshots"}, {
            insta::assert_snapshot!("usage_spec", without_version(&Cli::to_kdl()));
        });
    }

    #[test]
    fn test_completion_scripts_call_back_into_arf() {
        for shell in [
            completions::CompletionShell::Bash,
            completions::CompletionShell::Elvish,
            completions::CompletionShell::Fish,
            completions::CompletionShell::PowerShell,
            completions::CompletionShell::Zsh,
        ] {
            let script = Cli::completion_script(shell.into());
            assert!(
                script.contains("arf") && script.contains("__complete_word__"),
                "{shell:?} script should ask arf for candidates: {script}"
            );
        }
    }

    #[test]
    fn test_help_history_import_snapshot() {
        insta::with_settings!({snapshot_path => "../snapshots"}, {
            insta::assert_snapshot!("help_history_import", help_page(&["history", "import"]));
        });
    }

    #[test]
    fn test_help_headless_snapshot() {
        insta::with_settings!({snapshot_path => "../snapshots"}, {
            insta::assert_snapshot!("help_headless", help_page(&["headless"]));
        });
    }

    #[test]
    fn test_help_ipc_snapshot() {
        insta::with_settings!({snapshot_path => "../snapshots"}, {
            insta::assert_snapshot!("help_ipc", help_page(&["ipc"]));
        });
    }

    #[test]
    fn ipc_call_parses_json_and_independent_timeouts() {
        let cli = parse(&[
            "arf",
            "ipc",
            "call",
            "demo/add",
            "--args",
            r#"{"x":[2,3]}"#,
            "--queue-timeout",
            "5000",
            "--execution-timeout-ms",
            "1000",
            "--pid",
            "123",
        ])
        .unwrap();
        let Some(Commands::Ipc(args)) = cli.command else {
            panic!("expected ipc command");
        };
        let IpcAction::Call(crate::cli::IpcCallArgs {
            handler,
            args,
            queue_timeout,
            execution_timeout,
            pid,
        }) = args.action
        else {
            panic!("expected ipc call");
        };
        assert_eq!(handler, "demo/add");
        assert_eq!(args, r#"{"x":[2,3]}"#);
        assert_eq!(queue_timeout, Some(ipc::TimeoutMs(5000)));
        assert_eq!(execution_timeout, Some(ipc::TimeoutMs(1000)));
        assert_eq!(pid, Some(123));
    }

    #[test]
    fn test_help_history_export_snapshot() {
        insta::with_settings!({snapshot_path => "../snapshots"}, {
            insta::assert_snapshot!("help_history_export", help_page(&["history", "export"]));
        });
    }

    /// Environment values are not rendered into help, so this snapshot does
    /// not depend on the surrounding environment.
    #[test]
    fn test_help_long_snapshot() {
        insta::with_settings!({snapshot_path => "../snapshots"}, {
            insta::assert_snapshot!("help_long", help_page(&[]));
        });
    }

    #[test]
    fn test_no_r_source_overrides_flag_is_available_on_normal_cli() {
        let cli = parse(&["arf", "--no-r-source-overrides"]).unwrap();
        assert!(cli.r_source.no_r_source_overrides);
    }

    #[test]
    fn test_no_r_source_overrides_flag_is_available_on_headless_cli() {
        let cli = parse(&["arf", "headless", "--no-r-source-overrides"]).unwrap();
        let Some(Commands::Headless(args)) = cli.command else {
            panic!("expected headless command");
        };
        assert!(args.r_source.no_r_source_overrides);
    }

    #[test]
    fn test_r_resolve_subcommand_has_its_own_resolution_flags() {
        let cli = parse(&[
            "arf",
            "r",
            "resolve",
            "--r-home",
            "/tmp/r-home",
            "--no-r-source-overrides",
            "--config",
            "/tmp/arf.toml",
        ])
        .unwrap();

        let Some(Commands::R(args)) = cli.command else {
            panic!("expected r command");
        };
        let RCommand::Resolve(args) = args.command;

        assert_eq!(args.r_source.config, Some(PathBuf::from("/tmp/arf.toml")));
        assert_eq!(args.r_source.r_home, Some(PathBuf::from("/tmp/r-home")));
        assert!(args.r_source.no_r_source_overrides);
        assert!(args.r_source.r_version.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn test_config_environment_preserves_non_utf8_path() {
        use crate::app::option_scope::apply_config_environment;
        use std::os::unix::ffi::OsStringExt;

        let config_path = std::ffi::OsString::from_vec(b"/tmp/arf-\xff.toml".to_vec());

        let mut cli = parse(&["arf"]).unwrap();
        apply_config_environment(&mut cli, Some(config_path.clone()));
        assert_eq!(cli.r_source.config, Some(PathBuf::from(&config_path)));

        let mut cli = parse(&["arf", "config", "check"]).unwrap();
        apply_config_environment(&mut cli, Some(config_path.clone()));
        let Some(Commands::Config(args)) = cli.command else {
            panic!("expected config command");
        };
        let ConfigAction::Check(crate::cli::ConfigCheckArgs { config }) = args.action else {
            panic!("expected config check action");
        };
        assert_eq!(config, Some(PathBuf::from(&config_path)));
    }

    #[cfg(unix)]
    #[test]
    fn test_r_home_parser_preserves_non_utf8_command_line_path() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};

        let path = std::ffi::OsString::from_vec(b"/tmp/R-\xff".to_vec());
        let cli = Cli::try_parse_from(&[OsStr::new("arf"), OsStr::new("--r-home"), &path]).unwrap();
        assert_eq!(
            cli.r_source
                .r_home
                .as_deref()
                .unwrap()
                .as_os_str()
                .as_bytes(),
            path.as_os_str().as_bytes()
        );
    }

    #[cfg(unix)]
    #[test]
    fn test_history_dir_parser_preserves_non_utf8_command_line_path() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};

        let path = std::ffi::OsString::from_vec(b"/tmp/history-\xff".to_vec());
        let cli =
            Cli::try_parse_from(&[OsStr::new("arf"), OsStr::new("--history-dir"), &path]).unwrap();
        assert_eq!(
            cli.history
                .history_dir
                .as_deref()
                .unwrap()
                .as_os_str()
                .as_bytes(),
            path.as_os_str().as_bytes()
        );
    }

    #[cfg(windows)]
    #[test]
    fn test_r_home_parser_rejects_unpaired_surrogate_in_command_line_path() {
        use std::os::windows::ffi::OsStringExt;

        // usage-rs reads Windows arguments through UTF-8 so that it needs no
        // `unsafe`, and reports an argument with an unpaired surrogate instead
        // of accepting it. Such a path can still be given through
        // ARF_CONFIG, ARF_R_HOME or ARF_HISTORY_DIR, which arf reads as
        // `OsString`s after parsing.
        let path = std::ffi::OsString::from_wide(&[b'C' as u16, b':' as u16, 0xD800]);
        let error = Cli::try_parse_from(&[OsStr::new("arf"), OsStr::new("--r-home"), &path])
            .expect_err("an unpaired surrogate cannot be read as UTF-8");
        assert!(
            matches!(&error, usage_rs::Error::InvalidValue(invalid) if invalid.name.contains("r-home")),
            "expected an invalid --r-home value: {error:?}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn test_r_home_parser_preserves_surrogate_pair_in_command_line_path() {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};

        // U+1F600, outside the Basic Multilingual Plane, as a surrogate pair.
        let path = std::ffi::OsString::from_wide(&[b'C' as u16, b':' as u16, 0xD83D, 0xDE00]);
        let cli = Cli::try_parse_from(&[OsStr::new("arf"), OsStr::new("--r-home"), &path]).unwrap();
        assert_eq!(
            cli.r_source
                .r_home
                .as_deref()
                .unwrap()
                .as_os_str()
                .encode_wide()
                .collect::<Vec<_>>(),
            path.as_os_str().encode_wide().collect::<Vec<_>>()
        );
    }

    #[test]
    fn test_no_r_source_overrides_does_not_conflict_with_r_home() {
        assert!(parse(&["arf", "--no-r-source-overrides", "--r-home", "/tmp/r-home"]).is_ok());
    }

    #[test]
    fn test_r_home_conflicts_with_with_r_version() {
        assert!(parse(&["arf", "--r-home", "/r", "--with-r-version", "4.5"]).is_err());
    }

    #[test]
    fn test_r_provider_conflicts_with_other_explicit_sources() {
        assert!(parse(&["arf", "--r-provider", "pixi", "--r-home", "/r"]).is_err());
        assert!(parse(&["arf", "--r-provider", "pixi", "--with-r-version", "4.5"]).is_err());
    }

    #[test]
    fn test_arf_r_provider_is_normalized_for_headless() {
        let mut guard = crate::test_utils::lock_env();
        guard.unset("ARF_R_HOME");
        guard.unset("ARF_R_VERSION");
        guard.set("ARF_R_PROVIDER", "pixi");

        let mut cli = parse(&["arf", "headless"]).unwrap();
        let Some(Commands::Headless(args)) = &mut cli.command else {
            panic!("expected headless command");
        };
        let request = crate::app::option_scope::normalize_r_source_args(&mut args.r_source)
            .unwrap()
            .unwrap();
        assert_eq!(
            request.source,
            crate::app::explicit_r_source::ExplicitRSource::Provider(
                crate::app::explicit_r_source::RProvider::Pixi
            )
        );
        assert_eq!(
            args.r_source.r_provider,
            Some(crate::app::explicit_r_source::RProvider::Pixi)
        );
    }

    /// Parse `argv`, normalize its R source arguments, and return the
    /// resulting `(r_home, r_version)`.
    fn normalized_r_source(argv: &[&str]) -> (Option<PathBuf>, Option<String>) {
        let mut cli = parse(argv).unwrap();
        let args = match &mut cli.command {
            None => &mut cli.r_source,
            Some(Commands::Headless(args)) => &mut args.r_source,
            Some(Commands::R(args)) => {
                let RCommand::Resolve(args) = &mut args.command;
                &mut args.r_source
            }
            Some(_) => panic!("unexpected command in {argv:?}"),
        };
        crate::app::option_scope::normalize_r_source_args(args).unwrap();
        (args.r_home.clone(), args.r_version.clone())
    }

    #[test]
    fn test_r_source_environment_and_cli_precedence() {
        let home = |path: &str| Some(PathBuf::from(path));
        let version = |value: &str| Some(value.to_string());
        // (argv, ARF_R_HOME, ARF_R_VERSION, expected r_home, expected r_version)
        let cases = [
            // Environment values fill in the missing CLI selection.
            (
                vec!["arf"],
                Some("/env/r-home"),
                None,
                home("/env/r-home"),
                None,
            ),
            (vec!["arf"], None, Some("4.5"), None, version("4.5")),
            (
                vec!["arf", "headless"],
                Some("/env/r-home"),
                None,
                home("/env/r-home"),
                None,
            ),
            (
                vec!["arf", "r", "resolve"],
                None,
                Some("4.5"),
                None,
                version("4.5"),
            ),
            // A CLI selection wins over every environment value.
            (
                vec!["arf", "--r-home", "/cli/r-home"],
                Some("/env/r-home"),
                None,
                home("/cli/r-home"),
                None,
            ),
            (
                vec!["arf", "--with-r-version", "4.5"],
                None,
                Some("4.4"),
                None,
                version("4.5"),
            ),
            (
                vec!["arf", "--with-r-version", "4.5"],
                Some("/env/r-home"),
                None,
                None,
                version("4.5"),
            ),
            (
                vec!["arf", "headless", "--with-r-version", "4.5"],
                Some("/env/r-home"),
                None,
                None,
                version("4.5"),
            ),
            (
                vec!["arf", "r", "resolve", "--r-home", "/cli"],
                None,
                Some("4.5"),
                home("/cli"),
                None,
            ),
        ];

        let mut guard = crate::test_utils::lock_env();
        for (argv, env_home, env_version, expected_home, expected_version) in cases {
            guard.unset("ARF_R_HOME");
            guard.unset("ARF_R_VERSION");
            guard.unset("ARF_R_PROVIDER");
            if let Some(value) = env_home {
                guard.set("ARF_R_HOME", value);
            }
            if let Some(value) = env_version {
                guard.set("ARF_R_VERSION", value);
            }
            assert_eq!(
                normalized_r_source(&argv),
                (expected_home, expected_version),
                "{argv:?} with ARF_R_HOME={env_home:?} ARF_R_VERSION={env_version:?}"
            );
        }
    }
}
