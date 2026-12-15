use std::path::PathBuf;

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct HistoryArgs {
    #[usage(subcommand)]
    pub(crate) action: HistoryAction,
}

#[derive(usage_rs::Subcommands, Debug)]
pub(crate) enum HistoryAction {
    /// Display history database schema and example R code
    Schema,
    /// Import history from another source (experimental)
    ///
    /// Import command history from radian, R's native .Rhistory, or another arf database.
    /// This is an experimental feature and the format may change in future versions.
    Import(HistoryImportArgs),
    /// Copy history from the legacy default location to the current default location
    ///
    /// Reads r.db and shell.db from the legacy default history directory and imports them
    /// into the current default history directory, skipping entries that already exist.
    /// The legacy location is never modified or deleted, and rerunning is safe.
    ///
    /// This command only moves history between the two default locations. An explicit
    /// history directory (--history-dir, ARF_HISTORY_DIR, or history.mode in the config
    /// file) does not change them. Use `arf history import --from arf` for other paths.
    ///
    /// Close other running arf sessions before migrating.
    Migrate(HistoryMigrateArgs),
    /// Export history to a unified SQLite file (experimental)
    ///
    /// Export both R and shell history to a single SQLite file.
    /// This can be used as a backup or to transfer history between machines.
    Export(HistoryExportArgs),
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct HistoryImportArgs {
    /// Source format to import from
    #[usage(long, value_enum)]
    pub(crate) from: ImportSource,

    /// Path to the history file/database to import.
    /// Defaults: radian=~/.radian_history, r=.Rhistory, arf=persistent history `dir`/r.db
    #[usage(long, value_hint = usage_rs::ValueHint::FilePath)]
    pub(crate) file: Option<PathBuf>,

    /// Override hostname for imported entries.
    /// Marks entries to distinguish them from native arf history
    #[usage(long)]
    pub(crate) hostname: Option<String>,

    /// Perform a dry run without actually importing
    #[usage(long)]
    pub(crate) dry_run: bool,

    /// Import duplicate entries instead of skipping them.
    /// By default, entries that already exist in the target database
    /// are skipped (anti-join on command text and timestamp).
    #[usage(long)]
    pub(crate) import_duplicates: bool,

    /// Force unified mode for metadata-less legacy files (imports both R and shell history).
    ///
    /// Versioned arf metadata always identifies history databases and unified exports first.
    /// For metadata-less legacy files, the format is inferred by filename:
    ///   - 'r.db' or 'shell.db' → single-database mode (one history type)
    ///   - Other names (e.g., 'backup.db') → unified mode (both history types)
    ///
    /// Use this flag to force unified mode for metadata-less files even when named r.db/shell.db.
    #[usage(long)]
    pub(crate) unified: bool,

    /// Table name for R history when importing from unified export file
    #[usage(long, default = "r")]
    pub(crate) r_table: String,

    /// Table name for shell history when importing from unified export file
    #[usage(long, default = "shell")]
    pub(crate) shell_table: String,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct HistoryMigrateArgs {
    /// Show what would be migrated without changing anything
    #[usage(long)]
    pub(crate) dry_run: bool,
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct HistoryExportArgs {
    /// Path to the output SQLite file
    #[usage(long, value_hint = usage_rs::ValueHint::FilePath)]
    pub(crate) file: PathBuf,

    /// Table name for R history in the output file
    #[usage(long, default = "r")]
    pub(crate) r_table: String,

    /// Table name for shell history in the output file
    #[usage(long, default = "shell")]
    pub(crate) shell_table: String,
}

/// Source format for history import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, usage_rs::ValueEnum)]
pub(crate) enum ImportSource {
    /// radian history file (~/.radian_history)
    Radian,
    /// R native history file (.Rhistory)
    R,
    /// Another arf SQLite history database
    Arf,
}
