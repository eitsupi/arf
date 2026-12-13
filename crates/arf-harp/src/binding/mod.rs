//! Inspect one binding of an environment frame without evaluating it.
//!
//! Looking a name up in R can run arbitrary code: forcing a promise
//! evaluates its expression (for example, loading a lazy-loaded dataset),
//! and reading an active binding calls its function. [`inspect_binding`]
//! classifies a binding and returns what is already known about its value,
//! never forcing a promise or calling an active binding.
//!
//! R 4.6.0 added `R_GetBindingType` and related accessors for this purpose.
//! Older versions use the approach of ark's `harp::environment_iter`: check
//! that the binding exists, rule out active bindings, read the frame value,
//! and look inside promises with `PRVALUE`, `PRCODE`, and `PRENV`.
//!
//! Both approaches report promises the same way. A promise whose code is
//! another promise (as `...` creates when passing arguments on) is followed
//! to the innermost promise: it is [`BindingState::Forced`] when that
//! promise has a value, and otherwise [`BindingState::Delayed`] with the
//! innermost expression and environment. Byte-compiled promise code is
//! reported as the expression it was compiled from. A chain that loops back
//! on itself, which R never creates but `SET_PRCODE` can, is
//! [`BindingState::Unknown`] before R 4.6.0; `R_GetBindingType` raises an R
//! error for it, which is returned as an error.

use crate::error::{HarpError, HarpResult};
use crate::ffi::top_level_exec;
use arf_libr::{BindingType, CE_UTF8, RLibrary, SEXP, SexpType, r_library};
use std::ffi::{CStr, c_char, c_int};

#[cfg(test)]
mod tests;

/// The longest symbol name R accepts, in native-encoding bytes (R's
/// `MAXIDSIZE`).
const MAX_NAME_BYTES: usize = 10_000;

/// The state of one binding in an environment frame.
///
/// Returned R objects are not protected: they stay reachable through the
/// binding (or the promise it holds) while the binding is unchanged, so
/// callers must protect them before running anything that could modify the
/// environment or allocate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingState {
    /// The frame has no binding for the name.
    Unbound,
    /// An ordinary value.
    Value(SEXP),
    /// A promise that has already been forced, with its value.
    Forced(SEXP),
    /// A promise that has not been forced: its expression and the
    /// environment it would be evaluated in.
    Delayed { expr: SEXP, env: SEXP },
    /// An active binding. Its function is not called.
    Active,
    /// A missing function argument.
    Missing,
    /// The binding cannot be inspected without running code, for example
    /// because `env` is not an environment or is a user-defined database.
    Unknown,
}

/// How to read binding states from the running R.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Strategy {
    /// `R_GetBindingType` and friends (R 4.6.0 and later).
    BindingType,
    /// Frame lookup and promise accessors, checking existence with
    /// `R_existsVarInFrame` (R 4.2.0 and later) or else by listing names.
    Frame { exists_var_in_frame: bool },
}

impl Strategy {
    fn detect(lib: &RLibrary) -> Self {
        if lib.r_get_binding_type.is_some()
            && lib.r_delayed_binding_expression.is_some()
            && lib.r_delayed_binding_environment.is_some()
            && lib.r_get_var.is_some()
        {
            Strategy::BindingType
        } else {
            Strategy::Frame {
                exists_var_in_frame: lib.r_exists_var_in_frame.is_some(),
            }
        }
    }
}

/// Inspect the binding of `name` in the frame of `env` (enclosing
/// environments are not searched) without evaluating it.
///
/// `name` is matched as R matches a name given as a string, for example by
/// `get(name, envir = env, inherits = FALSE)`: it is converted to the
/// native encoding, so in a non-UTF-8 locale characters it cannot represent
/// become `<U+XXXX>` escapes. Names R can never use as symbols (empty,
/// containing a null byte, or of more than 10000 characters) are rejected
/// before calling R. R limits the converted name to 10000 bytes, which only
/// R can check because conversion can shrink or grow it; that and any other
/// R error during inspection is returned as an error, and R still prints its
/// message.
///
/// # Safety
/// Must be called on the R main thread with R initialized, and `env` must be
/// a valid R object kept reachable by the caller.
pub unsafe fn inspect_binding(env: SEXP, name: &str) -> HarpResult<BindingState> {
    let lib = r_library()?;
    unsafe { inspect_binding_with(lib, env, name, Strategy::detect(lib)) }
}

unsafe fn inspect_binding_with(
    lib: &RLibrary,
    env: SEXP,
    name: &str,
    strategy: Strategy,
) -> HarpResult<BindingState> {
    validate_name(name)?;
    let name_ptr = name.as_ptr().cast::<c_char>();
    // At most 4 bytes for each of at most `MAX_NAME_BYTES` characters.
    let name_len = name.len() as c_int;

    // Every call below can raise an R error (allocation, encoding
    // conversion), so they run under `R_ToplevelExec`. The closure owns
    // nothing with a destructor, and `name` outlives the call.
    unsafe {
        top_level_exec(move || {
            if !is_plain_environment(lib, env) {
                return BindingState::Unknown;
            }
            let symbol = install_utf8(lib, name_ptr, name_len);
            match strategy {
                Strategy::BindingType => inspect_with_binding_type(lib, env, symbol),
                Strategy::Frame {
                    exists_var_in_frame,
                } => inspect_with_frame(lib, env, symbol, exists_var_in_frame),
            }
        })
    }
}

/// Reject names that R would raise an error for in any locale.
///
/// Every character takes at least one byte in the native encoding, so a
/// name of more than `MAX_NAME_BYTES` characters is always too long. The
/// byte length is checked by R after conversion: a name of more than
/// `MAX_NAME_BYTES` UTF-8 bytes can fit in a single-byte encoding.
fn validate_name(name: &str) -> HarpResult<()> {
    let chars = name.chars().count();
    if chars == 0 || chars > MAX_NAME_BYTES || name.contains('\0') {
        return Err(HarpError::TypeMismatch {
            expected: format!(
                "a binding name of 1 to {MAX_NAME_BYTES} characters without null bytes"
            ),
            actual: format!("a name of {chars} characters"),
        });
    }
    Ok(())
}

/// The symbol for a UTF-8 name, converted to the native encoding as R does
/// for names given as strings. Symbols are never garbage collected.
///
/// # Safety
/// `name` must point to `len` bytes of valid UTF-8 without null bytes. May
/// raise an R error.
unsafe fn install_utf8(lib: &RLibrary, name: *const c_char, len: c_int) -> SEXP {
    unsafe {
        let charsxp = (lib.rf_protect)((lib.rf_mkcharlence)(name, len, CE_UTF8));
        let symbol = (lib.rf_installtrchar)(charsxp);
        (lib.rf_unprotect)(1);
        symbol
    }
}

/// Whether `env` is an environment whose frame R reads directly.
///
/// User-defined databases (`UserDefinedDatabase` objects, as created by
/// packages through R's object table API) answer lookups by calling package
/// code, so they are never inspected.
unsafe fn is_plain_environment(lib: &RLibrary, env: SEXP) -> bool {
    unsafe {
        if env.is_null() || (lib.rf_typeof)(env) != SexpType::EnvSxp as i32 {
            return false;
        }
        let class = (lib.rf_getattrib)(env, *lib.r_classsymbol);
        if (lib.rf_typeof)(class) != SexpType::StrSxp as i32 {
            return true;
        }
        let len = (lib.rf_xlength)(class);
        !(0..len).any(|i| {
            let elt = (lib.string_elt)(class, i);
            CStr::from_ptr((lib.r_charsxp)(elt)).to_bytes() == b"UserDefinedDatabase"
        })
    }
}

unsafe fn inspect_with_binding_type(lib: &RLibrary, env: SEXP, symbol: SEXP) -> BindingState {
    let (Some(get_binding_type), Some(delayed_expr), Some(delayed_env), Some(get_var)) = (
        lib.r_get_binding_type,
        lib.r_delayed_binding_expression,
        lib.r_delayed_binding_environment,
        lib.r_get_var,
    ) else {
        return BindingState::Unknown;
    };

    unsafe {
        match BindingType::from_raw(get_binding_type(symbol, env)) {
            Some(BindingType::Unbound) => BindingState::Unbound,
            Some(BindingType::Value) => BindingState::Value((lib.rf_findvar_in_frame)(env, symbol)),
            Some(BindingType::Missing) => BindingState::Missing,
            Some(BindingType::Delayed) => BindingState::Delayed {
                expr: delayed_expr(symbol, env),
                env: delayed_env(symbol, env),
            },
            // The promise is already forced, so reading it runs no code.
            Some(BindingType::Forced) => BindingState::Forced(get_var(symbol, env, 0)),
            Some(BindingType::Active) => BindingState::Active,
            None => BindingState::Unknown,
        }
    }
}

unsafe fn inspect_with_frame(
    lib: &RLibrary,
    env: SEXP,
    symbol: SEXP,
    exists_var_in_frame: bool,
) -> BindingState {
    unsafe {
        // `R_BindingIsActive` raises an R error for a missing binding, so
        // existence must be established first.
        let exists = match lib.r_exists_var_in_frame {
            Some(exists) if exists_var_in_frame => exists(env, symbol) != 0,
            _ => frame_has_symbol(lib, env, symbol),
        };
        if !exists {
            return BindingState::Unbound;
        }
        // `Rf_findVarInFrame` would call an active binding's function.
        if (lib.r_binding_is_active)(symbol, env) != 0 {
            return BindingState::Active;
        }

        let value = (lib.rf_findvar_in_frame)(env, symbol);
        if value == *lib.r_unboundvalue {
            return BindingState::Unbound;
        }
        if value == *lib.r_missingarg {
            return BindingState::Missing;
        }
        if (lib.rf_typeof)(value) != SexpType::PromSxp as i32 {
            return BindingState::Value(value);
        }

        let (Some(prvalue), Some(prcode), Some(prenv)) = (lib.prvalue, lib.prcode, lib.prenv)
        else {
            return BindingState::Unknown;
        };
        // Follow promises whose code is another promise. Forcing the outer
        // promise would only read the inner one, so the first value found
        // is the binding's value. R never creates a cycle, but code using
        // `SET_PRCODE` can, and R would then fail to force the promise.
        let mut promise = value;
        let mut visited = Vec::new();
        loop {
            if visited.contains(&promise) {
                return BindingState::Unknown;
            }
            visited.push(promise);
            let forced = prvalue(promise);
            if forced != *lib.r_unboundvalue {
                return BindingState::Forced(forced);
            }
            let code = prcode(promise);
            if (lib.rf_typeof)(code) != SexpType::PromSxp as i32 {
                return BindingState::Delayed {
                    expr: (lib.r_bytecode_expr)(code),
                    env: prenv(promise),
                };
            }
            promise = code;
        }
    }
}

/// Whether the frame of `env` has a binding for `symbol`, by listing its
/// names.
///
/// Listing reads only the names, so no binding is evaluated. Names are
/// compared with the symbol's own name, both converted to UTF-8 by R, so the
/// result agrees with `R_existsVarInFrame` in any locale. Used where
/// `R_existsVarInFrame` is unavailable (before R 4.2.0).
///
/// # Safety
/// May raise an R error.
unsafe fn frame_has_symbol(lib: &RLibrary, env: SEXP, symbol: SEXP) -> bool {
    unsafe {
        let names = (lib.rf_protect)((lib.r_ls_internal3)(env, 1, 0));
        let vmax = (lib.vmaxget)();
        let wanted = CStr::from_ptr((lib.rf_translatecharutf8)((lib.printname)(symbol)));
        let found = (0..(lib.rf_xlength)(names)).any(|i| {
            let elt = (lib.string_elt)(names, i);
            CStr::from_ptr((lib.rf_translatecharutf8)(elt)) == wanted
        });
        (lib.vmaxset)(vmax);
        (lib.rf_unprotect)(1);
        found
    }
}
