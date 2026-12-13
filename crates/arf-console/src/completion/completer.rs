//! R code completion for reedline.
//!
//! This module re-exports [`MetaCommandCompleter`] from `meta` and provides
//! [`CombinedCompleter`] which dispatches to the appropriate sub-completer.

use super::r_completer::RCompleter;
use arf_harp::completion::{StaticExportsPolicy, StaticFormalsPolicy};
use reedline::{Completer, CompletionResult};

// Re-export so external code can keep using `crate::completion::completer::MetaCommandCompleter`.
pub use super::meta::MetaCommandCompleter;

/// Combined completer that delegates to the appropriate completer.
pub struct CombinedCompleter {
    r_completer: RCompleter,
    meta_completer: MetaCommandCompleter,
}

impl CombinedCompleter {
    /// Create a new CombinedCompleter with default settings (50ms timeout, 100ms debounce, 50 function check limit).
    pub fn new() -> Self {
        Self::with_settings(50, 100, 50)
    }

    /// Create a new CombinedCompleter with custom settings.
    pub fn with_settings(timeout_ms: u64, debounce_ms: u64, auto_paren_limit: usize) -> Self {
        Self::with_settings_and_rig(timeout_ms, debounce_ms, auto_paren_limit, true)
    }

    /// Create a new CombinedCompleter with custom settings and rig availability.
    ///
    /// When `switch_available` is false, the `:switch` command is excluded from completion.
    pub fn with_settings_and_rig(
        timeout_ms: u64,
        debounce_ms: u64,
        auto_paren_limit: usize,
        switch_available: bool,
    ) -> Self {
        Self::with_settings_full(
            timeout_ms,
            debounce_ms,
            auto_paren_limit,
            switch_available,
            false,
            vec!["library".to_string(), "require".to_string()],
        )
    }

    /// Create a new CombinedCompleter with all settings.
    pub fn with_settings_full(
        timeout_ms: u64,
        debounce_ms: u64,
        auto_paren_limit: usize,
        switch_available: bool,
        fuzzy_namespace: bool,
        package_functions: Vec<String>,
    ) -> Self {
        Self::with_settings_full_and_static_formals(
            timeout_ms,
            debounce_ms,
            auto_paren_limit,
            switch_available,
            fuzzy_namespace,
            package_functions,
            StaticFormalsPolicy::off(),
        )
    }

    /// Use installed package metadata for `pkg::` candidates as `policy` allows.
    pub fn with_static_exports(mut self, policy: StaticExportsPolicy) -> Self {
        self.r_completer = self.r_completer.with_static_exports(policy);
        self
    }

    /// Create a completer with all settings, including static formal policy.
    pub fn with_settings_full_and_static_formals(
        timeout_ms: u64,
        debounce_ms: u64,
        auto_paren_limit: usize,
        switch_available: bool,
        fuzzy_namespace: bool,
        package_functions: Vec<String>,
        static_formals: StaticFormalsPolicy,
    ) -> Self {
        // Build exclusion list: always exclude `:r` in R mode
        let mut exclusions: Vec<&'static str> = vec!["r"];

        // Exclude `:switch` when it cannot select another R version
        if !switch_available {
            exclusions.push("switch");
        }

        CombinedCompleter {
            r_completer: RCompleter::with_settings_full_and_static_formals(
                timeout_ms,
                debounce_ms,
                auto_paren_limit,
                fuzzy_namespace,
                package_functions,
                static_formals,
            ),
            meta_completer: MetaCommandCompleter::with_exclusions(exclusions),
        }
    }
}

impl Default for CombinedCompleter {
    fn default() -> Self {
        Self::new()
    }
}

impl Completer for CombinedCompleter {
    fn complete(&mut self, line: &str, pos: usize) -> CompletionResult {
        // Both sub-completers are synchronous, so their result can be handed
        // straight through; rebuilding it would only copy the shared list.
        if line.trim_start().starts_with(':') {
            self.meta_completer.complete(line, pos)
        } else {
            self.r_completer.complete(line, pos)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_combined_completer_delegates_to_meta() {
        let mut completer = CombinedCompleter::new();
        let suggestions = completer.complete(":rep", 4);
        let suggestions = suggestions.suggestions();
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].value, "reprex");
    }

    #[test]
    fn test_combined_completer_with_leading_whitespace() {
        let mut completer = CombinedCompleter::new();
        let suggestions = completer.complete("  :rep", 6);
        let suggestions = suggestions.suggestions();
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].value, "reprex");
    }

    #[test]
    fn test_combined_completer_excludes_r_command() {
        // CombinedCompleter is used in R mode, so `:r` should be excluded
        let mut completer = CombinedCompleter::new();
        let suggestions = completer.complete(":", 1);
        let suggestions = suggestions.suggestions();
        let values: Vec<&str> = suggestions.iter().map(|s| s.value.as_str()).collect();
        assert!(
            !values.contains(&"r"),
            "`:r` should be excluded in CombinedCompleter (R mode)"
        );
        assert!(
            values.contains(&"shell"),
            "`:shell` should be present in R mode"
        );
    }
}
