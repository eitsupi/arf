//! Decide whether a binding is a function from the installed code database,
//! without loading a namespace or forcing a lazy-load promise.
//!
//! Installed packages keep their R objects in `R/<pkg>.rdb`, indexed by
//! `R/<pkg>.rdx`. A loaded namespace binds each of them to an unforced
//! promise `lazyLoadDBfetch(key, datafile, compressed, envhook)` that reads
//! the record at `key`. This module reads only the stored type of a record:
//! closures, builtins and specials are functions, other known types are not,
//! and anything else is [`FunctionKind::Unknown`], which callers treat as
//! "not known to be a function" without evaluating anything.
//!
//! Two entry points exist:
//!
//! - [`exported_function_kinds`] looks up `pkg::name` by name for a package
//!   whose namespace is not loaded. Only explicit exports whose source
//!   binding is a single local binding are resolved; re-exports, imports,
//!   pattern-only exports, lazy data and ambiguous names are unknown. The
//!   stored value can differ from the loaded one when `.onLoad` assigns the
//!   binding: then the stored type (often `NULL`) is reported.
//! - [`delayed_function_kind`] inspects an unforced promise bound in a
//!   loaded environment. The promise names its record directly, so the
//!   result is the type the promise would produce.

mod db;
mod promise;
#[cfg(test)]
mod tests;

use crate::binding::{BindingState, inspect_binding};
use crate::lib_paths::{cached_lib_paths, installed_package_dir};
use arf_libr::r_library;
use rd_rds::package::{MetadataField, NamespaceMetadata, StoredKind};
use std::collections::{BTreeSet, HashMap};

pub use promise::delayed_function_kind;

/// Whether a binding is known to be a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunctionKind {
    /// A closure, builtin or special.
    Function,
    /// A value of a known type that is not a function.
    NotFunction,
    /// Not known without evaluating R code.
    Unknown,
}

impl FunctionKind {
    /// Classify a stored object type.
    pub fn from_stored_kind(kind: StoredKind) -> Self {
        match kind {
            StoredKind::Closure | StoredKind::BuiltIn | StoredKind::Special => Self::Function,
            // S4 functions are stored as closures, so an S4SXP object is not
            // a function.
            StoredKind::Nil
            | StoredKind::Sym
            | StoredKind::PairList
            | StoredKind::Env
            | StoredKind::Char
            | StoredKind::Logical
            | StoredKind::Integer
            | StoredKind::Real
            | StoredKind::Complex
            | StoredKind::String
            | StoredKind::List
            | StoredKind::Raw
            | StoredKind::ExtPtr
            | StoredKind::WeakRef
            | StoredKind::Lang
            | StoredKind::DotDotDot
            | StoredKind::ByteCode
            | StoredKind::S4
            | StoredKind::Package
            | StoredKind::Namespace => Self::NotFunction,
            // Persistent references and promises stand for other objects.
            _ => Self::Unknown,
        }
    }
}

/// Classify the exports `names` of `package` from its installed files.
///
/// Meant for a package whose namespace is not loaded: nothing is evaluated
/// and nothing is loaded. Each name gets [`FunctionKind::Unknown`] unless it
/// is an explicit export resolving to exactly one local stored binding.
pub fn exported_function_kinds(package: &str, names: &[&str]) -> Vec<FunctionKind> {
    let unknown = || vec![FunctionKind::Unknown; names.len()];
    let paths = cached_lib_paths();
    let Some(package_dir) = installed_package_dir(&paths, package) else {
        return unknown();
    };
    let Ok(metadata) = NamespaceMetadata::read_installed(&package_dir) else {
        return unknown();
    };
    let MetadataField::Present(exports) = metadata.declared_exports() else {
        return unknown();
    };
    let Some(database) = db::open(&package_dir) else {
        return unknown();
    };

    names
        .iter()
        .map(|name| {
            let sources: BTreeSet<&str> = exports
                .iter()
                .filter(|export| export.exported_name() == *name)
                .map(|export| export.source_name())
                .collect();
            let mut sources = sources.into_iter();
            match (sources.next(), sources.next()) {
                (Some(source), None) if !is_imported(&metadata, source) => {
                    database.kind_by_name(source)
                }
                _ => FunctionKind::Unknown,
            }
        })
        .collect()
}

/// Whether `source_name` is bound by an import, so that the export is a
/// re-export whose value lives in another package.
fn is_imported(metadata: &NamespaceMetadata, source_name: &str) -> bool {
    match metadata.imports() {
        MetadataField::Present(imports) => imports.iter().any(|import| match import {
            rd_rds::package::NamespaceImport::From { names, .. } => {
                names.iter().any(|name| name.local_name() == source_name)
            }
            // Importing a whole package does not shadow an explicit local
            // export; a missing local binding is unknown below anyway.
            _ => false,
        }),
        MetadataField::Missing => false,
        _ => true,
    }
}

/// Split `pkg::name` into package and export when the namespace of `pkg` is
/// known not to be loaded, so that [`exported_function_kinds`] applies.
///
/// `pkg:::name`, non-syntactic names (which R's completion returns
/// unquoted and which are never given parentheses), and packages whose
/// loaded state cannot be read without evaluation return `None`.
/// `loaded` caches the loaded state per package for one batch.
pub(crate) fn unloaded_export<'a>(
    name: &'a str,
    loaded: &mut HashMap<String, Option<bool>>,
) -> Option<(&'a str, &'a str)> {
    let (package, export) = name.split_once("::")?;
    if export.starts_with(':')
        || !super::static_exports::is_package_name(package)
        || !super::static_formals::is_valid_identifier(export)
    {
        return None;
    }
    let is_loaded = *loaded
        .entry(package.to_owned())
        .or_insert_with(|| namespace_is_loaded(package));
    (is_loaded == Some(false)).then_some((package, export))
}

/// Whether the namespace of `package` is loaded, read from R's namespace
/// registry without evaluating anything. `None` when it cannot be read.
fn namespace_is_loaded(package: &str) -> Option<bool> {
    let lib = r_library().ok()?;
    let registry = unsafe { *lib.r_namespace_registry? };
    // SAFETY: called on the R thread during completion; the registry is a
    // global environment that is never collected.
    match unsafe { inspect_binding(registry, package) }.ok()? {
        BindingState::Unbound => Some(false),
        BindingState::Value(_) => Some(true),
        _ => None,
    }
}
