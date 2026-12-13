use super::{FunctionKind, delayed_function_kind, exported_function_kinds};
use crate::binding::{BindingState, inspect_binding};
use crate::completion::check_if_functions;
use crate::eval_string;
use crate::ffi::r_evaluation_count;
use crate::lib_paths;
use crate::test_support::with_r_in_subprocess;
use rd_rds::package::StoredKind;

#[test]
fn classifies_stored_kinds() {
    use FunctionKind::*;
    for (kind, expected) in [
        (StoredKind::Closure, Function),
        (StoredKind::BuiltIn, Function),
        (StoredKind::Special, Function),
        (StoredKind::Nil, NotFunction),
        (StoredKind::Integer, NotFunction),
        (StoredKind::List, NotFunction),
        (StoredKind::Env, NotFunction),
        (StoredKind::S4, NotFunction),
        (StoredKind::Persist, Unknown),
        (StoredKind::Promise, Unknown),
        (StoredKind::Other(99), Unknown),
    ] {
        assert_eq!(FunctionKind::from_stored_kind(kind), expected, "{kind:?}");
    }
}

/// Write an installed fixture package `fixpkg` below a new library in the
/// temporary directory, add it to the library paths, and return the
/// library.
fn install_fixture() -> tempfile::TempDir {
    let library = tempfile::tempdir().expect("temporary library");
    let library_r = library.path().to_string_lossy().replace('\\', "/");
    eval_string(&format!(
        r#"
        local({{
            dir <- file.path("{library_r}", "fixpkg")
            dir.create(file.path(dir, "Meta"), recursive = TRUE)
            dir.create(file.path(dir, "R"))
            saveRDS(list(), file.path(dir, "Meta", "package.rds"))
            ns <- readRDS(file.path(find.package("tools"), "Meta", "nsInfo.rds"))
            ns$exports <- c(f = "f", g = "internal_f", prim_sum = "prim_sum",
                            prim_quote = "prim_quote", value = "value",
                            nothing = "nothing", gen = "gen", shadow = "shadow",
                            compact = "compact",
                            dup = "f", dup = "value", missing_local = "missing_local")
            ns$exportPatterns <- "^pat_"
            ns$imports <- list("base", list("otherpkg", c(shadow = "shadow")))
            saveRDS(ns, file.path(dir, "Meta", "nsInfo.rds"))
            env <- new.env()
            env$f <- function(x) x
            env$internal_f <- function() 1
            env$prim_sum <- sum
            env$prim_quote <- quote
            env$value <- c(1L, 5L)
            # A compact sequence is stored as an ALTREP object.
            env$compact <- 1:3
            env$nothing <- NULL
            env$gen <- new.env()
            env$shadow <- function() 2
            env$pat_fn <- function() 3
            tools:::makeLazyLoadDB(env, file.path(dir, "R", "fixpkg"))
        }})
        .libPaths(c("{library_r}", .libPaths()))
        invisible(NULL)
        "#
    ))
    .expect("fixture package should be written");
    lib_paths::populate_lib_paths().expect("library paths should be readable");
    library
}

/// Explicit local exports, including aliases, are classified from their
/// stored type; re-exports, ambiguous and pattern-only names, and names
/// without a local binding are unknown.
#[test]
fn classifies_exports_of_an_unloaded_package_by_name() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::classifies_exports_of_an_unloaded_package_by_name"
        ),
        || {
            let _library = install_fixture();
            use FunctionKind::*;
            let cases = [
                ("f", Function),
                ("g", Function),
                ("internal_f", Unknown),
                ("prim_sum", Function),
                ("prim_quote", Function),
                ("value", NotFunction),
                ("nothing", NotFunction),
                // Environments are stored as references to separate records.
                ("gen", Unknown),
                ("compact", Unknown),
                ("shadow", Unknown),
                ("dup", Unknown),
                ("missing_local", Unknown),
                ("pat_fn", Unknown),
                ("absent", Unknown),
            ];
            let names: Vec<&str> = cases.iter().map(|(name, _)| *name).collect();
            let before = r_evaluation_count();
            let kinds = exported_function_kinds("fixpkg", &names);
            assert_eq!(r_evaluation_count(), before, "no R evaluation");
            for ((name, expected), kind) in cases.iter().zip(kinds) {
                assert_eq!(kind, *expected, "fixpkg::{name}");
            }
            assert_eq!(
                exported_function_kinds("notinstalled", &["f"]),
                vec![Unknown]
            );
        },
    );
}

/// Function detection classifies `pkg::name` of a namespace that is not
/// loaded without R, and leaves loaded namespaces and non-syntactic names
/// to R.
#[test]
fn check_if_functions_uses_stored_kinds_for_unloaded_namespaces() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::check_if_functions_uses_stored_kinds_for_unloaded_namespaces"
        ),
        || {
            let _library = install_fixture();
            let names = [
                "fixpkg::f",
                "fixpkg::g",
                "fixpkg::value",
                "fixpkg::shadow",
                "fixpkg::pat_fn",
            ];
            let before = r_evaluation_count();
            let result = check_if_functions(&names).expect("function check should succeed");
            assert_eq!(result, vec![true, true, false, false, false]);
            assert_eq!(r_evaluation_count(), before, "unloaded exports need no R");

            let mixed = ["fixpkg::f", "base::print", "base::pi", "fixpkg::%op%"];
            let before = r_evaluation_count();
            let result = check_if_functions(&mixed).expect("function check should succeed");
            assert_eq!(result, vec![true, true, false, false]);
            assert_eq!(r_evaluation_count() - before, 1, "one R call for the rest");

            eval_string(
                r#"if (isNamespaceLoaded("fixpkg")) stop("fixpkg was loaded"); invisible(NULL)"#,
            )
            .expect("fixpkg must stay unloaded");
        },
    );
}

/// An unforced lazy-load promise is classified from the record its key
/// names, without forcing it. Lazy data and other promises are unknown.
#[test]
fn classifies_unforced_code_database_promises() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::classifies_unforced_code_database_promises"
        ),
        || {
            let library = install_fixture();
            let library_r = library.path().to_string_lossy().replace('\\', "/");
            eval_string(&format!(
                r#"
                .arf_fix <- new.env()
                lazyLoad(file.path("{library_r}", "fixpkg", "R", "fixpkg"), envir = .arf_fix)
                .arf_other <- new.env()
                delayedAssign("f", function() NULL, assign.env = .arf_other)
                invisible(NULL)
                "#
            ))
            .expect("lazy-load fixture should be set up");

            let lib = arf_libr::r_library().unwrap();
            let env_of = |code: &str| eval_string(code).expect("environment").sexp();
            let fix = env_of("invisible(.arf_fix)");
            let other = env_of("invisible(.arf_other)");
            let stats = env_of(r#"invisible(asNamespace("stats"))"#);
            let lazydata = env_of(r#"invisible(getNamespaceInfo("datasets", "lazydata"))"#);
            let classify = |env, name: &str| unsafe {
                match inspect_binding(env, name).unwrap() {
                    BindingState::Delayed { expr, env } => delayed_function_kind(expr, env),
                    other => panic!("{name} should be an unforced promise: {other:?}"),
                }
            };

            use FunctionKind::*;
            let before = r_evaluation_count();
            for (env, name, expected) in [
                (fix, "f", Function),
                (fix, "internal_f", Function),
                (fix, "prim_sum", Function),
                (fix, "prim_quote", Function),
                (fix, "value", NotFunction),
                (fix, "nothing", NotFunction),
                (fix, "compact", Unknown),
                (stats, "arima", Function),
                (lazydata, "mtcars", Unknown),
                (other, "f", Unknown),
            ] {
                assert_eq!(classify(env, name), expected, "{name}");
                // Classifying twice also uses the cached database.
                assert_eq!(classify(env, name), expected, "{name} again");
            }
            assert_eq!(r_evaluation_count(), before, "no R evaluation");
            let _ = lib;
        },
    );
}
