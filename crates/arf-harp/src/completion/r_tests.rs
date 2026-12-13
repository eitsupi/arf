//! R-dependent completion measurements, isolated from other unit tests.
//!
//! Run with an installed R package corpus. The subprocess helper configures
//! the selected R library's runtime search path before launching each R test:
//! `cargo test -p arf-harp --lib completion::r_tests -- --ignored --nocapture`
//! No Cargo feature is required. Each test runs in a fresh child process.

use super::static_formals::{StaticFormalsResult, lookup_with_policy, production_candidates};
use super::{
    CandidateOrigin, StaticFormalsMode, StaticFormalsPolicy, check_if_functions,
    get_completions_with_policy, get_r_completions, get_token,
};
use crate::ffi::r_evaluation_count;
use crate::lib_paths;
use crate::test_support::with_r_in_subprocess;

/// Look up static formals with static inspection enabled and no exclusions.
fn lookup(line: &str, cursor_pos: usize) -> Option<StaticFormalsResult> {
    let policy = StaticFormalsPolicy {
        mode: StaticFormalsMode::PreferStatic,
        ..StaticFormalsPolicy::off()
    };
    lookup_with_policy(line, cursor_pos, &policy)
}

#[test]
#[ignore = "requires an installed R package corpus"]
fn experimental_static_first_hit_and_fallback() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::experimental_static_first_hit_and_fallback"
        ),
        || {
            lib_paths::populate_lib_paths().expect("R library paths should be available");
            let policy = StaticFormalsPolicy {
                mode: StaticFormalsMode::PreferStatic,
                ..StaticFormalsPolicy::default()
            };
            let line = "stats::lm(";
            let off_before = r_evaluation_count();
            let _ = get_completions_with_policy(
                line,
                line.len(),
                1_000,
                &StaticFormalsPolicy::default(),
            )
            .expect("R-only completion should succeed");
            assert_eq!(
                r_evaluation_count().saturating_sub(off_before),
                1,
                "off mode must use the R completion oracle"
            );

            let package_excluded = StaticFormalsPolicy {
                mode: StaticFormalsMode::PreferStatic,
                excluded_packages: vec!["stats".to_owned()],
                ..StaticFormalsPolicy::default()
            };
            let excluded_before = r_evaluation_count();
            let _ = get_completions_with_policy(line, line.len(), 1_000, &package_excluded)
                .expect("package exclusion should retain R completion");
            assert_eq!(
                r_evaluation_count().saturating_sub(excluded_before),
                1,
                "package exclusion must use the R completion oracle"
            );

            let function_excluded = StaticFormalsPolicy {
                mode: StaticFormalsMode::PreferStatic,
                excluded_functions: vec!["stats::lm".to_owned()],
                ..StaticFormalsPolicy::default()
            };
            let excluded_before = r_evaluation_count();
            let _ = get_completions_with_policy(line, line.len(), 1_000, &function_excluded)
                .expect("function exclusion should retain R completion");
            assert_eq!(
                r_evaluation_count().saturating_sub(excluded_before),
                1,
                "function exclusion must use the R completion oracle"
            );

            let result = lookup(line, line.len()).expect("qualified call should parse");
            let expected =
                production_candidates(&result).expect("stats::lm should be a static hit");
            let before = r_evaluation_count();
            let _ = get_token(line, line.len()).expect("token lookup should succeed");
            let after_token = r_evaluation_count();
            let actual = get_completions_with_policy(line, line.len(), 1_000, &policy)
                .expect("completion should succeed");
            let after_completion = r_evaluation_count();
            // The console checks function types only when the origin needs it.
            if actual.origin.needs_function_check() {
                let _ = check_if_functions(&["lm"]).expect("function check should succeed");
            }
            let after_functions = r_evaluation_count();
            assert_eq!(
                actual.candidates, expected,
                "static hit must return only formatted formals"
            );
            assert_eq!(actual.origin, CandidateOrigin::StaticFormals);
            assert_eq!(
                [
                    after_token.saturating_sub(before),
                    after_completion.saturating_sub(after_token),
                    after_functions.saturating_sub(after_completion),
                    after_functions.saturating_sub(before),
                ],
                [1, 0, 0, 1],
                "static hit wrapper sequence must be token=1, completion=0, function-check=0"
            );

            for unsupported in [
                "stats:::lm(",
                "missing_package::foo(",
                "stats::lm(zz",
                "stats::lm(x = value[1, fo",
                "stats::lm(x = value[1, ",
                "stats::lm(x = { value[1, fo",
                "stats::lm(x = value[1], fo",
                "stats::lm(x = {1; 2}, fo",
            ] {
                let expected = get_r_completions(unsupported, unsupported.len(), 1_000)
                    .expect("R oracle should remain available");
                let before = r_evaluation_count();
                let _ =
                    get_token(unsupported, unsupported.len()).expect("token lookup should succeed");
                let after_token = r_evaluation_count();
                let actual =
                    get_completions_with_policy(unsupported, unsupported.len(), 1_000, &policy)
                        .expect("R fallback should remain available");
                let after_completion = r_evaluation_count();
                assert!(actual.origin.needs_function_check(), "{unsupported}");
                let _ = check_if_functions(&["foo"]).expect("function check should succeed");
                let after_functions = r_evaluation_count();
                assert_eq!(
                    [
                        after_token.saturating_sub(before),
                        after_completion.saturating_sub(after_token),
                        after_functions.saturating_sub(after_completion),
                        after_functions.saturating_sub(before),
                    ],
                    [1, 1, 0, 2],
                    "fallback wrapper sequence must be token=1, completion=1, function-check=0: {unsupported}"
                );
                assert_eq!(
                    actual.candidates, expected,
                    "R fallback candidates: {unsupported}"
                );
            }
        },
    );
}

/// Compare static `pkg::` candidates with R's for representative packages,
/// measure latency and R evaluations, and check that neither listing nor
/// the function check loads a namespace.
#[test]
#[ignore = "requires an installed R package corpus"]
fn static_exports_match_r_without_loading_namespaces() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::static_exports_match_r_without_loading_namespaces"
        ),
        || {
            use super::{
                StaticExportsMode, StaticExportsPolicy, get_completions_with_policies,
                namespace_names,
            };
            use crate::eval_string;

            lib_paths::populate_lib_paths().expect("R library paths should be available");
            let is_loaded = |package: &str| {
                let value = eval_string(&format!(r#"invisible(isNamespaceLoaded("{package}"))"#))
                    .expect("isNamespaceLoaded should succeed");
                let lib = arf_libr::r_library().unwrap();
                unsafe { *(lib.logical)(value.sexp()) == 1 }
            };
            let installed = |package: &str| {
                let value = eval_string(&format!(
                    r#"invisible(nzchar(system.file(package = "{package}")))"#
                ))
                .expect("system.file should succeed");
                let lib = arf_libr::r_library().unwrap();
                unsafe { *(lib.logical)(value.sexp()) == 1 }
            };

            // The full completion path for a package that is not loaded yet;
            // run first, before R listings below load namespaces.
            assert!(
                installed("ggplot2") && !is_loaded("ggplot2"),
                "ggplot2 must be installed and not loaded"
            );
            {
                let policy = StaticExportsPolicy {
                    mode: StaticExportsMode::PreferStatic,
                    excluded_packages: vec![],
                };
                let line = "ggplot2::geom_po";
                let before = r_evaluation_count();
                let completions = get_completions_with_policies(
                    line,
                    line.len(),
                    1_000,
                    &StaticFormalsPolicy::off(),
                    &policy,
                )
                .expect("completion should succeed");
                assert_eq!(
                    r_evaluation_count(),
                    before,
                    "static completion must not evaluate R"
                );
                assert_eq!(completions.origin, CandidateOrigin::StaticExports);
                assert!(
                    completions
                        .candidates
                        .iter()
                        .any(|c| c == "ggplot2::geom_point"),
                    "{:?}",
                    completions.candidates
                );
                let names: Vec<&str> = completions.candidates.iter().map(String::as_str).collect();
                let before = r_evaluation_count();
                let functions = check_if_functions(&names).expect("function check should succeed");
                assert_eq!(r_evaluation_count(), before, "stored kinds need no R");
                assert!(
                    functions.iter().all(|f| *f),
                    "geom_po* exports are stored closures: {functions:?}"
                );
                assert!(
                    !is_loaded("ggplot2"),
                    "the function check must not load ggplot2"
                );

                let excluded = StaticExportsPolicy {
                    excluded_packages: vec!["ggplot2".to_owned()],
                    ..policy
                };
                let completions = get_completions_with_policies(
                    line,
                    line.len(),
                    1_000,
                    &StaticFormalsPolicy::off(),
                    &excluded,
                )
                .expect("R completion should succeed");
                assert_eq!(completions.origin, CandidateOrigin::R, "exclusions use R");
            }
            let packages = [
                "base", "stats", "utils", "datasets", "methods", "ggplot2", "dplyr", "polars",
                "R6", "rlang", "tibble", "purrr", "S7",
            ];
            let mut static_hits = 0;
            for package in packages {
                if !installed(package) {
                    eprintln!("{package}: not installed");
                    continue;
                }
                let loaded_before = is_loaded(package);
                let before = r_evaluation_count();
                let start = std::time::Instant::now();
                let names = namespace_names(package);
                let elapsed = start.elapsed();
                assert_eq!(
                    r_evaluation_count(),
                    before,
                    "{package}: static listing must not evaluate R"
                );
                let Ok(names) = names else {
                    eprintln!("{package}: falls back to R ({:?})", names.unwrap_err().0);
                    continue;
                };
                static_hits += 1;
                assert_eq!(
                    is_loaded(package),
                    loaded_before,
                    "{package}: static listing must not load the namespace"
                );

                let r_start = std::time::Instant::now();
                let value = eval_string(&format!(
                    r#"invisible(sort(unique(c(getNamespaceExports("{package}"),
                        ls(getNamespaceInfo("{package}", "lazydata"), all.names = TRUE)))))"#
                ))
                .expect("R listing should succeed");
                let r_elapsed = r_start.elapsed();
                let lib = arf_libr::r_library().unwrap();
                let r_names: Vec<String> = unsafe {
                    (0..(lib.rf_xlength)(value.sexp()))
                        .map(|i| {
                            let elt = (lib.string_elt)(value.sexp(), i);
                            std::ffi::CStr::from_ptr((lib.r_charsxp)(elt))
                                .to_string_lossy()
                                .into_owned()
                        })
                        .collect()
                };
                let mut static_names: Vec<String> = names.names().map(str::to_owned).collect();
                static_names.sort();
                eprintln!(
                    "{package}: static {} names in {elapsed:?} (namespace loaded before: {loaded_before}); R {} names in {r_elapsed:?}",
                    static_names.len(),
                    r_names.len()
                );
                let mut r_sorted = r_names.clone();
                r_sorted.sort();
                assert_eq!(
                    static_names, r_sorted,
                    "{package}: static and R names differ"
                );
            }
            assert!(static_hits > 0, "at least one package should be static");
        },
    );
}

/// Compare stored-kind function detection for packages whose namespace is
/// not loaded with `is.function()` after loading them, and measure it.
#[test]
#[ignore = "requires an installed R package corpus"]
fn stored_function_kinds_match_r() {
    with_r_in_subprocess(
        concat!(module_path!(), "::stored_function_kinds_match_r"),
        || {
            use super::stored_functions::{FunctionKind, exported_function_kinds};
            use crate::eval_string;

            lib_paths::populate_lib_paths().expect("R library paths should be available");
            let lib = arf_libr::r_library().unwrap();
            let strings = |code: &str| -> Vec<String> {
                let value = eval_string(code).expect("R code should succeed");
                unsafe {
                    (0..(lib.rf_xlength)(value.sexp()))
                        .map(|i| {
                            let elt = (lib.string_elt)(value.sexp(), i);
                            std::ffi::CStr::from_ptr((lib.r_charsxp)(elt))
                                .to_string_lossy()
                                .into_owned()
                        })
                        .collect()
                }
            };

            let mut false_positives = Vec::new();
            for package in [
                "ggplot2", "purrr", "polars", "tibble", "S7", "httr2", "splines", "grid", "tools",
                "parallel",
            ] {
                let loaded = strings(&format!(
                    r#"invisible(if (!nzchar(system.file(package = "{package}"))) "absent"
                        else if (isNamespaceLoaded("{package}")) "loaded" else "unloaded")"#
                ));
                if loaded[0] != "unloaded" {
                    eprintln!("{package}: {}", loaded[0]);
                    continue;
                }
                // Read the export list from installed metadata so that the
                // namespace stays unloaded until the static pass is done.
                let exports = match super::namespace_names(package) {
                    Ok(names) => names.exports,
                    Err(_) => strings(&format!(
                        r#"invisible(unname(unlist(readRDS(file.path(
                            system.file(package = "{package}"), "Meta", "nsInfo.rds"))$exports)))"#
                    )),
                };
                let names: Vec<&str> = exports.iter().map(String::as_str).collect();
                let before = r_evaluation_count();
                let start = std::time::Instant::now();
                let kinds = exported_function_kinds(package, &names);
                let elapsed = start.elapsed();
                assert_eq!(r_evaluation_count(), before, "{package}: no R evaluation");
                // A completion checks at most `auto_paren_limit` (50) names.
                let start = std::time::Instant::now();
                exported_function_kinds(package, &names[..names.len().min(50)]);
                let warm = start.elapsed();

                let quoted: Vec<String> = names
                    .iter()
                    .map(|n| format!(r#""{}""#, crate::escape_r_string(n)))
                    .collect();
                let actual = strings(&format!(
                    r#"invisible(vapply(c({}), function(name) {{
                        value <- tryCatch(getExportedValue("{package}", name),
                                          error = function(e) NULL)
                        if (is.function(value)) "function" else "other"
                    }}, ""))"#,
                    quoted.join(", ")
                ));
                let (mut agree, mut unknown_functions, mut not_function_functions) = (0, 0, 0);
                for ((name, kind), actual) in names.iter().zip(&kinds).zip(&actual) {
                    match (kind, actual.as_str()) {
                        (FunctionKind::Function, "function")
                        | (FunctionKind::NotFunction | FunctionKind::Unknown, "other") => {
                            agree += 1
                        }
                        (FunctionKind::Function, _) => {
                            false_positives.push(format!("{package}::{name}"))
                        }
                        (FunctionKind::Unknown, _) => unknown_functions += 1,
                        (FunctionKind::NotFunction, _) => {
                            not_function_functions += 1;
                            eprintln!(
                                "  {package}::{name}: stored non-function, function at runtime"
                            );
                        }
                    }
                }
                eprintln!(
                    "{package}: {} exports in {elapsed:?} (50 warm: {warm:?}); agree {agree}, unknown but function {unknown_functions}, stored non-function but function {not_function_functions}",
                    names.len()
                );
            }
            assert!(
                false_positives.is_empty(),
                "stored functions that are not functions at runtime: {false_positives:?}"
            );
        },
    );
}
