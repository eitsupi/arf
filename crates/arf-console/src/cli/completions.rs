use crate::external::rig;
use usage_rs::complete::{Candidate, CompleteCtx, Shell};
use usage_rs::spec::CommandArgs;

use super::Cli;
use super::shared::RSourceArgs;

/// Shells `arf completions` can generate a script for.
#[derive(usage_rs::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompletionShell {
    Bash,
    Elvish,
    Fish,
    #[usage(name = "powershell")]
    PowerShell,
    Zsh,
}

impl From<CompletionShell> for Shell {
    fn from(shell: CompletionShell) -> Self {
        match shell {
            CompletionShell::Bash => Shell::Bash,
            CompletionShell::Elvish => Shell::Elvish,
            CompletionShell::Fish => Shell::Fish,
            CompletionShell::PowerShell => Shell::PowerShell,
            CompletionShell::Zsh => Shell::Zsh,
        }
    }
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct CompletionsArgs {
    /// The shell to generate completions for
    #[usage(arg, value_enum)]
    pub(crate) shell: CompletionShell,
}

impl Cli {
    /// Print a shell completion script to stdout.
    ///
    /// The script holds no command table: on every Tab it asks the installed
    /// arf for candidates, so it stays current after arf or R is upgraded.
    pub fn print_completions(shell: CompletionShell) {
        print!("{}", Cli::completion_script(shell.into()));
    }
}

/// Candidates for `--with-r-version`, asked from rig only when that value is
/// being completed.
///
/// Returns no candidates when rig is unavailable or has no versions installed.
pub(crate) fn r_version_candidates(
    _partial: &<RSourceArgs as CommandArgs>::Partial,
    _ctx: &CompleteCtx<'_>,
) -> Vec<Candidate<'static>> {
    if rig::rig_available().is_err() {
        return Vec::new();
    }
    let Ok(versions) = rig::list_versions() else {
        return Vec::new();
    };
    if versions.is_empty() {
        return Vec::new();
    }

    let mut values = vec!["default".to_string()];
    for version in versions {
        // Add the version name (e.g., "4.5.2"), then its aliases (e.g.,
        // "release", "oldrel").
        if !values.contains(&version.name) {
            values.push(version.name);
        }
        for alias in version.aliases {
            if !values.contains(&alias) {
                values.push(alias);
            }
        }
    }
    values.into_iter().map(Candidate::new).collect()
}
