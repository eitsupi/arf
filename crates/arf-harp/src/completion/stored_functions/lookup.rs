//! Decide whether a name, `pkg::name` or `pkg:::name` candidate is a
//! function by reading bindings, never evaluating them.
//!
//! The lookup follows the rules R uses to evaluate these expressions in the
//! global environment, but reads each binding with
//! [`crate::binding::inspect_binding`]: values and forced promises are
//! checked directly, unforced promises reading a package's code database are
//! classified with [`super::delayed_function_kind`], and anything else
//! (other promises, active bindings, lazy data, user-defined databases) is
//! not known to be a function. The first binding found decides, as in R.

use super::{FunctionKind, delayed_function_kind};
use crate::binding::{BindingState, inspect_binding};
use crate::ffi::top_level_exec;
use arf_libr::{CE_UTF8, ParseStatus, RLibrary, SEXP, SexpType, r_library};
use std::collections::HashMap;
use std::ffi::CStr;

/// A candidate the lookup can resolve.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Lookup<T> {
    /// A name, looked up from the global environment.
    Symbol(T),
    /// `package::name`.
    Exported { package: T, name: T },
    /// `package:::name`.
    Internal { package: T, name: T },
    /// Member access handled by the existing R lookup.
    Member,
}

/// Parse a single expression without evaluating it. The parser handles R's
/// locale rules and decodes backtick escapes before we inspect the binding.
pub(crate) fn parse_lookup(lib: &RLibrary, candidate: &str) -> Option<Lookup<String>> {
    if candidate.is_empty() || candidate.contains('\0') {
        return None;
    }
    let len = candidate.len().try_into().ok()?;
    let bytes = candidate.as_ptr();
    // SAFETY: the input outlives the call. Any names returned from the
    // callback are interned symbols, which do not need GC protection.
    let parsed = unsafe {
        top_level_exec(move || {
            let string = (lib.rf_protect)((lib.rf_mkcharlence)(bytes.cast(), len, CE_UTF8));
            let source = (lib.rf_protect)((lib.rf_scalarstringmaybe)(string));
            let mut status = ParseStatus::Null;
            let expressions = (lib.rf_protect)((lib.r_parsevector)(
                source,
                -1,
                &mut status,
                *lib.r_nilvalue,
            ));
            let result = if status == ParseStatus::Ok && (lib.rf_xlength)(expressions) == 1 {
                lookup_expression(lib, (lib.vector_elt)(expressions, 0))
            } else {
                None
            };
            (lib.rf_unprotect)(3);
            result
        })
    }
    .ok()??;
    let name = |symbol| symbol_name(lib, symbol);
    let package = |symbol| {
        name(symbol).filter(|package| super::super::static_exports::is_package_name(package))
    };
    match parsed {
        Lookup::Symbol(symbol) => {
            let name = name(symbol)?;
            // These symbols refer to variadic arguments, not ordinary names.
            if name == "..."
                || name.strip_prefix("..").is_some_and(|rest| {
                    !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit())
                })
            {
                return None;
            }
            Some(Lookup::Symbol(name))
        }
        Lookup::Exported {
            package: pkg,
            name: sym,
        } => Some(Lookup::Exported {
            package: package(pkg)?,
            name: name(sym)?,
        }),
        Lookup::Internal {
            package: pkg,
            name: sym,
        } => Some(Lookup::Internal {
            package: package(pkg)?,
            name: name(sym)?,
        }),
        Lookup::Member => Some(Lookup::Member),
    }
}

/// Extract symbols from the supported expression shapes. The expression
/// must be reachable from the protected parse result.
unsafe fn lookup_expression(lib: &RLibrary, expression: SEXP) -> Option<Lookup<SEXP>> {
    unsafe {
        match (lib.rf_typeof)(expression) {
            t if t == SexpType::SymSxp as i32 => return Some(Lookup::Symbol(expression)),
            t if t == SexpType::LangSxp as i32 => {}
            _ => return None,
        }
        let operator = (lib.car)(expression);
        if (lib.rf_typeof)(operator) != SexpType::SymSxp as i32 {
            return None;
        }
        let operator = CStr::from_ptr((lib.r_charsxp)((lib.printname)(operator))).to_bytes();
        match operator {
            b"$" | b"@" | b"[[" | b"[" => Some(Lookup::Member),
            b"::" | b":::" if (lib.rf_length)(expression) == 3 => {
                let args = (lib.cdr)(expression);
                let package = namespace_operand(lib, (lib.car)(args))?;
                let name = namespace_operand(lib, (lib.car)((lib.cdr)(args)))?;
                if operator == b"::" {
                    Some(Lookup::Exported { package, name })
                } else {
                    Some(Lookup::Internal { package, name })
                }
            }
            _ => None,
        }
    }
}

/// Both symbols and string literals can appear on either side of `::`.
unsafe fn namespace_operand(lib: &RLibrary, operand: SEXP) -> Option<SEXP> {
    unsafe {
        match (lib.rf_typeof)(operand) {
            t if t == SexpType::SymSxp as i32 => Some(operand),
            t if t == SexpType::StrSxp as i32 && (lib.rf_xlength)(operand) == 1 => {
                Some((lib.rf_installtrchar)((lib.string_elt)(operand, 0)))
            }
            _ => None,
        }
    }
}

/// Copy the name of an interned symbol before R reclaims the UTF-8 buffer.
fn symbol_name(lib: &RLibrary, symbol: SEXP) -> Option<String> {
    let mut name = Vec::new();
    let out = &mut name as *mut Vec<u8>;
    // SAFETY: the symbol is interned. The output stays outside the callback
    // and is only accessed once the potentially fallible R call returns.
    unsafe {
        top_level_exec(move || {
            let mark = (lib.vmaxget)();
            let name = (lib.rf_translatecharutf8)((lib.printname)(symbol));
            (*out).extend_from_slice(CStr::from_ptr(name).to_bytes());
            (lib.vmaxset)(mark);
        })
    }
    .ok()?;
    String::from_utf8(name).ok()
}

/// The loaded namespaces seen during one batch of lookups.
#[derive(Default)]
pub(crate) struct Namespaces {
    loaded: HashMap<String, Option<SEXP>>,
}

impl Namespaces {
    /// The loaded namespace of `package`: `Some(None)` when it is not
    /// loaded, and `None` when that cannot be read without evaluation.
    fn get(&mut self, package: &str) -> Option<Option<SEXP>> {
        if let Some(&namespace) = self.loaded.get(package) {
            return Some(namespace);
        }
        let namespace = crate::namespace_registry::loaded_namespace(package)?;
        self.loaded.insert(package.to_owned(), namespace);
        Some(namespace)
    }

    /// Whether `package` is known not to be loaded.
    pub(crate) fn is_unloaded(&mut self, package: &str) -> bool {
        self.get(package) == Some(None)
    }
}

/// Whether `lookup` is known to be a function. A package whose namespace is
/// not loaded is not looked at here: see [`super::exported_function_kinds`].
///
/// # Safety
/// Must be called on the R main thread with R initialized.
pub(crate) unsafe fn is_function(lookup: &Lookup<String>, namespaces: &mut Namespaces) -> bool {
    let Ok(lib) = r_library() else {
        return false;
    };
    unsafe {
        match lookup {
            Lookup::Member => false,
            Lookup::Symbol(name) => find(lib, *lib.r_globalenv, name, true),
            Lookup::Internal { package, name } => match namespaces.get(package) {
                Some(Some(namespace)) => find(lib, namespace, name, false),
                _ => false,
            },
            Lookup::Exported { package, name } => match namespaces.get(package) {
                Some(Some(namespace)) => exported(lib, namespace, name),
                _ => false,
            },
        }
    }
}

/// `pkg::name` in a loaded namespace: an export is looked up from the
/// namespace under its internal name (so re-exports resolve through the
/// imports). Skip lazy data to avoid forcing it for parentheses.
unsafe fn exported(lib: &RLibrary, namespace: SEXP, name: &str) -> bool {
    unsafe {
        if namespace == *lib.r_basenamespace {
            return find(lib, namespace, name, false);
        }
        let Some(info) = value_in_frame(namespace, ".__NAMESPACE__.") else {
            return false;
        };
        let Some(exports) = value_in_frame(info, "exports") else {
            return false;
        };
        match value_in_frame(exports, name) {
            Some(internal) => match super::promise::scalar_utf8_string(lib, internal) {
                Some(internal) => find(lib, namespace, &internal, true),
                None => false,
            },
            // Lazy data, or not exported at all.
            None => false,
        }
    }
}

/// The ordinary value bound to `name` in the frame of `env`.
unsafe fn value_in_frame(env: SEXP, name: &str) -> Option<SEXP> {
    match unsafe { inspect_binding(env, name) }.ok()? {
        BindingState::Value(value) => Some(value),
        _ => None,
    }
}

/// Look `name` up from `env`, through its enclosing environments when
/// `inherits`, and classify the first binding found.
unsafe fn find(lib: &RLibrary, mut env: SEXP, name: &str, inherits: bool) -> bool {
    unsafe {
        loop {
            if env.is_null() || env == *lib.r_emptyenv {
                return false;
            }
            match inspect_binding(env, name) {
                Ok(BindingState::Unbound) if inherits => env = (lib.enclos)(env),
                Ok(state) => return state_is_function(lib, state),
                Err(_) => return false,
            }
        }
    }
}

unsafe fn state_is_function(lib: &RLibrary, state: BindingState) -> bool {
    unsafe {
        match state {
            BindingState::Value(value) | BindingState::Forced(value) => {
                let kind = (lib.rf_typeof)(value);
                kind == SexpType::ClosSxp as i32
                    || kind == SexpType::BuiltinSxp as i32
                    || kind == SexpType::SpecialSxp as i32
            }
            BindingState::Delayed { expr, env } => {
                delayed_function_kind(expr, env) == FunctionKind::Function
            }
            BindingState::Unbound
            | BindingState::Active
            | BindingState::Missing
            | BindingState::Unknown => false,
        }
    }
}
