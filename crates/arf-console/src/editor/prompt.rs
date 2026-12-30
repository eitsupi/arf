//! Prompt formatting with placeholder expansion.
//!
//! Supports the following placeholders in prompt format strings:
//! - `{version}` - R version (e.g., "4.4.0")
//! - `{time}` - Local time at the start of input
//! - `{cwd}` - Current working directory (full path)
//! - `{cwd_short}` - Current working directory (basename only)
//! - `{shell}` - Shell name from $SHELL (e.g., "bash", "zsh")
//! - `{status}` - Command status indicator (success/error)
//! - `{duration}` - Command execution time (e.g., "5s", "1m30s")
//!
//! Note: `{status}` and `{duration}` are expanded in `PromptRuntimeConfig::build_main_prompt()`,
//! not here, because they require runtime state.
//!
//! Note: Vi mode indicator is handled separately via `render_prompt_indicator()`,
//! not as a placeholder. See `[prompt.vi.symbol]` in config.

use std::env;
use std::path::Path;

/// Prompt formatter that expands placeholders.
#[derive(Debug, Clone)]
pub struct PromptFormatter {
    /// Cached R version string (e.g., "4.4.0").
    r_version: String,
    /// Cached shell name from $SHELL (e.g., "bash", "zsh").
    shell_name: String,
    time: crate::config::PromptTimeConfig,
}

impl PromptFormatter {
    /// Create a new prompt formatter.
    ///
    /// Caches static values (R version, shell name) at creation time.
    pub fn new(time: crate::config::PromptTimeConfig) -> Self {
        let r_version = get_r_version();
        let shell_name = get_shell_name();
        Self {
            r_version,
            shell_name,
            time,
        }
    }

    /// Capture one local time for both parts of a single input prompt.
    pub fn format_pair(&self, main: &str, continuation: &str) -> (String, String) {
        self.format_pair_with(main, continuation, jiff::ZonedDateTime::now)
    }

    fn format_pair_with(
        &self,
        main: &str,
        continuation: &str,
        now: impl FnOnce() -> jiff::ZonedDateTime,
    ) -> (String, String) {
        let time = (main.contains("{time}") || continuation.contains("{time}"))
            .then(|| self.time.format_at(&now()));
        let expand = |template: &str| match &time {
            Some(time) => template
                .split("{time}")
                .map(|part| self.expand(part))
                .collect::<Vec<_>>()
                .join(time),
            None => self.expand(template),
        };
        (expand(main), expand(continuation))
    }

    /// Expand placeholders in the format string.
    ///
    /// # Placeholders
    ///
    /// - `{time}` - Local time
    /// - `{version}` - R version (e.g., "4.4.0")
    /// - `{cwd}` - Current working directory (full path)
    /// - `{cwd_short}` - Current working directory (basename only)
    /// - `{shell}` - Shell name from $SHELL (e.g., "bash", "zsh")
    pub fn format(&self, template: &str) -> String {
        self.format_pair(template, "").0
    }

    fn expand(&self, template: &str) -> String {
        let mut result = template.to_string();

        // Static placeholders (cached)
        result = result.replace("{version}", &self.r_version);
        result = result.replace("{shell}", &self.shell_name);

        // Dynamic placeholders (computed each time)
        if result.contains("{cwd}") || result.contains("{cwd_short}") {
            let cwd = get_cwd();
            let cwd_short = get_cwd_short(&cwd);
            result = result.replace("{cwd}", &cwd);
            result = result.replace("{cwd_short}", &cwd_short);
        }

        result
    }
}

impl Default for PromptFormatter {
    fn default() -> Self {
        Self::new(Default::default())
    }
}

/// Get R version string (e.g., "4.4.0").
pub fn get_r_version() -> String {
    if arf_libr::r_library().is_err() {
        return String::new();
    }

    // Evaluate paste0(R.version$major, ".", R.version$minor)
    // Use invisible() to suppress console output
    match arf_harp::eval_string(r#"invisible(paste0(R.version$major, ".", R.version$minor))"#) {
        Ok(result) => extract_string(result.sexp()).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

/// Extract a string from an R SEXP.
fn extract_string(sexp: arf_libr::SEXP) -> Option<String> {
    let lib = arf_libr::r_library().ok()?;
    unsafe {
        if (lib.rf_isstring)(sexp) == 0 || (lib.rf_length)(sexp) == 0 {
            return None;
        }
        let elt = (lib.string_elt)(sexp, 0);
        let cstr = (lib.r_charsxp)(elt);
        if cstr.is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr(cstr)
            .to_str()
            .ok()
            .map(|s| s.to_string())
    }
}

/// Get the current working directory.
fn get_cwd() -> String {
    env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "?".to_string())
}

/// Get the short form of the current working directory (basename).
fn get_cwd_short(cwd: &str) -> String {
    Path::new(cwd)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(cwd)
        .to_string()
}

/// Get the shell name for shell mode prompt display.
///
/// On Unix: Extracts the basename from $SHELL (e.g., "/bin/bash" -> "bash").
/// On Windows: Returns "cmd" since shell mode uses cmd.exe.
fn get_shell_name() -> String {
    #[cfg(windows)]
    {
        // Shell mode on Windows uses cmd.exe (see execute_shell_command in repl.rs)
        "cmd".to_string()
    }
    #[cfg(not(windows))]
    {
        env::var("SHELL")
            .ok()
            .and_then(|shell_path| {
                Path::new(&shell_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_else(|| "sh".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_is_shared_per_input_and_refreshed_for_the_next() {
        let mut formatter = PromptFormatter {
            time: Default::default(),
            r_version: "4.4.0".into(),
            shell_name: "bash".into(),
        };
        let first = || "2026-01-01T09:08:07Z[UTC]".parse().unwrap();
        let next = || "2026-01-01T09:09:00Z[UTC]".parse().unwrap();
        assert_eq!(
            formatter.format_pair_with("{time} {time}", "{time}", first),
            ("09:08:07 09:08:07".into(), "09:08:07".into())
        );
        formatter.time.format = "%H:%M".into();
        assert_eq!(formatter.format_pair_with(">", "{time}", next).1, "09:09");
        formatter.time.format = "%".into();
        assert_eq!(
            formatter.format_pair_with("{time}", "", first).0,
            "09:08:07"
        );
        formatter.format_pair_with(">", "+", || panic!("unused clock"));
    }

    #[test]
    fn test_no_placeholders() {
        let formatter = PromptFormatter {
            time: Default::default(),
            r_version: "4.4.0".to_string(),
            shell_name: "bash".to_string(),
        };

        // Default prompt should remain unchanged
        assert_eq!(formatter.format("r> "), "r> ");
        assert_eq!(formatter.format("+  "), "+  ");
    }

    #[test]
    fn test_version_placeholder() {
        let formatter = PromptFormatter {
            time: Default::default(),
            r_version: "4.4.0".to_string(),
            shell_name: "bash".to_string(),
        };

        assert_eq!(formatter.format("R {version}> "), "R 4.4.0> ");
        assert_eq!(formatter.format("[{version}] r> "), "[4.4.0] r> ");
    }

    #[test]
    fn test_cwd_placeholders() {
        let formatter = PromptFormatter {
            time: Default::default(),
            r_version: "4.4.0".to_string(),
            shell_name: "bash".to_string(),
        };

        // These will use actual cwd, just check they don't panic
        let result = formatter.format("{cwd}> ");
        assert!(result.ends_with("> "));

        let result = formatter.format("{cwd_short}> ");
        assert!(result.ends_with("> "));
    }

    #[test]
    fn test_shell_placeholder() {
        let formatter = PromptFormatter {
            time: Default::default(),
            r_version: "4.4.0".to_string(),
            shell_name: "zsh".to_string(),
        };

        assert_eq!(formatter.format("[{shell}] $ "), "[zsh] $ ");
        assert_eq!(formatter.format("{shell}> "), "zsh> ");
    }
}
