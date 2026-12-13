//! Integration tests for R code completion.

mod common;

use arf_harp::completion::{
    StaticFormalsPolicy, get_completions_with_policy, get_installed_packages,
};
use arf_harp::eval_string_with_visibility;
use common::with_r;

/// Run R completion without the experimental static-formals path.
fn get_completions(
    line: &str,
    cursor_pos: usize,
    timeout_ms: u64,
) -> arf_harp::HarpResult<Vec<String>> {
    get_completions_with_policy(line, cursor_pos, timeout_ms, &StaticFormalsPolicy::off())
        .map(|completions| completions.candidates)
}

/// Regression test for GitHub issue #204:
/// Tab completion should work inside function call arguments.
///
/// R's `.completeToken()` takes significantly longer (~150ms) when inside a
/// function call than at the top level (~20ms), because it also looks up
/// function argument names. The 50ms default timeout causes these completions
/// to time out and return empty.
#[test]
fn test_completion_inside_function_call() {
    with_r!(test_completion_inside_function_call, {
        eval_string_with_visibility("aaa_bbb <- 1").expect("assignment should succeed");

        // timeout_ms=1 would cause a timeout at top level, but inside a function call
        // the effective timeout is raised to 1000ms so the completion succeeds.
        let completions = get_completions("str(aaa_", 8, 1).expect("should not error");

        assert!(
            completions.iter().any(|c| c == "aaa_bbb"),
            "Expected 'aaa_bbb' in completions for 'str(aaa_' at pos 8 \
             (timeout_ms=1, raised to 1000ms inside function call), got: {:?}",
            completions
        );
    });
}

/// Baseline: top-level completion finishes well within 50ms.
#[test]
fn test_completion_at_top_level_within_timeout() {
    with_r!(test_completion_at_top_level_within_timeout, {
        eval_string_with_visibility("aaa_bbb <- 1").expect("assignment should succeed");

        let completions = get_completions("aaa_", 4, 50).expect("should not error");

        assert!(
            completions.iter().any(|c| c == "aaa_bbb"),
            "Expected 'aaa_bbb' in completions for 'aaa_' at pos 4, got: {:?}",
            completions
        );
    });
}

/// Observe the time limits passed to R without relying on machine speed.
#[test]
fn test_completion_timeout_policy_across_contexts() {
    with_r!(test_completion_timeout_policy_across_contexts, {
        eval_string_with_visibility(
            r#"
            aaa_bbb <- 1
            trace("setTimeLimit", where = baseenv(), print = FALSE,
                  tracer = quote({
                      .GlobalEnv$.completion_limits <- c(
                          .GlobalEnv$.completion_limits, cpu, elapsed)
                  }))
            "#,
        )
        .expect("time-limit observation should be installed");

        for (line, cursor, requested, expected) in [
            ("str(aaa_", 8, 1, 1000),    // Also offers package namespace candidates.
            ("str(aaa_)", 8, 1, 1000),   // Auto-inserted closing parenthesis.
            ("str(", 4, 1, 1000),        // No identifier/package candidate context.
            ("stats::lm", 9, 1, 1000),   // Namespace operator.
            ("aaa_", 4, 50, 50),         // Top-level budget is unchanged.
            ("str(aaa_", 8, 2000, 2000), // The floor does not cap larger budgets.
            ("str(aaa_", 8, 0, 0),       // An explicit unlimited budget stays unlimited.
            ("str(", 4, 0, 0),
            ("stats::lm", 9, 0, 0),
            ("aaa_", 4, 0, 0),
        ] {
            eval_string_with_visibility(".completion_limits <- numeric(0)")
                .expect("observation should reset");
            get_completions(line, cursor, requested).expect("completion should not error");
            // A bounded request sets both limits, then clears them after completion.
            let assertion = if expected == 0 {
                "stopifnot(length(.completion_limits) == 0L)".to_owned()
            } else {
                let seconds = expected as f64 / 1000.0;
                format!(
                    "stopifnot(identical(.completion_limits, c({seconds}, {seconds}, Inf, Inf)))"
                )
            };
            eval_string_with_visibility(&assertion).unwrap_or_else(|error| {
                panic!(
                    "unexpected R time limits for {line:?} at {cursor}, \
                     requested={requested}ms, expected={expected}ms: {error}"
                )
            });
        }
    });
}

#[test]
fn test_installed_packages_include_base_packages() {
    with_r!(test_installed_packages_include_base_packages, {
        let packages = get_installed_packages().expect("package scan should not error");
        assert!(
            packages.iter().any(|package| package == "base"),
            "installed package scan should include base, got: {packages:?}"
        );
        assert!(
            packages.iter().any(|package| package == "utils"),
            "installed package scan should include utils, got: {packages:?}"
        );
    });
}

#[test]
fn test_check_if_functions_classifies_names() {
    with_r!(test_check_if_functions_classifies_names, {
        let names = vec![
            "print",
            "sum",
            "mean",
            "c",
            "TRUE",
            "FALSE",
            "NA",
            "NULL",
            "base::print",
            "base::sum",
            "stats::lm",
            "nonexistent_xyz",
        ];
        let result = arf_harp::completion::check_if_functions(&names).expect("should succeed");
        assert_eq!(
            result,
            vec![
                true, true, true, true, // base functions
                false, false, false, false, // non-function constants
                true, true, true,  // namespace-qualified functions
                false, // unknown name
            ]
        );

        let empty: Vec<&str> = vec![];
        let result = arf_harp::completion::check_if_functions(&empty).expect("should succeed");
        assert!(result.is_empty(), "Empty input should return empty result");
    });
}

/// Completion candidates such as `length<-.difftime` parse as assignments
/// (`length <- .difftime`). Function detection must never run them, so it
/// neither creates nor overwrites bindings in the global environment, while
/// names, namespace access, `$` and `@` members are still classified.
///
/// Only a single expression in the allowlisted lookup forms may be
/// evaluated: an assignment inside an index or a later expression must be
/// rejected as a whole, not just skipped.
#[test]
fn test_check_if_functions_never_runs_assignments() {
    with_r!(test_check_if_functions_never_runs_assignments, {
        eval_string_with_visibility(
            r#"
            units <- "user units"
            .arf_ns_list <- list(a = list(fun = mean, value = 1))
            setClass("ArfSlots", representation(fun = "function", value = "numeric"))
            .arf_s4 <- new("ArfSlots", fun = mean, value = 1)
            invisible(NULL)
            "#,
        )
        .expect("fixture setup should succeed");

        let names = vec![
            "length<-.difftime",
            "length<-.Date",
            "names<-.POSIXlt",
            "units<-.difftime",
            "print",
            "base::print",
            "base:::print.default",
            ".arf_ns_list$a$fun",
            ".arf_ns_list[[1]]$fun",
            ".arf_ns_list[[1]]$value",
            ".arf_s4@fun",
            ".arf_s4@value",
            ".arf_ns_list[[units <- 2]]$fun",
            ".arf_ns_list[length <- 1]",
            "print; names <- 1",
            "print\nunits <- 3",
        ];
        let result = arf_harp::completion::check_if_functions(&names).expect("should succeed");
        assert_eq!(
            result,
            vec![
                false, false, false, false, // replacement-method names
                true, true, true, // names and namespace access
                true, true, false, // `$` members, also after `[[`
                true, false, // `@` slots
                false, false, // assignments inside an index
                // Several expressions, even if the first is a function
                false, false,
            ]
        );

        eval_string_with_visibility(
            r#"
            if (exists("length", envir = globalenv(), inherits = FALSE) ||
                exists("names", envir = globalenv(), inherits = FALSE)) {
                stop("function detection created a global binding")
            }
            if (!identical(units, "user units")) {
                stop("function detection overwrote a global binding")
            }
            "#,
        )
        .expect("function detection must not run assignments");
    });
}

/// `pkg::name` may resolve to lazy data. Function detection must report it
/// as not a function without loading it, so its promise stays unforced,
/// while exported functions of the same package are still detected.
#[test]
fn test_check_if_functions_does_not_load_lazy_data() {
    with_r!(test_check_if_functions_does_not_load_lazy_data, {
        let lazydata =
            arf_harp::eval_string(r#"invisible(getNamespaceInfo("datasets", "lazydata"))"#)
                .expect("datasets lazy data should be available");
        let state = || unsafe { arf_harp::binding::inspect_binding(lazydata.sexp(), "mtcars") };
        assert!(
            matches!(state(), Ok(arf_harp::binding::BindingState::Delayed { .. })),
            "mtcars should start as an unforced promise"
        );

        let names = vec!["datasets::mtcars", "base::print"];
        let result = arf_harp::completion::check_if_functions(&names).expect("should succeed");
        assert_eq!(result, vec![false, true]);
        assert!(
            matches!(state(), Ok(arf_harp::binding::BindingState::Delayed { .. })),
            "function detection must not load lazy data"
        );
    });
}

/// Function detection for `$` members must not force active bindings, which
/// may be expensive or have side effects, while still detecting regular and
/// `$`-method-provided function members.
#[test]
fn test_check_if_functions_skips_active_bindings() {
    with_r!(test_check_if_functions_skips_active_bindings, {
        eval_string_with_visibility(
            r#"
            .arf_ab_forced <- 0L
            .arf_ab_env <- new.env()
            .arf_ab_env$method <- function() NULL
            .arf_ab_env$value <- 1L
            .arf_ab_env$inner <- new.env()
            .arf_ab_env$inner$method <- function() NULL
            makeActiveBinding("data", function() {
                .arf_ab_forced <<- .arf_ab_forced + 1L
                warning("Potentially expensive operation.")
                1L
            }, .arf_ab_env)
            makeActiveBinding("fun", function() {
                .arf_ab_forced <<- .arf_ab_forced + 1L
                function() NULL
            }, .arf_ab_env)
            .arf_ab_lhs_forced <- 0L
            makeActiveBinding(".arf_ab_lhs", function() {
                .arf_ab_lhs_forced <<- .arf_ab_lhs_forced + 1L
                .arf_ab_env
            }, globalenv())
            .arf_ab_s3 <- structure(new.env(), class = "arf_ab_s3")
            `$.arf_ab_s3` <- function(x, name) {
                if (identical(name, "collect")) function() NULL else NULL
            }
            invisible(NULL)
            "#,
        )
        .expect("fixture setup should succeed");

        let names = vec![
            ".arf_ab_env$method",
            ".arf_ab_env$value",
            ".arf_ab_env$data",
            ".arf_ab_env$fun",
            ".arf_ab_env$inner$method",
            ".arf_ab_s3$collect",
            ".arf_ab_s3$other",
            ".arf_ab_lhs$method",
            ".arf_ab_lhs$value",
            "print",
        ];
        let result = arf_harp::completion::check_if_functions(&names).expect("should succeed");
        assert_eq!(
            result,
            vec![
                true, false, false, false, true, true, false, true, false, true
            ]
        );

        eval_string_with_visibility(
            r#"if (!identical(.arf_ab_forced, 0L)) stop("active binding was forced")"#,
        )
        .expect("active bindings must not be forced");
        eval_string_with_visibility(
            r#"if (!identical(.arf_ab_lhs_forced, 1L)) stop("shared lhs was not evaluated once")"#,
        )
        .expect("a shared left-hand side should be evaluated once");
    });
}
