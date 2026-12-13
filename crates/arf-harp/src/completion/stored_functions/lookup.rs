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
use arf_libr::{RLibrary, SEXP, SexpType, r_library};
use std::collections::HashMap;

/// A candidate the lookup can resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lookup<'a> {
    /// A name, looked up from the global environment.
    Symbol(&'a str),
    /// `package::name`.
    Exported { package: &'a str, name: &'a str },
    /// `package:::name`.
    Internal { package: &'a str, name: &'a str },
}

/// Recognize a candidate the lookup resolves. Non-syntactic names (which
/// R's completion returns unquoted, and which never get parentheses) and
/// member access return `None`.
pub(crate) fn parse_lookup(candidate: &str) -> Option<Lookup<'_>> {
    if let Some((package, rest)) = candidate.split_once("::") {
        if !super::super::static_exports::is_package_name(package) {
            return None;
        }
        return match rest.strip_prefix(':') {
            Some(name) => is_syntactic_name(name).then_some(Lookup::Internal { package, name }),
            None => is_syntactic_name(rest).then_some(Lookup::Exported {
                package,
                name: rest,
            }),
        };
    }
    is_syntactic_name(candidate).then_some(Lookup::Symbol(candidate))
}

/// Whether R parses `name` as a single symbol: a letter or a dot not
/// followed by a digit, then letters, digits, dots and underscores, and not
/// a reserved word. Letters include non-ASCII ones, as in UTF-8 locales.
fn is_syntactic_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_alphabetic() || first == '.') {
        return false;
    }
    if first == '.' && chars.clone().next().is_some_and(|c| c.is_ascii_digit()) {
        return false;
    }
    chars.all(|c| c.is_alphanumeric() || c == '.' || c == '_') && !is_reserved(name)
}

fn is_reserved(name: &str) -> bool {
    matches!(
        name,
        "if" | "else"
            | "repeat"
            | "while"
            | "function"
            | "for"
            | "next"
            | "break"
            | "TRUE"
            | "FALSE"
            | "NULL"
            | "Inf"
            | "NaN"
            | "NA"
            | "NA_integer_"
            | "NA_real_"
            | "NA_character_"
            | "NA_complex_"
            | "in"
            | "..."
    ) || name
        .strip_prefix("..")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
}

/// The loaded namespaces seen during one batch of lookups.
#[derive(Default)]
pub(crate) struct Namespaces {
    loaded: HashMap<String, Option<SEXP>>,
}

impl Namespaces {
    /// The loaded namespace of `package`: `Some(None)` when it is not
    /// loaded, and `None` when that cannot be read without evaluation.
    fn get(&mut self, lib: &RLibrary, package: &str) -> Option<Option<SEXP>> {
        if let Some(&namespace) = self.loaded.get(package) {
            return Some(namespace);
        }
        let registry = unsafe { *lib.r_namespace_registry? };
        // SAFETY: on the R thread; the registry is never collected.
        let namespace = match unsafe { inspect_binding(registry, package) }.ok()? {
            BindingState::Unbound => None,
            BindingState::Value(namespace) => Some(namespace),
            _ => return None,
        };
        self.loaded.insert(package.to_owned(), namespace);
        Some(namespace)
    }

    /// Whether `package` is known not to be loaded.
    pub(crate) fn is_unloaded(&mut self, package: &str) -> bool {
        r_library().is_ok_and(|lib| self.get(lib, package) == Some(None))
    }
}

/// Whether `lookup` is known to be a function. A package whose namespace is
/// not loaded is not looked at here: see [`super::exported_function_kinds`].
///
/// # Safety
/// Must be called on the R main thread with R initialized.
pub(crate) unsafe fn is_function(lookup: Lookup<'_>, namespaces: &mut Namespaces) -> bool {
    let Ok(lib) = r_library() else {
        return false;
    };
    unsafe {
        match lookup {
            Lookup::Symbol(name) => find(lib, *lib.r_globalenv, name, true),
            Lookup::Internal { package, name } => match namespaces.get(lib, package) {
                Some(Some(namespace)) => find(lib, namespace, name, false),
                _ => false,
            },
            Lookup::Exported { package, name } => match namespaces.get(lib, package) {
                Some(Some(namespace)) => exported(lib, namespace, name),
                _ => false,
            },
        }
    }
}

/// `pkg::name` in a loaded namespace: an export is looked up from the
/// namespace under its internal name (so re-exports resolve through the
/// imports), and lazy data is never a known function.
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
            Some(internal) => match single_string(lib, internal) {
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

unsafe fn single_string(lib: &RLibrary, value: SEXP) -> Option<String> {
    unsafe {
        if (lib.rf_typeof)(value) != SexpType::StrSxp as i32 || (lib.rf_xlength)(value) != 1 {
            return None;
        }
        let element = (lib.string_elt)(value, 0);
        if element == *lib.r_na_string {
            return None;
        }
        std::ffi::CStr::from_ptr((lib.r_charsxp)(element))
            .to_str()
            .ok()
            .map(str::to_owned)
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
