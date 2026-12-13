//! R FFI used by completion.

use crate::error::{HarpError, HarpResult};
use crate::escape_r_string;
use crate::ffi::{EvalPayload, eval_callback};
use crate::protect::RProtect;
use arf_libr::{ParseStatus, SEXP, r_library, r_nil_value};
use std::ffi::CString;

/// Get the names from a package's namespace.
///
/// For `::` access (`triple_colon = false`), returns exported names via
/// `getNamespaceExports()`. For `:::` access (`triple_colon = true`),
/// returns all namespace objects (including internals) via
/// `ls(asNamespace(), all.names = TRUE)`.
///
/// Returns an empty vector if the R evaluation fails (e.g., package not
/// installed). May return `Err` if the R runtime itself is unavailable.
pub fn get_namespace_exports(pkg: &str, triple_colon: bool) -> HarpResult<Vec<String>> {
    // For `:::`, list all namespace objects (including internals).
    // For `::`, only exported names.
    let code = if triple_colon {
        format!(
            r#"
            tryCatch({{
                ls(asNamespace("{pkg}"), all.names = TRUE)
            }}, error = function(e) character(0))
            "#,
            pkg = escape_r_string(pkg),
        )
    } else {
        format!(
            r#"
            tryCatch({{
                getNamespaceExports("{pkg}")
            }}, error = function(e) character(0))
            "#,
            pkg = escape_r_string(pkg),
        )
    };

    eval_names_in_base_env(&code)
}

/// Get the names of a package's lazy-loaded datasets (`LazyData`).
///
/// `pkg::name` also resolves these names, after the exports, so `::`
/// completion offers them too. Only the names are listed: the datasets'
/// promises are not forced.
///
/// Returns an empty vector if the R evaluation fails (e.g., package not
/// installed). May return `Err` if the R runtime itself is unavailable.
pub fn get_namespace_lazydata(pkg: &str) -> HarpResult<Vec<String>> {
    let code = format!(
        r#"
        tryCatch({{
            ls(getNamespaceInfo("{pkg}", "lazydata"), all.names = TRUE)
        }}, error = function(e) character(0))
        "#,
        pkg = escape_r_string(pkg),
    );

    eval_names_in_base_env(&code)
}

/// Evaluate R code that yields a character vector in the base environment.
///
/// Returns an empty vector if parsing or evaluation fails.
fn eval_names_in_base_env(code: &str) -> HarpResult<Vec<String>> {
    let _guard = super::SuppressStderrGuard::new();

    let lib = r_library()?;
    let mut protect = RProtect::new();

    unsafe {
        let code_cstring = CString::new(code).map_err(|_| HarpError::TypeMismatch {
            expected: "string without null bytes".to_string(),
            actual: "string with null byte".to_string(),
        })?;

        let code_sexp = protect.protect((lib.rf_mkstring)(code_cstring.as_ptr()));

        let mut status = ParseStatus::Null;
        let parsed = protect.protect((lib.r_parsevector)(
            code_sexp,
            -1,
            &mut status,
            r_nil_value()?,
        ));

        if status != ParseStatus::Ok {
            return Ok(vec![]);
        }

        let n_expr = (lib.rf_length)(parsed);
        if n_expr == 0 {
            return Ok(vec![]);
        }

        let expr = (lib.vector_elt)(parsed, 0);
        let base_env = *lib.r_baseenv;

        let mut payload = EvalPayload {
            expr,
            env: base_env,
            result: None,
        };

        let success = (lib.r_toplevelexec)(
            Some(eval_callback),
            &mut payload as *mut EvalPayload as *mut std::ffi::c_void,
        );
        arf_libr::finish_ipc_protected_evaluation();

        if success == 0 || payload.result.is_none() {
            return Ok(vec![]);
        }

        let result = protect.protect(payload.result.unwrap());

        extract_string_vector(result)
    }
}

/// Get R's built-in completions using utils package functions.
///
/// # Arguments
/// * `line` - The input line
/// * `cursor_pos` - Cursor position in the line
/// * `timeout_ms` - Timeout in milliseconds (0 = no timeout)
///
/// Uses `base::setTimeLimit()` to prevent slow completions from blocking the UI.
/// This is similar to the approach used in radian.
pub(super) fn get_r_builtin_completions(
    line: &str,
    cursor_pos: usize,
    timeout_ms: u64,
) -> HarpResult<Vec<String>> {
    let lib = r_library()?;
    let mut protect = RProtect::new();

    // Convert timeout to seconds for R's setTimeLimit
    let timeout_secs = timeout_ms as f64 / 1000.0;
    let use_timeout = timeout_ms > 0;

    unsafe {
        // Build R code to call completion functions
        // Note: .guessTokenFromLine() must be called before .completeToken()
        // to set the token in .CompletionEnv
        //
        // When timeout is enabled, wrap completeToken() with setTimeLimit()
        // to prevent slow completions from blocking the UI.
        // Use both cpu and elapsed time limits for better coverage.
        // transient = TRUE makes the limit apply only to this expression.
        let code = format!(
            r#"
            local({{
                utils:::.assignLinebuffer("{line}")
                utils:::.assignEnd({cursor_pos}L)
                utils:::.guessTokenFromLine()
                tryCatch({{
                    if ({use_timeout}) base::setTimeLimit(cpu = {timeout}, elapsed = {timeout}, transient = TRUE)
                    utils:::.completeToken()
                    if ({use_timeout}) base::setTimeLimit(cpu = Inf, elapsed = Inf, transient = FALSE)
                    utils:::.retrieveCompletions()
                }}, error = function(e) {{
                    if ({use_timeout}) base::setTimeLimit(cpu = Inf, elapsed = Inf, transient = FALSE)
                    character(0)
                }})
            }})
            "#,
            line = escape_r_string(line),
            cursor_pos = cursor_pos,
            use_timeout = if use_timeout { "TRUE" } else { "FALSE" },
            timeout = timeout_secs,
        );

        let code_cstring = CString::new(code).map_err(|_| HarpError::TypeMismatch {
            expected: "valid UTF-8".to_string(),
            actual: "string with null byte".to_string(),
        })?;

        let code_sexp = protect.protect((lib.rf_mkstring)(code_cstring.as_ptr()));

        // Parse the code
        let mut status = ParseStatus::Null;
        let parsed = protect.protect((lib.r_parsevector)(
            code_sexp,
            -1,
            &mut status,
            r_nil_value()?,
        ));

        if status != ParseStatus::Ok {
            return Ok(vec![]);
        }

        // Get the first expression
        let n_expr = (lib.rf_length)(parsed);
        if n_expr == 0 {
            return Ok(vec![]);
        }

        let expr = (lib.vector_elt)(parsed, 0);
        let base_env = *lib.r_baseenv;

        // Evaluate using R_ToplevelExec for safe error handling
        let mut payload = EvalPayload {
            expr,
            env: base_env,
            result: None,
        };

        let success = (lib.r_toplevelexec)(
            Some(eval_callback),
            &mut payload as *mut EvalPayload as *mut std::ffi::c_void,
        );
        arf_libr::finish_ipc_protected_evaluation();

        if success == 0 || payload.result.is_none() {
            return Ok(vec![]);
        }

        let result = protect.protect(payload.result.unwrap());

        // Convert result to Vec<String>
        extract_string_vector(result)
    }
}

/// Get the token being completed from the line.
pub fn get_token(line: &str, cursor_pos: usize) -> HarpResult<String> {
    // Suppress R console output during token extraction
    let _guard = super::SuppressStderrGuard::new();

    let lib = r_library()?;
    let mut protect = RProtect::new();

    unsafe {
        let code = format!(
            r#"
            local({{
                utils:::.assignLinebuffer("{}")
                utils:::.assignEnd({}L)
                utils:::.guessTokenFromLine()
            }})
            "#,
            escape_r_string(line),
            cursor_pos
        );

        let code_cstring = CString::new(code).map_err(|_| HarpError::TypeMismatch {
            expected: "valid UTF-8".to_string(),
            actual: "string with null byte".to_string(),
        })?;

        let code_sexp = protect.protect((lib.rf_mkstring)(code_cstring.as_ptr()));

        // Parse and evaluate
        let mut status = ParseStatus::Null;
        let parsed = protect.protect((lib.r_parsevector)(
            code_sexp,
            -1,
            &mut status,
            r_nil_value()?,
        ));

        if status != ParseStatus::Ok {
            return Ok(String::new());
        }

        let n_expr = (lib.rf_length)(parsed);
        if n_expr == 0 {
            return Ok(String::new());
        }

        let expr = (lib.vector_elt)(parsed, 0);
        let base_env = *lib.r_baseenv;

        let mut payload = EvalPayload {
            expr,
            env: base_env,
            result: None,
        };

        let success = (lib.r_toplevelexec)(
            Some(eval_callback),
            &mut payload as *mut EvalPayload as *mut std::ffi::c_void,
        );
        arf_libr::finish_ipc_protected_evaluation();

        if success == 0 || payload.result.is_none() {
            return Ok(String::new());
        }

        let result = protect.protect(payload.result.unwrap());

        // Extract single string
        extract_single_string(result)
    }
}

/// Extract a character vector to Vec<String>.
unsafe fn extract_string_vector(sexp: SEXP) -> HarpResult<Vec<String>> {
    let lib = r_library()?;

    unsafe {
        // Check if it's a string vector
        if (lib.rf_isstring)(sexp) == 0 {
            return Ok(vec![]);
        }

        let len = (lib.rf_length)(sexp) as isize;
        let mut result = Vec::with_capacity(len as usize);

        for i in 0..len {
            let elt = (lib.string_elt)(sexp, i);
            let cstr = (lib.r_charsxp)(elt);
            if !cstr.is_null()
                && let Ok(s) = std::ffi::CStr::from_ptr(cstr).to_str()
            {
                result.push(s.to_string());
            }
        }

        Ok(result)
    }
}

/// Extract a single string from SEXP.
unsafe fn extract_single_string(sexp: SEXP) -> HarpResult<String> {
    let lib = r_library()?;

    unsafe {
        if (lib.rf_isstring)(sexp) == 0 || (lib.rf_length)(sexp) == 0 {
            return Ok(String::new());
        }

        let elt = (lib.string_elt)(sexp, 0);
        let cstr = (lib.r_charsxp)(elt);
        if cstr.is_null() {
            return Ok(String::new());
        }

        match std::ffi::CStr::from_ptr(cstr).to_str() {
            Ok(s) => Ok(s.to_string()),
            Err(_) => Ok(String::new()),
        }
    }
}

/// Check if the given names are functions in R.
///
/// Returns a vector of booleans indicating whether each name is known to be
/// a function. `pkg::name` candidates of a package whose namespace is not
/// loaded are classified from the installed code database without loading
/// it (see [`super::stored_functions`]); a name whose type is unknown there
/// is reported as not a function. The remaining names are checked in a
/// single R call.
///
/// # Arguments
/// * `names` - The names to check
///
/// # Note
/// For performance, callers should limit the number of names checked.
/// Checking ~50 names takes <1ms, but thousands can take 100+ms.
pub fn check_if_functions(names: &[&str]) -> HarpResult<Vec<bool>> {
    let mut result = vec![false; names.len()];
    let mut in_r: Vec<(usize, &str)> = Vec::new();
    let mut unloaded: std::collections::BTreeMap<&str, Vec<(usize, &str)>> =
        std::collections::BTreeMap::new();
    let mut loaded_cache = std::collections::HashMap::new();
    for (index, name) in names.iter().enumerate() {
        match super::stored_functions::unloaded_export(name, &mut loaded_cache) {
            Some((package, export)) => unloaded.entry(package).or_default().push((index, export)),
            None => in_r.push((index, name)),
        }
    }

    for (package, entries) in unloaded {
        let exports: Vec<&str> = entries.iter().map(|(_, export)| *export).collect();
        let kinds = super::stored_functions::exported_function_kinds(package, &exports);
        for ((index, _), kind) in entries.iter().zip(kinds) {
            result[*index] = kind == super::stored_functions::FunctionKind::Function;
        }
    }

    if !in_r.is_empty() {
        let r_names: Vec<&str> = in_r.iter().map(|(_, name)| *name).collect();
        let checked = check_if_functions_in_r(&r_names)?;
        for ((index, _), is_function) in in_r.iter().zip(checked) {
            result[*index] = is_function;
        }
    }
    Ok(result)
}

/// Check names with R in a single call, evaluating only lookups.
fn check_if_functions_in_r(names: &[&str]) -> HarpResult<Vec<bool>> {
    if names.is_empty() {
        return Ok(vec![]);
    }

    // Suppress R console output during function checking
    let _guard = super::SuppressStderrGuard::new();

    let lib = r_library()?;
    let mut protect = RProtect::new();

    // Build R code to check all names at once
    // Using mode(get0(x, inherits=TRUE)) == "function" for each name
    let names_r: Vec<String> = names
        .iter()
        .map(|n| format!(r#""{}""#, escape_r_string(n)))
        .collect();
    let names_vector = names_r.join(", ");

    let code = format!(
        r#"
        local({{
            names <- c({})
            # Candidates usually share one left-hand side (e.g. `x$a`,
            # `x$b`), so evaluate each distinct one only once.
            lhs_cache <- new.env(hash = TRUE, parent = emptyenv())
            # Only lookups may be evaluated: a name, `pkg::name`,
            # `pkg:::name`, and `$`, `@`, `[[` or `[` access with literal
            # operands. Candidates such as `length<-.difftime` parse as
            # assignments (`length <- .difftime`) and must never run.
            is_lookup <- function(e) {{
                if (is.symbol(e)) return(TRUE)
                if (!is.call(e) || !is.symbol(e[[1L]])) return(FALSE)
                args <- as.list(e)[-1L]
                is_name <- function(a) is.symbol(a) || (is.character(a) && length(a) == 1L)
                is_index <- function(a) is.atomic(a) && length(a) == 1L
                switch(as.character(e[[1L]]),
                    "::" = , ":::" = length(args) == 2L &&
                        is_name(args[[1L]]) && is_name(args[[2L]]),
                    "$" = , "@" = length(args) == 2L &&
                        is_lookup(args[[1L]]) && is_name(args[[2L]]),
                    "[[" = , "[" = length(args) >= 2L && is_lookup(args[[1L]]) &&
                        all(vapply(args[-1L], is_index, logical(1))),
                    FALSE)
            }}
            # `pkg::name` also resolves a package's lazy data, whose type is
            # known only after loading it. Completion never loads data to
            # decide on parentheses, so such names are not evaluated.
            exports_cache <- new.env(hash = TRUE, parent = emptyenv())
            is_lazydata_only <- function(pkg, name) {{
                if (!exists(pkg, envir = exports_cache, inherits = FALSE)) {{
                    assign(pkg, getNamespaceExports(pkg), envir = exports_cache)
                }}
                if (name %in% get(pkg, envir = exports_cache, inherits = FALSE)) {{
                    return(FALSE)
                }}
                lazydata <- tryCatch(
                    getNamespaceInfo(pkg, "lazydata"),
                    error = function(e) NULL
                )
                is.environment(lazydata) &&
                    exists(name, envir = lazydata, inherits = FALSE)
            }}
            vapply(names, function(n) {{
                # Evaluate the parsed expression to handle simple names,
                # pkg::func, and obj$member syntax.
                tryCatch({{
                    exprs <- parse(text = n, keep.source = FALSE)
                    if (length(exprs) != 1L || !is_lookup(exprs[[1L]])) return(FALSE)
                    expr <- exprs[[1L]]
                    # Never load a namespace just to decide on parentheses:
                    # static candidates can name packages that are not loaded.
                    if (is.call(expr) && (identical(expr[[1L]], as.name("::")) ||
                        identical(expr[[1L]], as.name(":::"))) &&
                        !isNamespaceLoaded(as.character(expr[[2L]]))) {{
                        return(FALSE)
                    }}
                    if (is.call(expr) && identical(expr[[1L]], as.name("::")) &&
                        is_lazydata_only(as.character(expr[[2L]]), as.character(expr[[3L]]))) {{
                        return(FALSE)
                    }}
                    env <- globalenv()
                    if (is.call(expr) && length(expr) == 3L &&
                        identical(expr[[1L]], as.name("$"))) {{
                        key <- paste(deparse(expr[[2L]]), collapse = "\n")
                        if (!exists(key, envir = lhs_cache, inherits = FALSE)) {{
                            assign(key, tryCatch(
                                list(value = eval(expr[[2L]], env)),
                                error = function(e) NULL
                            ), envir = lhs_cache)
                        }}
                        cached <- get(key, envir = lhs_cache, inherits = FALSE)
                        if (is.null(cached)) return(FALSE)
                        lhs <- cached$value
                        member <- expr[[3L]]
                        if (is.symbol(member)) member <- as.character(member)
                        # Never force an active binding just to decide
                        # whether to append parentheses: it may be
                        # expensive or have side effects.
                        if (is.environment(lhs) && is.character(member) &&
                            length(member) == 1L &&
                            exists(member, envir = lhs, inherits = FALSE) &&
                            bindingIsActive(member, lhs)) {{
                            return(FALSE)
                        }}
                        # Reuse the evaluated lhs so `$` methods still
                        # dispatch without evaluating the lhs twice.
                        expr <- call("$", lhs, expr[[3L]])
                    }}
                    is.function(eval(expr, env))
                }}, error = function(e) FALSE)
            }}, logical(1), USE.NAMES = FALSE)
        }})
        "#,
        names_vector
    );

    unsafe {
        let code_cstring = CString::new(code).map_err(|_| HarpError::TypeMismatch {
            expected: "valid UTF-8".to_string(),
            actual: "string with null byte".to_string(),
        })?;

        let code_sexp = protect.protect((lib.rf_mkstring)(code_cstring.as_ptr()));

        // Parse the code
        let mut status = ParseStatus::Null;
        let parsed = protect.protect((lib.r_parsevector)(
            code_sexp,
            -1,
            &mut status,
            r_nil_value()?,
        ));

        if status != ParseStatus::Ok {
            return Ok(vec![false; names.len()]);
        }

        let n_expr = (lib.rf_length)(parsed);
        if n_expr == 0 {
            return Ok(vec![false; names.len()]);
        }

        let expr = (lib.vector_elt)(parsed, 0);
        let global_env = *lib.r_globalenv;

        let mut payload = EvalPayload {
            expr,
            env: global_env,
            result: None,
        };

        let success = (lib.r_toplevelexec)(
            Some(eval_callback),
            &mut payload as *mut EvalPayload as *mut std::ffi::c_void,
        );
        arf_libr::finish_ipc_protected_evaluation();

        if success == 0 || payload.result.is_none() {
            return Ok(vec![false; names.len()]);
        }

        let result = protect.protect(payload.result.unwrap());

        // Extract logical vector
        extract_logical_vector(result, names.len())
    }
}

/// R's LGLSXP type code (logical vector).
const LGLSXP: i32 = 10;

/// Extract a logical vector to Vec<bool>.
unsafe fn extract_logical_vector(sexp: SEXP, expected_len: usize) -> HarpResult<Vec<bool>> {
    let lib = r_library()?;

    unsafe {
        // Check if it's a logical vector using TYPEOF
        if (lib.rf_typeof)(sexp) != LGLSXP {
            return Ok(vec![false; expected_len]);
        }

        let len = (lib.rf_length)(sexp) as usize;
        if len != expected_len {
            return Ok(vec![false; expected_len]);
        }

        let ptr = (lib.logical)(sexp);
        let mut result = Vec::with_capacity(len);

        for i in 0..len {
            // R's TRUE is 1, FALSE is 0, NA is INT_MIN
            let val = *ptr.add(i);
            result.push(val == 1);
        }

        Ok(result)
    }
}
