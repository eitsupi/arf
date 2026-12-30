//! Config loading helpers shared across the REPL, headless, and script paths.

use crate::cli::Cli;
use crate::config::{
    Config, ConfigLoadError, ConfigLoadProvenance, ConfigStatus, config_file_path, load_config,
    load_config_from_path, load_config_from_path_with_provenance, mask_home_path,
};

/// A user-facing startup diagnostic and its optional log entry.
#[derive(Debug)]
pub(crate) struct StartupDiagnostic {
    message: String,
    log_message: Option<String>,
}

impl StartupDiagnostic {
    pub(crate) fn user_warning(message: String) -> Self {
        Self {
            message,
            log_message: None,
        }
    }

    fn emit(self) {
        eprintln!("{}", self.message);
        if let Some(message) = self.log_message {
            log::warn!("{message}");
        }
    }
}

/// Result of loading startup configuration, with diagnostics held until the
/// caller has crossed any process re-exec boundary.
#[derive(Debug)]
pub(crate) struct ConfigLoadReport {
    pub(crate) config: Config,
    pub(crate) config_path: Option<std::path::PathBuf>,
    pub(crate) status: ConfigStatus,
    pub(crate) diagnostics: Vec<StartupDiagnostic>,
}

pub(crate) fn report_startup_diagnostics(diagnostics: Vec<StartupDiagnostic>) {
    for diagnostic in diagnostics {
        diagnostic.emit();
    }
}

/// Keep diagnostics pending on successful R setup, but report them before
/// returning a setup error that cannot reach the loader re-exec barrier.
pub(crate) fn report_diagnostics_on_setup_error<T, E>(
    result: Result<T, E>,
    diagnostics: Vec<StartupDiagnostic>,
    report: impl FnOnce(Vec<StartupDiagnostic>),
) -> Result<(T, Vec<StartupDiagnostic>), E> {
    match result {
        Ok(value) => Ok((value, diagnostics)),
        Err(error) => {
            report(diagnostics);
            Err(error)
        }
    }
}

/// A config load warning with stable machine-readable classification.
#[derive(Debug)]
pub(crate) struct ConfigLoadWarning {
    pub(crate) code: &'static str,
    pub(crate) message: String,
    pub(crate) path: std::path::PathBuf,
}

/// Load configuration with fallback to defaults on error.
///
/// Holds user-visible warnings for the caller to report after loader re-exec.
pub(crate) fn load_config_with_fallback(cli: &Cli) -> ConfigLoadReport {
    let (result, config_path) = if let Some(path) = &cli.r_source.config {
        (load_config_from_path(path), Some(path.clone()))
    } else {
        let default_path = config_file_path();
        (load_config(), default_path)
    };

    match result {
        Ok(mut config) => {
            let mut diagnostics: Vec<_> = config
                .history_migration_warning
                .take()
                .map(|warning| StartupDiagnostic::user_warning(format!("Warning: {warning}")))
                .into_iter()
                .collect();
            let time = &mut config.prompt.time;
            if time.format != crate::config::PromptTimeConfig::DEFAULT_FORMAT
                && jiff::fmt::strtime::format(&time.format, &jiff::ZonedDateTime::now()).is_err()
            {
                *time = Default::default();
                diagnostics.push(StartupDiagnostic::user_warning(format!(
                    "Warning: Invalid prompt.time.format. Using {}.",
                    time.format
                )));
            }
            ConfigLoadReport {
                config,
                config_path,
                status: ConfigStatus::Ok,
                diagnostics,
            }
        }
        Err(e) => {
            let (raw_path, masked_path, source_msg, status) = match &e {
                ConfigLoadError::Read { path, source } => (
                    path.display().to_string(),
                    mask_home_path(path),
                    source.to_string(),
                    ConfigStatus::ReadError,
                ),
                ConfigLoadError::Parse { path, source } => (
                    path.display().to_string(),
                    mask_home_path(path),
                    source.to_string(),
                    ConfigStatus::ParseError,
                ),
                ConfigLoadError::Validation { path, message } => (
                    path.display().to_string(),
                    mask_home_path(path),
                    message.clone(),
                    ConfigStatus::ParseError,
                ),
            };
            ConfigLoadReport {
                config: Config::default(),
                config_path,
                status,
                diagnostics: vec![StartupDiagnostic {
                    message: format!(
                        "Warning: Failed to load config from {}: {}\n         Using default configuration. Run `arf config check` to see details.",
                        masked_path, source_msg
                    ),
                    // Keep the unmasked path in the diagnostic log for debugging.
                    log_message: Some(format!(
                        "Config load error for {}: {}",
                        raw_path, source_msg
                    )),
                }],
            }
        }
    }
}

/// Load config for a startup path that may re-exec before reporting warnings.
pub(crate) fn load_config_for_startup(
    config_path: Option<&std::path::PathBuf>,
) -> (Config, Vec<StartupDiagnostic>) {
    let result = if let Some(path) = config_path {
        load_config_from_path(path)
    } else {
        load_config()
    };
    match result {
        Ok(mut config) => {
            let diagnostics = config
                .history_migration_warning
                .take()
                .map(|warning| StartupDiagnostic {
                    message: format!("Warning: {warning}"),
                    log_message: None,
                })
                .into_iter()
                .collect();
            (config, diagnostics)
        }
        Err(e) => {
            let (path_display, source_msg) = match &e {
                ConfigLoadError::Read { path, source } => {
                    (mask_home_path(path), source.to_string())
                }
                ConfigLoadError::Parse { path, source } => {
                    (mask_home_path(path), source.to_string())
                }
                ConfigLoadError::Validation { path, message } => {
                    (mask_home_path(path), message.clone())
                }
            };
            (
                Config::default(),
                vec![StartupDiagnostic {
                    message: format!(
                        "Warning: Failed to load config from {}: {}\n         Using default configuration.",
                        path_display, source_msg
                    ),
                    log_message: None,
                }],
            )
        }
    }
}

/// Load config with a warning on error, falling back to defaults.
///
/// Used by subcommands (such as history) where config loading is not the
/// primary operation but errors should still be visible.
pub(crate) fn load_config_or_warn(config_path: Option<&std::path::PathBuf>) -> Config {
    let (config, diagnostics) = load_config_for_startup(config_path);
    report_startup_diagnostics(diagnostics);
    config
}

/// Load config, collecting warnings into a buffer instead of printing to stderr.
///
/// Used by headless JSON output. The resolve command uses
/// `load_config_collecting_diagnostics` to preserve the error classification.
pub(crate) fn load_config_collecting_warnings(
    config_path: Option<&std::path::PathBuf>,
    warnings: &mut Vec<String>,
) -> (Config, Option<ConfigLoadProvenance>) {
    let path = config_path.cloned().or_else(config_file_path);
    let result = if config_path.is_none() && path.as_ref().is_some_and(|path| !path.exists()) {
        Ok((Config::default(), None))
    } else if let Some(path) = path.as_deref() {
        load_config_from_path_with_provenance(path)
    } else {
        Ok((Config::default(), None))
    };
    match result {
        Ok((mut config, provenance)) => {
            if let Some(warning) = config.history_migration_warning.take() {
                warnings.push(warning);
            }
            (config, provenance)
        }
        Err(e) => {
            let (path_display, source_msg) = match &e {
                ConfigLoadError::Read { path, source } => {
                    (mask_home_path(path), source.to_string())
                }
                ConfigLoadError::Parse { path, source } => {
                    (mask_home_path(path), source.to_string())
                }
                ConfigLoadError::Validation { path, message } => {
                    (mask_home_path(path), message.clone())
                }
            };
            warnings.push(format!(
                "Failed to load config from {path_display}: {source_msg}. Using default configuration."
            ));
            (Config::default(), None)
        }
    }
}

/// Load config with the same defaults fallback as normal startup, preserving
/// the config error kind for machine-facing diagnostics.
pub(crate) fn load_config_collecting_diagnostics(
    config_path: Option<&std::path::PathBuf>,
    warnings: &mut Vec<ConfigLoadWarning>,
) -> (Config, Option<ConfigLoadProvenance>) {
    let path = config_path.cloned().or_else(config_file_path);
    let result = if let Some(path) = path.as_deref() {
        load_config_from_path_with_provenance(path)
    } else {
        Ok((Config::default(), None))
    };

    match result {
        Ok((mut config, provenance)) => {
            let warning = config.history_migration_warning.take();
            if let (Some(warning), Some(provenance)) = (&warning, provenance.as_ref()) {
                log::warn!("{warning}");
                warnings.push(ConfigLoadWarning {
                    code: "config.history_disabled_deprecated",
                    message: warning.clone(),
                    path: provenance.path.clone(),
                });
            }
            let provenance = provenance.map(|mut provenance| {
                provenance.history_migration_warning = warning;
                provenance
            });
            (config, provenance)
        }
        Err(error) => {
            let (code, path, message) = match error {
                ConfigLoadError::Read { path, source } => {
                    ("config.read_failed", path, source.to_string())
                }
                ConfigLoadError::Parse { path, source } => {
                    ("config.parse_failed", path, source.to_string())
                }
                ConfigLoadError::Validation { path, message } => {
                    ("config.parse_failed", path, message)
                }
            };
            warnings.push(ConfigLoadWarning {
                code,
                message: format!(
                    "Failed to load config from {}: {}. Using default configuration.",
                    path.display(),
                    message
                ),
                path,
            });
            (Config::default(), None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_error_reports_pending_diagnostics_once() {
        let mut reported = None;
        let result = report_diagnostics_on_setup_error(
            Err::<(), _>("R setup failed"),
            vec![StartupDiagnostic::user_warning("Warning: pending".into())],
            |diagnostics| reported = Some(diagnostics),
        );

        assert!(matches!(result, Err("R setup failed")));
        let diagnostics = reported.expect("diagnostics should be reported on setup error");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].message, "Warning: pending");
    }

    #[test]
    fn successful_r_setup_keeps_diagnostics_pending() {
        let mut reported = false;
        let (value, diagnostics) = report_diagnostics_on_setup_error(
            Ok::<_, &str>(42),
            vec![StartupDiagnostic::user_warning("Warning: pending".into())],
            |_| reported = true,
        )
        .unwrap();

        assert_eq!(value, 42);
        assert_eq!(diagnostics.len(), 1);
        assert!(!reported);
    }

    #[test]
    fn startup_config_load_holds_deprecation_warning_for_the_caller() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("arf.toml");
        std::fs::write(&path, "[history]\ndisabled = true\n").unwrap();

        let (config, diagnostics) = load_config_for_startup(Some(&path));

        assert!(matches!(
            config.history.mode,
            crate::config::HistoryMode::Volatile
        ));
        assert_eq!(diagnostics.len(), 1);
        assert!(
            diagnostics[0]
                .message
                .starts_with("Warning: Config key history.disabled")
        );
        assert!(diagnostics[0].log_message.is_none());
    }

    #[test]
    fn legacy_r_source_type_tag_warns_and_falls_back_to_default_config() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("arf.toml");
        std::fs::write(
            &path,
            r#"
[experimental]
r_source_overrides = [{ type = "pixi" }]
"#,
        )
        .unwrap();

        let (config, diagnostics) = load_config_for_startup(Some(&path));

        assert!(config.experimental.r_source_overrides.is_empty());
        assert_eq!(diagnostics.len(), 1);
        let warning = diagnostics[0]
            .message
            .replace(&mask_home_path(&path), "<CONFIG>");
        insta::assert_snapshot!(warning, @r###"
Warning: Failed to load config from <CONFIG>: experimental.r_source_overrides entries now use `provider` instead of `type`; update each entry before starting arf
         Using default configuration.
"###);
    }

    #[test]
    fn invalid_prompt_time_warns_once_and_preserves_other_settings() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("arf.toml");
        std::fs::write(
            &path,
            "prompt.format = '[{time}] '\nprompt.time.format = '%'",
        )
        .unwrap();
        let cli =
            Cli::try_parse_from(&["arf".as_ref(), "--config".as_ref(), path.as_os_str()]).unwrap();
        let report = load_config_with_fallback(&cli);
        assert_eq!(report.config.prompt.format, "[{time}] ");
        assert_eq!(report.config.prompt.time.format, "%H:%M:%S");
        assert_eq!(report.diagnostics.len(), 1);
        assert!(report.diagnostics[0].message.contains("prompt.time.format"));
    }

    #[test]
    fn interactive_config_load_holds_deprecation_warning_for_the_caller() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("arf.toml");
        std::fs::write(&path, "[history]\ndisabled = true\n").unwrap();
        let cli = Cli::try_parse_from(&[
            std::ffi::OsStr::new("arf"),
            std::ffi::OsStr::new("--config"),
            path.as_os_str(),
        ])
        .unwrap();

        let report = load_config_with_fallback(&cli);

        assert_eq!(report.status, ConfigStatus::Ok);
        assert_eq!(report.diagnostics.len(), 1);
        assert!(
            report.diagnostics[0]
                .message
                .starts_with("Warning: Config key history.disabled")
        );
        assert!(report.diagnostics[0].log_message.is_none());
    }

    #[test]
    fn deprecated_history_disabled_is_collected_for_headless_output() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("arf.toml");
        std::fs::write(&path, "[history]\ndisabled = true\n").unwrap();
        let mut warnings = Vec::new();
        let (config, _) = load_config_collecting_warnings(Some(&path), &mut warnings);

        assert!(matches!(
            config.history.mode,
            crate::config::HistoryMode::Volatile
        ));
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains(r#"history.mode = "volatile""#));
    }

    #[test]
    fn deprecated_history_disabled_has_a_stable_diagnostic_code() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("arf.toml");
        std::fs::write(&path, "[history]\ndisabled = false\n").unwrap();
        let mut warnings = Vec::new();
        let (_, provenance) = load_config_collecting_diagnostics(Some(&path), &mut warnings);

        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, "config.history_disabled_deprecated");
        assert!(
            provenance
                .unwrap()
                .history_migration_warning
                .unwrap()
                .contains("persistent")
        );
    }
}
