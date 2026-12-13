//! R code completion using utils package internal functions.
//!
//! This module provides completion functionality by calling R's built-in
//! completion functions from the utils package.
//!
//! # Supported completion types
//!
//! - **Variables and functions**: Completes R objects in the global environment
//! - **Package names**: In `library()` and `require()` calls
//! - **Namespace access**: Suggests `package::` when typing potential package names
//! - **File paths**: Inside string literals (e.g., `read.csv("./data/`)
//! - **Function arguments**: Inside function calls
//!
//! File path completion works automatically inside quoted strings, using R's
//! built-in completion which supports relative paths, absolute paths, and
//! tilde expansion (`~`).

mod context;
mod package_discovery;
mod r_ffi;
pub(crate) mod static_exports;
pub(crate) mod static_formals;
pub mod stored_functions;

#[cfg(test)]
mod r_tests;

use crate::error::HarpResult;
use arf_libr::{restore_stderr, suppress_stderr};
use context::{PackageContext, detect_package_context};

pub use package_discovery::get_installed_packages;
pub use r_ffi::{check_if_functions, get_namespace_exports, get_namespace_lazydata, get_token};
pub use static_exports::{
    NamespaceNames, StaticExportsMode, StaticExportsPolicy, Unavailable, namespace_names,
    namespace_names_with_policy,
};
pub use static_formals::{StaticFormalsMode, StaticFormalsPolicy};

/// Guard that suppresses R stderr output and restores it on drop.
///
/// This is used during completion to prevent error messages from
/// interfering with the terminal display (especially on Windows).
/// This matches radian's suppress_stderr pattern - only stderr is suppressed,
/// stdout continues to work normally.
struct SuppressStderrGuard;

impl SuppressStderrGuard {
    fn new() -> Self {
        suppress_stderr();
        SuppressStderrGuard
    }
}

impl Drop for SuppressStderrGuard {
    fn drop(&mut self) {
        restore_stderr();
    }
}

/// Where a set of completion candidates came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateOrigin {
    /// R's completer or package discovery: candidates may name any object.
    R,
    /// Formal argument names of an installed function, read statically.
    StaticFormals,
    /// `pkg::name` candidates read from installed package metadata. The
    /// namespace may not be loaded.
    StaticExports,
}

impl CandidateOrigin {
    /// Whether candidates may name functions, so deciding on
    /// auto-parentheses needs a function check. Formal argument names are
    /// never completed with parentheses.
    pub fn needs_function_check(self) -> bool {
        matches!(self, Self::R | Self::StaticExports)
    }
}

/// Completion candidates together with their origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completions {
    pub candidates: Vec<String>,
    pub origin: CandidateOrigin,
}

/// Get completions using the supplied static-formals runtime policy.
pub fn get_completions_with_policy(
    line: &str,
    cursor_pos: usize,
    timeout_ms: u64,
    policy: &StaticFormalsPolicy,
) -> HarpResult<Completions> {
    get_completions_with_policies(
        line,
        cursor_pos,
        timeout_ms,
        policy,
        &StaticExportsPolicy::off(),
    )
}

/// Get completions using the supplied static-formals and static-exports
/// runtime policies.
pub fn get_completions_with_policies(
    line: &str,
    cursor_pos: usize,
    timeout_ms: u64,
    policy: &StaticFormalsPolicy,
    exports_policy: &StaticExportsPolicy,
) -> HarpResult<Completions> {
    if let Some(result) = static_formals::lookup_with_policy(line, cursor_pos, policy)
        && let Some(candidates) = static_formals::production_candidates(&result)
    {
        // Experimental limitation: a static hit returns formal candidates
        // only. Additional candidates from R's completer are intentionally not
        // merged until artifact/runtime agreement has been evaluated further.
        return Ok(Completions {
            candidates,
            origin: CandidateOrigin::StaticFormals,
        });
    }

    if let Some(candidates) = static_export_candidates(line, cursor_pos, exports_policy) {
        return Ok(Completions {
            candidates,
            origin: CandidateOrigin::StaticExports,
        });
    }

    Ok(Completions {
        candidates: get_r_completions(line, cursor_pos, timeout_ms)?,
        origin: CandidateOrigin::R,
    })
}

/// Complete `pkg::partial` from installed metadata, formatted like R's
/// completion (`pkg::name`, exports first). Returns `None` to use R. The
/// listing is complete, so no match is an empty result rather than a reason
/// to ask R, which would load the namespace.
fn static_export_candidates(
    line: &str,
    cursor_pos: usize,
    policy: &StaticExportsPolicy,
) -> Option<Vec<String>> {
    if policy.mode == StaticExportsMode::Off {
        return None;
    }
    let request = static_exports::parse_prefix_request(line, cursor_pos)?;
    let names = namespace_names_with_policy(&request.package, policy)?;
    let candidates: Vec<String> = names
        .names()
        .filter(|name| name.starts_with(request.partial.as_str()))
        .map(|name| format!("{}::{name}", request.package))
        .collect();
    Some(candidates)
}

/// Run the existing R completion oracle without the experimental static-first
/// path. Test comparisons use this entry point so they always exercise R.
fn get_r_completions(line: &str, cursor_pos: usize, timeout_ms: u64) -> HarpResult<Vec<String>> {
    // Suppress R console output during completion to prevent error messages
    // from interfering with the terminal display (especially on Windows).
    let _guard = SuppressStderrGuard::new();

    // Apply the same budget to every R completion path, including the one that
    // merges package namespace suggestions with ordinary R object candidates.
    // Function calls and namespace access need extra work (~150ms vs ~20ms at
    // top level). Keep a safety boundary while preserving 0 as unlimited.
    let before_cursor = &line[..cursor_pos.min(line.len())];
    let effective_timeout = if timeout_ms == 0 {
        0
    } else if context::contains_namespace_operator(before_cursor)
        || context::has_unmatched_open_paren(before_cursor)
    {
        timeout_ms.max(1000)
    } else {
        timeout_ms
    };

    // Check for package context first
    match detect_package_context(line, cursor_pos) {
        PackageContext::Library(partial) => {
            // Inside library()/require() - return package names without `::`
            return package_discovery::get_package_completions(&partial);
        }
        PackageContext::Namespace(partial) => {
            // Typing a potential package name - return packages with `::`
            // Also combine with R's built-in completions
            let mut completions = package_discovery::get_namespace_completions(&partial)?;
            // Add R's built-in completions (for variables, functions, etc.)
            // Filter out `pkg::` completions since we already have them from get_namespace_completions
            if let Ok(r_completions) =
                r_ffi::get_r_builtin_completions(line, cursor_pos, effective_timeout)
            {
                completions.extend(r_completions.into_iter().filter(|c| !c.ends_with("::")));
            }
            return Ok(completions);
        }
        PackageContext::None => {
            // No package context - use R's built-in completions only
        }
    }

    r_ffi::get_r_builtin_completions(line, cursor_pos, effective_timeout)
}
