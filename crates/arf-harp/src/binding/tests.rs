use super::*;
use crate::eval_string;
use crate::test_support::with_r_in_subprocess;
use std::ffi::CString;

/// Every strategy the running R supports, so newer R versions also check
/// that the fallbacks agree with `R_GetBindingType`.
fn strategies(lib: &RLibrary) -> Vec<Strategy> {
    let mut strategies = vec![Strategy::Frame {
        exists_var_in_frame: false,
    }];
    if lib.r_exists_var_in_frame.is_some() {
        strategies.push(Strategy::Frame {
            exists_var_in_frame: true,
        });
    }
    if Strategy::detect(lib) == Strategy::BindingType {
        strategies.push(Strategy::BindingType);
    }
    strategies
}

unsafe fn global(lib: &RLibrary, name: &str) -> SEXP {
    let name = CString::new(name).unwrap();
    unsafe { (lib.rf_findvar_in_frame)(*lib.r_globalenv, (lib.rf_install)(name.as_ptr())) }
}

unsafe fn scalar_real(lib: &RLibrary, value: SEXP) -> f64 {
    unsafe {
        assert_eq!((lib.rf_typeof)(value), SexpType::RealSxp as i32);
        *(lib.real)(value)
    }
}

unsafe fn scalar_integer(lib: &RLibrary, value: SEXP) -> i32 {
    unsafe {
        assert_eq!((lib.rf_typeof)(value), SexpType::IntSxp as i32);
        *(lib.integer)(value)
    }
}

unsafe fn is_call_to(lib: &RLibrary, expr: SEXP, function: &str) -> bool {
    let function = CString::new(function).unwrap();
    unsafe {
        (lib.rf_typeof)(expr) == SexpType::LangSxp as i32
            && (lib.car)(expr) == (lib.rf_install)(function.as_ptr())
    }
}

#[test]
fn inspect_binding_distinguishes_states_without_evaluating() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::inspect_binding_distinguishes_states_without_evaluating"
        ),
        || {
            eval_string(
                r#"
                .arf_evaluated <- 0L
                .arf_env <- new.env()
                assign("value", 1L, envir = .arf_env)
                delayedAssign("delayed", {
                    assign(".arf_evaluated", .arf_evaluated + 1L, envir = globalenv())
                    2L
                }, assign.env = .arf_env)
                delayedAssign("forced", 3L, assign.env = .arf_env)
                invisible(get("forced", envir = .arf_env))
                makeActiveBinding("active", function() {
                    assign(".arf_evaluated", .arf_evaluated + 10L, envir = globalenv())
                    4L
                }, .arf_env)
                .arf_frame <- (function(x) environment())()
                .arf_database <- structure(new.env(), class = "UserDefinedDatabase")
                .arf_list <- list(value = 1L)
                invisible(NULL)
                "#,
            )
            .expect("fixture setup should succeed");

            let lib = r_library().unwrap();
            let strategies = strategies(lib);
            eprintln!("strategies: {strategies:?}");
            unsafe {
                let env = global(lib, ".arf_env");
                let frame = global(lib, ".arf_frame");
                let database = global(lib, ".arf_database");
                let list = global(lib, ".arf_list");
                let stats = eval_string(r#"invisible(as.environment("package:stats"))"#)
                    .expect("stats should be attached");
                let stats = stats.sexp();

                for strategy in strategies {
                    let inspect = |env: SEXP, name: &str| {
                        inspect_binding_with(lib, env, name, strategy).unwrap()
                    };

                    match inspect(env, "value") {
                        BindingState::Value(value) => assert_eq!(scalar_integer(lib, value), 1),
                        other => panic!("{strategy:?}: value binding: {other:?}"),
                    }
                    match inspect(env, "forced") {
                        BindingState::Forced(value) => assert_eq!(scalar_integer(lib, value), 3),
                        other => panic!("{strategy:?}: forced promise: {other:?}"),
                    }
                    match inspect(env, "delayed") {
                        BindingState::Delayed { expr, env } => {
                            assert!(is_call_to(lib, expr, "{"), "{strategy:?}: delayed expr");
                            assert_eq!((lib.rf_typeof)(env), SexpType::EnvSxp as i32);
                        }
                        other => panic!("{strategy:?}: delayed promise: {other:?}"),
                    }
                    assert_eq!(inspect(env, "active"), BindingState::Active, "{strategy:?}");
                    assert_eq!(
                        inspect(env, "absent"),
                        BindingState::Unbound,
                        "{strategy:?}"
                    );
                    assert_eq!(inspect(frame, "x"), BindingState::Missing, "{strategy:?}");
                    assert_eq!(
                        inspect(database, "value"),
                        BindingState::Unknown,
                        "{strategy:?}"
                    );
                    assert_eq!(
                        inspect(list, "value"),
                        BindingState::Unknown,
                        "{strategy:?}"
                    );

                    // Attached packages hold lazy-load promises until used.
                    match inspect(stats, "arima") {
                        BindingState::Delayed { expr, .. } => assert!(
                            is_call_to(lib, expr, "lazyLoadDBfetch"),
                            "{strategy:?}: lazy-load expr"
                        ),
                        other => panic!("{strategy:?}: lazy-loaded function: {other:?}"),
                    }
                    match inspect(*lib.r_baseenv, "sum") {
                        BindingState::Value(value) => {
                            assert_eq!((lib.rf_typeof)(value), SexpType::BuiltinSxp as i32)
                        }
                        other => panic!("{strategy:?}: base builtin: {other:?}"),
                    }
                }
            }

            eval_string(
                r#"
                if (!identical(.arf_evaluated, 0L)) stop("a binding was evaluated")
                invisible(NULL)
                "#,
            )
            .expect("inspection must not evaluate bindings");
        },
    );
}

#[test]
fn inspect_binding_rejects_names_r_cannot_install() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::inspect_binding_rejects_names_r_cannot_install"
        ),
        || {
            let lib = r_library().unwrap();
            let longest = "a".repeat(MAX_NAME_BYTES);
            let too_long = "a".repeat(MAX_NAME_BYTES + 1);
            let too_many_chars = "é".repeat(MAX_NAME_BYTES + 1);
            unsafe {
                for strategy in strategies(lib) {
                    let inspect =
                        |name: &str| inspect_binding_with(lib, *lib.r_globalenv, name, strategy);
                    for name in ["", &too_long, &too_many_chars, "a\0b"] {
                        assert!(
                            matches!(inspect(name), Err(HarpError::TypeMismatch { .. })),
                            "{strategy:?}: name of {} bytes must be rejected",
                            name.len()
                        );
                    }
                    assert_eq!(
                        inspect(&longest).unwrap(),
                        BindingState::Unbound,
                        "{strategy:?}"
                    );
                }
            }
            eval_string("invisible(NULL)").expect("R must still be usable");
        },
    );
}

/// The native encoding of R's current locale, as far as these tests care.
#[derive(Debug, PartialEq, Eq)]
enum NativeEncoding {
    Utf8,
    Latin1,
    Other,
}

fn native_encoding() -> NativeEncoding {
    let value = eval_string(
        r#"invisible(if (l10n_info()[["UTF-8"]]) 1L
            else if (isTRUE(l10n_info()[["Latin-1"]])) 2L else 3L)"#,
    )
    .expect("l10n_info should succeed");
    let lib = r_library().unwrap();
    match unsafe { scalar_integer(lib, value.sexp()) } {
        1 => NativeEncoding::Utf8,
        2 => NativeEncoding::Latin1,
        _ => NativeEncoding::Other,
    }
}

/// A name of more than the limit in UTF-8 bytes but not in characters is
/// left to R: it is too long in UTF-8 but fits in Latin-1.
#[test]
fn inspect_binding_leaves_converted_name_length_to_r() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::inspect_binding_leaves_converted_name_length_to_r"
        ),
        || {
            let lib = r_library().unwrap();
            let name = "é".repeat(MAX_NAME_BYTES / 2 + 1);
            let check = |encoding: &NativeEncoding| unsafe {
                for strategy in strategies(lib) {
                    let result = inspect_binding_with(lib, *lib.r_globalenv, &name, strategy);
                    match encoding {
                        NativeEncoding::Utf8 => assert!(
                            matches!(result, Err(HarpError::RError(_))),
                            "{strategy:?}: R must reject the name in UTF-8: {result:?}"
                        ),
                        NativeEncoding::Latin1 => assert_eq!(
                            result.unwrap(),
                            BindingState::Unbound,
                            "{strategy:?}: the name fits in Latin-1"
                        ),
                        NativeEncoding::Other => {}
                    }
                }
            };

            let encoding = native_encoding();
            eprintln!("initial native encoding: {encoding:?}");
            check(&encoding);

            // Also check a shrinking conversion where a Latin-1 locale exists.
            eval_string(
                r#"
                for (locale in c("en_US.ISO-8859-1", "en_US.iso88591", "de_DE.ISO-8859-1",
                                 "English_United States.1252")) {
                    if (nzchar(suppressWarnings(Sys.setlocale("LC_CTYPE", locale)))) break
                }
                invisible(NULL)
                "#,
            )
            .expect("locale switch attempt should succeed");
            let encoding = native_encoding();
            eprintln!("native encoding after trying Latin-1: {encoding:?}");
            if encoding == NativeEncoding::Latin1 {
                check(&encoding);
            }
            eval_string("invisible(NULL)").expect("R must still be usable");
        },
    );
}

/// Non-ASCII names match what R binds for the same string, also when the
/// string R used was not UTF-8.
#[test]
fn inspect_binding_matches_non_ascii_names() {
    with_r_in_subprocess(
        concat!(module_path!(), "::inspect_binding_matches_non_ascii_names"),
        || {
            eval_string(
                r#"
                .arf_env <- new.env()
                assign("été", 1L, envir = .arf_env)
                assign("日本", 2L, envir = .arf_env)
                assign(iconv("naïve", "UTF-8", "latin1"), 3L, envir = .arf_env)
                invisible(NULL)
                "#,
            )
            .expect("fixture setup should succeed");
            let lib = r_library().unwrap();
            unsafe {
                let env = global(lib, ".arf_env");
                for strategy in strategies(lib) {
                    for (name, expected) in [("été", 1), ("日本", 2), ("naïve", 3)] {
                        match inspect_binding_with(lib, env, name, strategy).unwrap() {
                            BindingState::Value(value) => {
                                assert_eq!(scalar_integer(lib, value), expected)
                            }
                            other => panic!("{strategy:?}: {name}: {other:?}"),
                        }
                    }
                    assert_eq!(
                        inspect_binding_with(lib, env, "ete", strategy).unwrap(),
                        BindingState::Unbound
                    );
                }
            }
        },
    );
}

/// In a locale that cannot represent a name, R binds it under its
/// `<U+XXXX>` escaped native form, and inspection finds the same binding.
/// A name that becomes too long once escaped is an R error, returned as
/// `Err` instead of unwinding through Rust.
#[test]
fn inspect_binding_converts_names_in_non_utf8_locale() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::inspect_binding_converts_names_in_non_utf8_locale"
        ),
        || {
            eval_string(
                r#"
                invisible(Sys.setlocale("LC_CTYPE", "C"))
                if (l10n_info()[["UTF-8"]]) stop("expected a non-UTF-8 locale")
                .arf_env <- new.env()
                assign("été", 1L, envir = .arf_env)
                if (!identical(ls(.arf_env), "<U+00E9>t<U+00E9>")) stop("unexpected native name")
                invisible(NULL)
                "#,
            )
            .expect("fixture setup should succeed");
            let lib = r_library().unwrap();
            // 2 bytes in UTF-8, 8 bytes once escaped.
            let expands = "é".repeat(MAX_NAME_BYTES / 4);
            unsafe {
                let env = global(lib, ".arf_env");
                for strategy in strategies(lib) {
                    match inspect_binding_with(lib, env, "été", strategy).unwrap() {
                        BindingState::Value(value) => assert_eq!(scalar_integer(lib, value), 1),
                        other => panic!("{strategy:?}: {other:?}"),
                    }
                    assert!(
                        matches!(
                            inspect_binding_with(lib, env, &expands, strategy),
                            Err(HarpError::RError(_))
                        ),
                        "{strategy:?}: an over-long converted name must be an error"
                    );
                }
            }
            eval_string("invisible(NULL)").expect("R must still be usable");
        },
    );
}

/// Every strategy reports promise chains (created by `...`) and
/// byte-compiled promise code the same way as `R_GetBindingType` and
/// `R_DelayedBindingExpression`: the innermost promise decides, and
/// expressions are never byte code.
#[test]
fn inspect_binding_follows_promise_chains_and_byte_code() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::inspect_binding_follows_promise_chains_and_byte_code"
        ),
        || {
            eval_string(
                r#"
                .arf_evaluated <- 0L
                bump <- function() assign(".arf_evaluated", .arf_evaluated + 1L, envir = globalenv())
                frame <- function(x) environment()
                compiled <- compiler::cmpfun(function() frame(bump() + 1))
                .arf_byte_code <- compiled()
                pass <- function(...) frame(...)
                .arf_chain <- pass(bump() + 2)
                force_then_pass <- function(...) { ..1; frame(...) }
                .arf_chain_forced <- force_then_pass(3)
                invisible(NULL)
                "#,
            )
            .expect("fixture setup should succeed");
            let lib = r_library().unwrap();
            unsafe {
                let byte_code = global(lib, ".arf_byte_code");
                let chain = global(lib, ".arf_chain");
                let chain_forced = global(lib, ".arf_chain_forced");
                for strategy in strategies(lib) {
                    match inspect_binding_with(lib, byte_code, "x", strategy).unwrap() {
                        BindingState::Delayed { expr, env } => {
                            assert!(is_call_to(lib, expr, "+"), "{strategy:?}: byte code expr");
                            assert_eq!((lib.rf_typeof)(env), SexpType::EnvSxp as i32);
                        }
                        other => panic!("{strategy:?}: byte-compiled promise: {other:?}"),
                    }
                    match inspect_binding_with(lib, chain, "x", strategy).unwrap() {
                        BindingState::Delayed { expr, env } => {
                            assert!(is_call_to(lib, expr, "+"), "{strategy:?}: chain expr");
                            assert_eq!(env, *lib.r_globalenv, "{strategy:?}: chain env");
                        }
                        other => panic!("{strategy:?}: promise chain: {other:?}"),
                    }
                    match inspect_binding_with(lib, chain_forced, "x", strategy).unwrap() {
                        BindingState::Forced(value) => assert_eq!(scalar_real(lib, value), 3.0),
                        other => panic!("{strategy:?}: forced promise chain: {other:?}"),
                    }
                }
            }
            eval_string(
                r#"
                if (!identical(.arf_evaluated, 0L)) stop("a promise was evaluated")
                invisible(NULL)
                "#,
            )
            .expect("inspection must not evaluate promises");
        },
    );
}
