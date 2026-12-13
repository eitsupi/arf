use super::*;
use crate::eval_string;
use crate::test_support::with_r_in_subprocess;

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
