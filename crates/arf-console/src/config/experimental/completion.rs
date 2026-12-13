//! Experimental completion settings for R code and shell mode.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Configuration for shell mode completion.
///
/// Controls what is suggested when Tab is pressed in shell mode.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ShellCompletionConfig {
    /// Enable completion of executable command names from PATH.
    ///
    /// When enabled, pressing Tab at the start of a shell command suggests
    /// executable names found in PATH directories in addition to path completions.
    /// When disabled (default), only file/directory path completion is provided.
    pub command_names: bool,
}

/// Configuration for R code completion (namespace and library fuzzy matching).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct RCompletionConfig {
    /// Enable fuzzy matching for R code completions.
    ///
    /// When enabled, typing `pkg::partial` uses fuzzy matching against all
    /// exported names and lazy-loaded datasets from the package, so `sf::geo`
    /// can match `sf::st_geometry`.
    /// Also enables fuzzy matching for `library()`/`require()` package names.
    /// When disabled (default), only R's built-in prefix matching is used.
    pub fuzzy: bool,

    /// Function names that trigger package-name completion.
    ///
    /// When fuzzy matching is enabled, typing inside a call to one of these
    /// functions will complete against installed package names.
    /// Default: `["library", "require"]`.
    /// Users can add custom functions like `"box::use"`.
    #[serde(default = "default_package_functions")]
    pub package_functions: Vec<String>,

    /// Static completion settings, configured separately for each feature.
    #[serde(default)]
    pub r#static: StaticCompletionConfig,
}

/// Configuration for static R completion features.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct StaticCompletionConfig {
    /// Static inspection mode for qualified-call formal completion.
    pub formals: StaticFormalsConfig,
    /// Static `pkg::` candidates from installed package metadata.
    pub exports: StaticExportsConfig,
}

/// Configuration for static `pkg::` candidates.
///
/// When enabled, `pkg::` completion of a package that is not loaded lists
/// its declared exports and lazy-loaded datasets from its installed files
/// instead of asking R, so the namespace is not loaded. Loaded packages,
/// and packages whose exports cannot be listed completely this way (export
/// patterns, S4 exports, unreadable metadata), still use R. Function candidates of a package whose namespace is not
/// loaded are offered without parentheses.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct StaticExportsConfig {
    /// Whether static candidates are disabled or preferred over R completion.
    pub mode: StaticExportsMode,
    /// Packages that must use the R completion oracle.
    pub exclusions: StaticExportsExclusions,
}

/// Static `pkg::` candidate modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "kebab-case")]
pub enum StaticExportsMode {
    /// Use the existing R completion oracle only.
    #[default]
    Off,
    /// Prefer installed package metadata and fall back to R.
    PreferStatic,
}

/// Exclusions from static `pkg::` candidates.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct StaticExportsExclusions {
    /// Package names to exclude (case-sensitive exact matches).
    pub packages: Vec<String>,
}

/// Configuration for installed-package static formal completion.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct StaticFormalsConfig {
    /// Whether static formals are disabled or preferred over R completion.
    pub mode: StaticFormalsMode,
    /// Packages and exported functions that must use the R completion oracle.
    pub exclusions: StaticFormalsExclusions,
}

/// Static formal completion modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "kebab-case")]
pub enum StaticFormalsMode {
    /// Use the existing R completion oracle only.
    #[default]
    Off,
    /// Prefer installed-package static formals and fall back to R.
    PreferStatic,
}

/// Exclusions from static formal completion.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct StaticFormalsExclusions {
    /// Package names to exclude (case-sensitive exact matches).
    pub packages: Vec<String>,
    /// Public qualified function names such as `pkg::function` to exclude.
    pub functions: Vec<String>,
}

impl Default for StaticFormalsConfig {
    fn default() -> Self {
        Self {
            mode: StaticFormalsMode::Off,
            exclusions: StaticFormalsExclusions::default(),
        }
    }
}

fn default_package_functions() -> Vec<String> {
    vec!["library".to_string(), "require".to_string()]
}

impl Default for RCompletionConfig {
    fn default() -> Self {
        Self {
            fuzzy: false,
            package_functions: default_package_functions(),
            r#static: StaticCompletionConfig::default(),
        }
    }
}
