use crate::app::explicit_r_source::RProvider;
use std::path::PathBuf;

#[derive(usage_rs::Args, Debug)]
pub struct RSourceArgs {
    /// Path to configuration file
    ///
    /// Env: ARF_CONFIG
    // ARF_CONFIG is applied after parsing rather than through `env`, so that
    // only commands that load the configuration read it and the console can
    // tell an explicit --config from the environment.
    #[usage(short, long, value_hint = usage_rs::ValueHint::FilePath)]
    pub config: Option<PathBuf>,

    /// Highest-priority R source: use this explicit R_HOME path
    ///
    /// Mutually exclusive with --with-r-version and --r-provider.
    ///
    /// Takes precedence over ARF_R_HOME, ARF_R_VERSION, ARF_R_PROVIDER,
    /// r_source_overrides and startup.r_source.
    ///
    /// Config: startup.r_source
    #[usage(
        long = "r-home",
        value_hint = usage_rs::ValueHint::DirPath,
        conflicts("--with-r-version", "--r-provider")
    )]
    pub r_home: Option<PathBuf>,

    /// Highest-priority R source: use this R version via rig
    ///
    /// Accepts a rig alias (e.g. "release"), "default", a rig-assigned name,
    /// a full version ("4.4.1"), a partial version ("4.4" or "4", matching
    /// the latest release in that series), or a version range in the style
    /// Cargo and npm use ("^4.4", ">=4.3, <5.0").
    ///
    /// Requires rig. Candidates are limited to R versions rig has installed
    /// (from `rig list --json`); the version string is never passed to rig.
    ///
    /// Takes precedence over ARF_R_HOME, ARF_R_VERSION, ARF_R_PROVIDER,
    /// r_source_overrides and startup.r_source.
    ///
    /// Config: startup.r_source
    #[usage(
        long = "with-r-version",
        value_name = "R_VERSION",
        conflicts("--r-home", "--r-provider"),
        complete = super::completions::r_version_candidates
    )]
    pub r_version: Option<String>,

    /// Use R from an externally activated provider environment
    ///
    /// Currently supported: pixi, rig-project. This does not activate, synchronize, or install an environment.
    ///
    /// Takes precedence over ARF_R_HOME, ARF_R_VERSION, ARF_R_PROVIDER,
    /// r_source_overrides and startup.r_source.
    #[usage(
        long = "r-provider",
        value_enum,
        conflicts("--r-home", "--with-r-version")
    )]
    pub r_provider: Option<RProvider>,

    /// Disable experimental directory-level R source overrides
    ///
    /// This only disables r_source_overrides. An R source given by
    /// --r-home, --with-r-version, --r-provider, ARF_R_HOME, ARF_R_VERSION or
    /// ARF_R_PROVIDER still applies.
    ///
    /// Config: [experimental].r_source_overrides
    #[usage(long = "no-r-source-overrides")]
    pub no_r_source_overrides: bool,

    /// Test-support flag for reproducing a machine with no R installed
    ///
    /// Integration tests spawn the real binary as a child process, so no in-process injection
    /// point works. Using this normally breaks the fidelity of `arf r resolve`, so it is hidden.
    #[usage(long = "no-r-auto-discovery", hide)]
    pub no_r_auto_discovery: bool,
}

/// R-compatible flags that let `arf` act as a drop-in replacement for the `R` binary for vscode-R
/// and radian.
///
/// `--vanilla` is visible in short help because it is the composite flag a migrating user
/// reaches for first. The individual initialization flags (`--no-environ`, `--no-site-file`, and
/// `--no-init-file`) appear only in long help. The memory-tuning flags (`--max-connections`,
/// `--max-ppsize`, `--min-nsize`, and `--min-vsize`) are hidden from both short and long help.
#[derive(usage_rs::Args, Debug)]
pub struct RCompatArgs {
    /// Start R in vanilla mode (no init files, no save/restore)
    #[usage(long = "vanilla")]
    pub vanilla: bool,

    /// [R] Don't read the site and user environment files
    #[usage(long = "no-environ", hide_short_help)]
    pub no_environ: bool,

    /// [R] Don't read the site-wide Rprofile
    #[usage(long = "no-site-file", hide_short_help)]
    pub no_site_file: bool,

    /// [R] Don't read the user's .Rprofile
    #[usage(long = "no-init-file", hide_short_help)]
    pub no_init_file: bool,

    /// [R] Set max number of connections to N
    #[usage(long = "max-connections", hide)]
    pub max_connections: Option<u32>,

    /// [R] Set max size of protect stack to N
    #[usage(long = "max-ppsize", hide)]
    pub max_ppsize: Option<u32>,

    /// [R] Set min number of fixed size obj's ("cons cells") to N
    #[usage(long = "min-nsize", hide)]
    pub min_nsize: Option<String>,

    /// [R] Set vector heap minimum to N bytes; '4M' = 4 MegaB
    #[usage(long = "min-vsize", hide)]
    pub min_vsize: Option<String>,
}

#[derive(usage_rs::Args, Debug)]
pub struct HistoryOptions {
    /// Custom history directory (overrides the default location)
    ///
    /// R history is stored at `{dir}/r.db`. The interactive console also
    /// stores shell history at `{dir}/shell.db`.
    ///
    /// Env: ARF_HISTORY_DIR
    ///
    /// Config: history.mode = { dir = "..." }
    // ARF_HISTORY_DIR is applied after parsing rather than through `env`:
    // usage-rs reads `env` values as UTF-8 text and skips any other value,
    // which would silently fall back to the default directory.
    #[usage(
        long = "history-dir",
        value_hint = usage_rs::ValueHint::DirPath,
        hide_short_help
    )]
    pub history_dir: Option<PathBuf>,

    /// Keep history only in memory for this session (no history loaded or saved)
    ///
    /// Overrides config: history.mode = "volatile"
    #[usage(long = "no-history", hide_short_help)]
    pub no_history: bool,
}
