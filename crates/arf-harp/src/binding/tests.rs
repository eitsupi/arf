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

/// What R finds for each of `.arf_names` when looked up by its UTF-8
/// spelling, as recorded by [`BIND_NAMES`]: `Some(position)` for a value,
/// `None` for no binding, and `Err(())` when R cannot convert the name.
fn r_lookups() -> Vec<Result<Option<i32>, ()>> {
    let value = eval_string("invisible(.arf_found)").expect(".arf_found should exist");
    let lib = r_library().unwrap();
    unsafe {
        (0..(lib.rf_xlength)(value.sexp()))
            .map(|i| match *(lib.integer)(value.sexp()).offset(i) {
                -1 => Err(()),
                0 => Ok(None),
                position => Ok(Some(position)),
            })
            .collect()
    }
}

/// Bind each of `.arf_names` to its position in `.arf_env` where R can,
/// then record in `.arf_found` what `get0()` finds for its UTF-8 spelling
/// (-1 for an R error), which is what inspecting that name must report.
/// The R source is ASCII with `\u` escapes, so the strings are UTF-8 (or
/// explicitly Latin-1) whatever the native encoding.
const BIND_NAMES: &str = r#"
    .arf_env <- new.env()
    for (i in seq_along(.arf_names)) {
        try(suppressWarnings(assign(.arf_names[[i]], i, envir = .arf_env)), silent = TRUE)
    }
    .arf_found <- vapply(.arf_names, function(name) {
        tryCatch(
            suppressWarnings(get0(enc2utf8(name), envir = .arf_env, inherits = FALSE,
                                  ifnotfound = 0L)),
            error = function(e) -1L
        )
    }, integer(1), USE.NAMES = FALSE)
    invisible(NULL)
"#;

/// Inspection of each of `names` (the UTF-8 spellings of `.arf_names`)
/// agrees with R's lookup of the same string.
unsafe fn assert_matches_r(lib: &RLibrary, names: &[&str]) {
    let expected = r_lookups();
    assert_eq!(expected.len(), names.len());
    unsafe {
        let env = global(lib, ".arf_env");
        for strategy in strategies(lib) {
            for (name, expected) in names.iter().zip(&expected) {
                let result = inspect_binding_with(lib, env, name, strategy);
                match (expected, result) {
                    (Ok(Some(position)), Ok(BindingState::Value(value))) => {
                        assert_eq!(scalar_integer(lib, value), *position, "{name}")
                    }
                    (Ok(None), Ok(BindingState::Unbound)) => {}
                    (Err(()), Err(HarpError::RError(_))) => {}
                    (expected, result) => {
                        panic!("{strategy:?}: {name}: R found {expected:?}, inspection {result:?}")
                    }
                }
            }
            assert_eq!(
                inspect_binding_with(lib, env, "ete", strategy).unwrap(),
                BindingState::Unbound
            );
        }
    }
}

/// Non-ASCII names match what R finds for the same string, also when the
/// binding was made from a Latin-1 string. Names the native encoding cannot
/// represent (such as CJK on Windows with a single-byte code page) are
/// treated as R treats them.
#[test]
fn inspect_binding_matches_non_ascii_names() {
    with_r_in_subprocess(
        concat!(module_path!(), "::inspect_binding_matches_non_ascii_names"),
        || {
            eval_string(&format!(
                r#".arf_names <- c("\u00e9t\u00e9", "\u65e5\u672c",
                    iconv("na\u00efve", "UTF-8", "latin1")){BIND_NAMES}"#
            ))
            .expect("fixture setup should succeed");
            let lib = r_library().unwrap();
            // Where the native encoding is UTF-8 or Latin-1, the Latin-1
            // names are found whichever encoding R was given them in.
            if matches!(
                native_encoding(),
                NativeEncoding::Utf8 | NativeEncoding::Latin1
            ) {
                let found = r_lookups();
                assert_eq!(found[0], Ok(Some(1)));
                assert_eq!(found[2], Ok(Some(3)));
            }
            unsafe { assert_matches_r(lib, &["été", "日本", "naïve"]) };
        },
    );
}

/// In the C locale, inspection finds the binding R created for a non-ASCII
/// name. On Unix R binds it under its `<U+XXXX>` escaped form, and a name
/// that becomes too long once escaped is an R error, returned as `Err`
/// instead of unwinding through Rust.
#[test]
fn inspect_binding_converts_names_in_c_locale() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::inspect_binding_converts_names_in_c_locale"
        ),
        || {
            eval_string(&format!(
                r#"invisible(Sys.setlocale("LC_CTYPE", "C"))
                .arf_names <- "\u00e9t\u00e9"{BIND_NAMES}"#
            ))
            .expect("fixture setup should succeed");
            let lib = r_library().unwrap();
            unsafe { assert_matches_r(lib, &["été"]) };

            if cfg!(unix) {
                eval_string(
                    r#"
                    if (l10n_info()[["UTF-8"]]) stop("expected a non-UTF-8 locale")
                    if (!identical(ls(.arf_env), "<U+00E9>t<U+00E9>")) stop("unexpected native name")
                    invisible(NULL)
                    "#,
                )
                .expect("R escapes the name in the C locale");
                // 2 bytes in UTF-8, 8 bytes once escaped.
                let expands = "é".repeat(MAX_NAME_BYTES / 4);
                unsafe {
                    let env = global(lib, ".arf_env");
                    for strategy in strategies(lib) {
                        assert!(
                            matches!(
                                inspect_binding_with(lib, env, &expands, strategy),
                                Err(HarpError::RError(_))
                            ),
                            "{strategy:?}: an over-long converted name must be an error"
                        );
                    }
                }
            }
            eval_string("invisible(NULL)").expect("R must still be usable");
        },
    );
}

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

/// A promise chain that loops back on itself (which only code calling
/// `SET_PRCODE` can create, and which R cannot force) never hangs
/// inspection. The frame-based strategy reports it as unknown; R 4.6's
/// `R_GetBindingType` raises an R error, returned as `Err`.
#[test]
fn inspect_binding_survives_promise_cycles() {
    with_r_in_subprocess(
        concat!(module_path!(), "::inspect_binding_survives_promise_cycles"),
        || {
            eval_string(
                r#"
                frame <- function(x) environment()
                pass <- function(...) frame(...)
                .arf_cycle <- pass(1 + 2)
                invisible(NULL)
                "#,
            )
            .expect("fixture setup should succeed");
            let lib = r_library().unwrap();
            unsafe {
                let set_prcode: unsafe extern "C" fn(SEXP, SEXP) = lib
                    .optional_symbol(b"SET_PRCODE\0")
                    .expect("SET_PRCODE is exported by every supported R");
                let prcode = lib.prcode.expect("PRCODE is exported by every supported R");
                let env = global(lib, ".arf_cycle");
                let x = CString::new("x").unwrap();
                let outer = (lib.rf_findvar_in_frame)(env, (lib.rf_install)(x.as_ptr()));
                let inner = prcode(outer);
                assert_eq!((lib.rf_typeof)(inner), SexpType::PromSxp as i32);
                set_prcode(inner, outer);

                for strategy in strategies(lib) {
                    let result = inspect_binding_with(lib, env, "x", strategy);
                    match strategy {
                        Strategy::Frame { .. } => {
                            assert_eq!(result.unwrap(), BindingState::Unknown, "{strategy:?}")
                        }
                        Strategy::BindingType => assert!(
                            matches!(result, Err(HarpError::RError(_))),
                            "{strategy:?}: {result:?}"
                        ),
                    }
                }
            }
            eval_string("invisible(NULL)").expect("R must still be usable");
        },
    );
}
