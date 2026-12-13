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

use crate::error::{HarpError, HarpResult};
use crate::protect::RProtect;
use arf_libr::{BindingType, RLibrary, SEXP, SexpType, r_library};
use std::ffi::{CStr, CString};

#[cfg(test)]
mod tests;

/// The state of one binding in an environment frame.
///
/// Returned R objects are not protected: they stay reachable through the
/// binding while it is unchanged, so callers must protect them before
/// running anything that could modify the environment or allocate.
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
    let name_c = CString::new(name).map_err(|_| HarpError::TypeMismatch {
        expected: "name without null bytes".to_string(),
        actual: "name with null byte".to_string(),
    })?;

    unsafe {
        if !is_plain_environment(lib, env) {
            return Ok(BindingState::Unknown);
        }
        let symbol = (lib.rf_install)(name_c.as_ptr());

        match strategy {
            Strategy::BindingType => inspect_with_binding_type(lib, env, symbol),
            Strategy::Frame {
                exists_var_in_frame,
            } => inspect_with_frame(lib, env, symbol, &name_c, exists_var_in_frame),
        }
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

unsafe fn inspect_with_binding_type(
    lib: &RLibrary,
    env: SEXP,
    symbol: SEXP,
) -> HarpResult<BindingState> {
    let (Some(get_binding_type), Some(delayed_expr), Some(delayed_env), Some(get_var)) = (
        lib.r_get_binding_type,
        lib.r_delayed_binding_expression,
        lib.r_delayed_binding_environment,
        lib.r_get_var,
    ) else {
        return Ok(BindingState::Unknown);
    };

    unsafe {
        let state = match BindingType::from_raw(get_binding_type(symbol, env)) {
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
        };
        Ok(state)
    }
}

unsafe fn inspect_with_frame(
    lib: &RLibrary,
    env: SEXP,
    symbol: SEXP,
    name: &CStr,
    exists_var_in_frame: bool,
) -> HarpResult<BindingState> {
    unsafe {
        // `R_BindingIsActive` raises an R error for a missing binding, so
        // existence must be established first.
        let exists = match lib.r_exists_var_in_frame {
            Some(exists) if exists_var_in_frame => exists(env, symbol) != 0,
            _ => frame_has_name(lib, env, name),
        };
        if !exists {
            return Ok(BindingState::Unbound);
        }
        // `Rf_findVarInFrame` would call an active binding's function.
        if (lib.r_binding_is_active)(symbol, env) != 0 {
            return Ok(BindingState::Active);
        }

        let value = (lib.rf_findvar_in_frame)(env, symbol);
        if value == *lib.r_unboundvalue {
            return Ok(BindingState::Unbound);
        }
        if value == *lib.r_missingarg {
            return Ok(BindingState::Missing);
        }
        if (lib.rf_typeof)(value) != SexpType::PromSxp as i32 {
            return Ok(BindingState::Value(value));
        }

        let (Some(prvalue), Some(prcode), Some(prenv)) = (lib.prvalue, lib.prcode, lib.prenv)
        else {
            return Ok(BindingState::Unknown);
        };
        let forced = prvalue(value);
        if forced != *lib.r_unboundvalue {
            return Ok(BindingState::Forced(forced));
        }
        Ok(BindingState::Delayed {
            expr: prcode(value),
            env: prenv(value),
        })
    }
}

/// Whether the frame of `env` has a binding for `name`, by listing its names.
///
/// Listing reads only the names, so no binding is evaluated. Used where
/// `R_existsVarInFrame` is unavailable (before R 4.2.0).
unsafe fn frame_has_name(lib: &RLibrary, env: SEXP, name: &CStr) -> bool {
    let mut protect = RProtect::new();
    unsafe {
        let names = protect.protect((lib.r_ls_internal3)(env, 1, 0));
        let wanted = name.to_bytes();
        let vmax = (lib.vmaxget)();
        let found = (0..(lib.rf_xlength)(names)).any(|i| {
            let elt = (lib.string_elt)(names, i);
            CStr::from_ptr((lib.rf_translatecharutf8)(elt)).to_bytes() == wanted
        });
        (lib.vmaxset)(vmax);
        found
    }
}
