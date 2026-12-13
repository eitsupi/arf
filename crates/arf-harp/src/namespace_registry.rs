//! Read R's registry of loaded namespaces without evaluating anything.
//!
//! `isNamespaceLoaded()` and `asNamespace()` are R calls; completion needs
//! the answer without evaluating R code, so the registry environment is
//! read with [`crate::binding::inspect_binding`].

use crate::binding::{BindingState, inspect_binding};
use arf_libr::{SEXP, r_library};

/// The namespace environment of `package`: `Some(Some(env))` when it is
/// loaded, `Some(None)` when it is not, and `None` when that cannot be read
/// without evaluation (the registry symbol is unavailable or the entry is
/// not an ordinary value).
///
/// Must be called on the R main thread. The returned environment is
/// reachable from the registry while the namespace stays loaded.
pub fn loaded_namespace(package: &str) -> Option<Option<SEXP>> {
    let lib = r_library().ok()?;
    let registry = unsafe { *lib.r_namespace_registry? };
    // SAFETY: on the R thread; the registry is a global environment that is
    // never collected.
    match unsafe { inspect_binding(registry, package) }.ok()? {
        BindingState::Unbound => Some(None),
        BindingState::Value(namespace) => Some(Some(namespace)),
        _ => None,
    }
}

/// Whether the namespace of `package` is loaded, or `None` when that cannot
/// be read without evaluation. Must be called on the R main thread.
pub fn namespace_is_loaded(package: &str) -> Option<bool> {
    loaded_namespace(package).map(|namespace| namespace.is_some())
}
