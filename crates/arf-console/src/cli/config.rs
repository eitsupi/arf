use std::path::PathBuf;

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct ConfigArgs {
    #[usage(subcommand)]
    pub(crate) action: ConfigAction,
}

#[derive(usage_rs::Subcommands, Debug)]
pub(crate) enum ConfigAction {
    /// Generate a default configuration file
    Init(ConfigInitArgs),
    /// Validate the configuration file
    ///
    /// Check the config file for syntax errors and report any issues.
    /// Exit code 0 means valid, non-zero means file not found or has errors.
    Check(ConfigCheckArgs),
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct ConfigInitArgs {
    /// Overwrite existing configuration file
    #[usage(long, short)]
    pub(crate) force: bool,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct ConfigCheckArgs {
    /// Path to configuration file to check (defaults to XDG config location)
    ///
    /// Env: ARF_CONFIG
    #[usage(short, long, value_hint = usage_rs::ValueHint::FilePath)]
    pub(crate) config: Option<PathBuf>,
}
