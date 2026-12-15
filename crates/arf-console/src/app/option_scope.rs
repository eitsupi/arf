//! Top-level CLI option scope and R source origin validation.

use crate::app::explicit_r_source::{
    ExplicitRSource, ExplicitRSourceRequest, explicit_r_source_request,
};
use crate::cli::{Cli, Commands, ConfigAction, ConfigCheckArgs, RCommand, RSourceArgs};
use crate::config::ConfigFileSource;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

pub(crate) fn effective_config_path(cli: &Cli) -> Option<&Path> {
    match &cli.command {
        None => cli.r_source.config.as_deref(),
        Some(Commands::History(_)) => cli.r_source.config.as_deref(),
        Some(Commands::Headless(args)) => args.r_source.config.as_deref(),
        Some(Commands::R(args)) => match &args.command {
            RCommand::Resolve(args) => args.r_source.config.as_deref(),
        },
        Some(Commands::Config(args)) => match &args.action {
            ConfigAction::Check(ConfigCheckArgs { config }) => config.as_deref(),
            ConfigAction::Init(_) => None,
        },
        Some(Commands::Completions(_) | Commands::Ipc(_)) => None,
    }
}

/// The configuration path slot of the command that loads a configuration file.
fn config_path_slot(cli: &mut Cli) -> Option<&mut Option<PathBuf>> {
    match &mut cli.command {
        None | Some(Commands::History(_)) => Some(&mut cli.r_source.config),
        Some(Commands::Headless(args)) => Some(&mut args.r_source.config),
        Some(Commands::R(args)) => match &mut args.command {
            RCommand::Resolve(args) => Some(&mut args.r_source.config),
        },
        Some(Commands::Config(args)) => match &mut args.action {
            ConfigAction::Check(ConfigCheckArgs { config }) => Some(config),
            ConfigAction::Init(_) => None,
        },
        Some(Commands::Completions(_) | Commands::Ipc(_)) => None,
    }
}

/// Fill the configuration path from `ARF_CONFIG` when the command line gave
/// none, and report where the effective path came from.
///
/// Only commands that load a configuration file read the variable, so an
/// unusable value cannot break `arf completions` or `arf ipc`.
pub(crate) fn apply_config_environment(
    cli: &mut Cli,
    environment: Option<OsString>,
) -> ConfigFileSource {
    let Some(slot) = config_path_slot(cli) else {
        return ConfigFileSource::Default;
    };
    if slot.is_some() {
        return ConfigFileSource::CommandLine;
    }
    match environment {
        Some(path) => {
            *slot = Some(PathBuf::from(path));
            ConfigFileSource::Environment
        }
        None => ConfigFileSource::Default,
    }
}

/// The history directory slot of the command that uses one.
fn history_dir_slot(cli: &mut Cli) -> Option<&mut Option<PathBuf>> {
    match &mut cli.command {
        None | Some(Commands::History(_)) => Some(&mut cli.history.history_dir),
        Some(Commands::Headless(args)) => Some(&mut args.history.history_dir),
        Some(
            Commands::Completions(_) | Commands::Config(_) | Commands::Ipc(_) | Commands::R(_),
        ) => None,
    }
}

/// Fill the history directory from `ARF_HISTORY_DIR` when the command line
/// gave none.
///
/// The value is taken as an `OsString`, so a path that is not valid Unicode
/// is kept on every platform. Only commands that use a history directory read
/// the variable, so an unusable value cannot break other commands.
pub(crate) fn apply_history_dir_environment(cli: &mut Cli, environment: Option<OsString>) {
    if let Some(slot) = history_dir_slot(cli)
        && slot.is_none()
    {
        *slot = environment.map(PathBuf::from);
    }
}

/// The history directory of the command that uses one.
pub(crate) fn effective_history_dir(cli: &Cli) -> Option<&Path> {
    match &cli.command {
        None | Some(Commands::History(_)) => cli.history.history_dir.as_deref(),
        Some(Commands::Headless(args)) => args.history.history_dir.as_deref(),
        Some(
            Commands::Completions(_) | Commands::Config(_) | Commands::Ipc(_) | Commands::R(_),
        ) => None,
    }
}

pub(crate) fn normalize_r_source_args(
    args: &mut RSourceArgs,
) -> Result<Option<ExplicitRSourceRequest>, crate::app::explicit_r_source::ExplicitRSourceError> {
    let has_cli_selection =
        args.r_home.is_some() || args.r_version.is_some() || args.r_provider.is_some();
    let (env_home, env_version, env_provider) = if !has_cli_selection {
        (
            std::env::var_os("ARF_R_HOME"),
            std::env::var_os("ARF_R_VERSION"),
            std::env::var_os("ARF_R_PROVIDER"),
        )
    } else {
        // A CLI request takes precedence over every R source environment value.
        // Do not even parse inherited values that cannot affect this invocation.
        (None, None, None)
    };
    let request = explicit_r_source_request(
        args.r_home.clone(),
        args.r_version.clone(),
        args.r_provider,
        env_home,
        env_version,
        env_provider,
    )?;
    if let Some(request) = &request {
        match &request.source {
            ExplicitRSource::Home(path) => args.r_home = Some(path.clone()),
            ExplicitRSource::Version(version) => args.r_version = Some(version.clone()),
            ExplicitRSource::Provider(provider) => args.r_provider = Some(*provider),
        }
    }
    Ok(request)
}

/// Reject a top-level option given before a subcommand that does not use it.
///
/// Runs after a successful parse, so `argv` (without the program name) is
/// known to be valid. It rescans `argv` only up to the first subcommand, and
/// to the end only when an option was given before one. Values from the
/// environment are not command-line words, so they are never rejected here.
pub(crate) fn validate_top_level_scope(argv: &[OsString]) -> Result<(), ScopeError> {
    let words: Vec<&OsStr> = argv.iter().map(OsString::as_os_str).collect();
    let mut parser = usage_rs::Parser::new(Cli::command(), &words);
    let mut before_subcommand = Vec::new();
    let mut path: Vec<&'static usage_rs::Command<'static>> = Vec::new();
    while let Some(Ok(event)) = parser.next_event() {
        match event {
            usage_rs::Event::Command(command) => {
                if before_subcommand.is_empty() {
                    return Ok(());
                }
                path.push(command);
            }
            usage_rs::Event::Flag { flag, .. } if path.is_empty() => {
                // -e/-f with a subcommand has its own error in main.
                if let Some(long) = flag
                    .longs
                    .first()
                    .filter(|long| !matches!(**long, "eval" | "file"))
                {
                    before_subcommand.push(*long);
                }
            }
            _ => {}
        }
    }

    let names: Vec<&str> = path.iter().map(|command| command.name).collect();
    for long in before_subcommand {
        if is_history_option_allowed(&names, long) {
            continue;
        }
        return Err(ScopeError {
            long,
            path: names.join(" "),
            subcommand_accepts: path
                .iter()
                .any(|command| command.flags.iter().any(|flag| flag.longs.contains(&long))),
        });
    }
    Ok(())
}

/// A top-level option given before a subcommand that does not use it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ScopeError {
    long: &'static str,
    path: String,
    subcommand_accepts: bool,
}

impl ScopeError {
    /// The subcommand path the option was given before.
    pub(crate) fn path(&self) -> &str {
        &self.path
    }
}

impl std::fmt::Display for ScopeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            long,
            path,
            subcommand_accepts,
        } = self;
        if *subcommand_accepts {
            write!(
                f,
                "'--{long}' was given before the '{path}' subcommand, where it has no effect\n\n  tip: place it after the subcommand instead:\n       arf {path} --{long}"
            )
        } else {
            write!(
                f,
                "'--{long}' is not used by the '{path}' subcommand\n\n  tip: it applies to the interactive console, which takes no subcommand:\n       arf --{long}"
            )
        }
    }
}

fn is_history_option_allowed(path: &[&str], long: &str) -> bool {
    // History subcommands opt in only to options they consume; `--no-history` remains session-only.
    matches!(long, "config" | "history-dir")
        && path.len() == 2
        && path[0] == "history"
        && matches!(path[1], "import" | "export" | "schema" | "migrate")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Cli;

    fn parse(argv: &[&str]) -> Cli {
        let words: Vec<&OsStr> = argv.iter().map(OsStr::new).collect();
        Cli::try_parse_from(&words).unwrap()
    }

    fn scope(argv: &[&str]) -> Result<(), ScopeError> {
        let words: Vec<OsString> = argv.iter().skip(1).map(OsString::from).collect();
        validate_top_level_scope(&words)
    }

    #[test]
    fn config_environment_is_applied_only_without_a_command_line_path() {
        let mut cli = parse(&["arf"]);
        assert_eq!(
            apply_config_environment(&mut cli, None),
            ConfigFileSource::Default
        );
        assert_eq!(cli.r_source.config, None);

        let mut cli = parse(&["arf"]);
        assert_eq!(
            apply_config_environment(&mut cli, Some("/same/config.toml".into())),
            ConfigFileSource::Environment
        );
        assert_eq!(cli.r_source.config, Some("/same/config.toml".into()));

        let mut cli = parse(&["arf", "--config", "/same/config.toml"]);
        assert_eq!(
            apply_config_environment(&mut cli, Some("/env/config.toml".into())),
            ConfigFileSource::CommandLine
        );
        assert_eq!(cli.r_source.config, Some("/same/config.toml".into()));

        let mut cli = parse(&["arf", "ipc", "list"]);
        assert_eq!(
            apply_config_environment(&mut cli, Some("".into())),
            ConfigFileSource::Default
        );
        assert_eq!(cli.r_source.config, None);
    }

    #[test]
    fn history_dir_environment_is_applied_only_without_a_command_line_path() {
        let mut cli = parse(&["arf"]);
        apply_history_dir_environment(&mut cli, Some("/env/history".into()));
        assert_eq!(effective_history_dir(&cli), Some(Path::new("/env/history")));

        let mut cli = parse(&["arf", "headless"]);
        apply_history_dir_environment(&mut cli, Some("/env/history".into()));
        assert_eq!(effective_history_dir(&cli), Some(Path::new("/env/history")));

        let mut cli = parse(&["arf", "headless", "--history-dir", "/cli/history"]);
        apply_history_dir_environment(&mut cli, Some("/env/history".into()));
        assert_eq!(effective_history_dir(&cli), Some(Path::new("/cli/history")));

        let mut cli = parse(&["arf", "history", "schema"]);
        apply_history_dir_environment(&mut cli, None);
        assert_eq!(effective_history_dir(&cli), None);

        let mut cli = parse(&["arf", "completions", "fish"]);
        apply_history_dir_environment(&mut cli, Some("".into()));
        assert_eq!(cli.history.history_dir, None);
    }

    #[cfg(unix)]
    #[test]
    fn history_dir_environment_preserves_non_utf8_path() {
        use std::os::unix::ffi::OsStringExt;

        let path = OsString::from_vec(b"/tmp/history-\xff".to_vec());
        let mut cli = parse(&["arf", "history", "schema"]);
        apply_history_dir_environment(&mut cli, Some(path.clone()));
        assert_eq!(effective_history_dir(&cli), Some(Path::new(&path)));
    }

    #[cfg(windows)]
    #[test]
    fn history_dir_environment_preserves_unpaired_surrogate() {
        use std::os::windows::ffi::OsStringExt;

        // Unlike a command-line value, an environment value reaches arf as an
        // `OsString`, so a path with an unpaired surrogate is kept.
        let path = OsString::from_wide(&[b'C' as u16, b':' as u16, 0xD800]);
        let mut cli = parse(&["arf", "history", "schema"]);
        apply_history_dir_environment(&mut cli, Some(path.clone()));
        assert_eq!(effective_history_dir(&cli), Some(Path::new(&path)));
    }

    #[test]
    fn options_after_the_subcommand_are_not_scanned() {
        let argv = ["arf", "headless", "--quiet", "--config", "x"];
        assert_eq!(scope(&argv), Ok(()));
    }

    #[test]
    fn misplaced_options_name_the_canonical_long_and_the_subcommand() {
        let argv = ["arf", "--silent", "ipc", "r-help", "search"];
        let error = scope(&argv).unwrap_err();
        assert_eq!(error.path(), "ipc r-help search");
        assert!(error.to_string().starts_with("'--quiet' is not used by"));

        let argv = ["arf", "-q", "headless"];
        let error = scope(&argv).unwrap_err();
        assert!(error.to_string().contains("arf headless --quiet"));
    }

    #[test]
    fn history_commands_accept_their_top_level_options() {
        for action in ["import", "export", "schema", "migrate"] {
            let mut argv = vec![
                "arf",
                "--config",
                "c",
                "--history-dir",
                "h",
                "history",
                action,
            ];
            if action == "import" {
                argv.extend(["--from", "r"]);
            }
            if action == "export" {
                argv.extend(["--file", "out.db"]);
            }
            assert_eq!(scope(&argv), Ok(()), "{argv:?}");
        }
    }
}
