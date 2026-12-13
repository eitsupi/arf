//! Static `pkg::` candidates from installed package metadata.
//!
//! `pkg::name` resolves a package's exports and then its lazy data. This
//! provider lists both from the installed files (`Meta/nsInfo.rds` and
//! `data/Rdata.rdx`) without evaluating R, so completing `pkg::` neither
//! loads the namespace nor evaluates any binding. It is used only for a
//! package whose namespace is known not to be loaded, and only when the
//! declared exports are known to be complete; a loaded namespace (whose
//! runtime exports R lists cheaply), an unknown load state, export
//! patterns, S4 exports, and unreadable metadata fall back to R's
//! completion.

mod parse;
#[cfg(test)]
mod tests;

use crate::lib_paths::{cached_lib_paths, installed_package_dir};
use rd_rds::lazyload::LazyLoadIndex;
use rd_rds::package::{MetadataField, NamespaceMetadata};
use std::collections::HashSet;
use std::path::Path;

pub(crate) use parse::{is_package_name, parse_prefix_request};

/// Runtime mode for static `pkg::` candidates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StaticExportsMode {
    /// Use the existing R completion oracle only.
    #[default]
    Off,
    /// Use installed metadata when it is complete, otherwise use R.
    PreferStatic,
}

/// Runtime policy for static `pkg::` candidates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaticExportsPolicy {
    pub mode: StaticExportsMode,
    pub excluded_packages: Vec<String>,
}

impl StaticExportsPolicy {
    /// Return a policy that disables static candidates.
    pub fn off() -> Self {
        Self::default()
    }

    /// Whether static candidates may be used for `package`.
    pub fn allows(&self, package: &str) -> bool {
        self.mode == StaticExportsMode::PreferStatic
            && !self.excluded_packages.iter().any(|name| name == package)
    }
}

/// The names `pkg::` can resolve, read from installed metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamespaceNames {
    /// Declared public export names, in declaration order.
    pub exports: Vec<String>,
    /// Lazy data names that are not also exported, in index order.
    pub lazydata_only: Vec<String>,
}

impl NamespaceNames {
    /// All names, exports first.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.exports
            .iter()
            .chain(&self.lazydata_only)
            .map(String::as_str)
    }
}

/// Why static names are unavailable, so R must be used instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unavailable(pub String);

/// List the names `package::` resolves, if the policy allows static
/// candidates for it, its namespace is known not to be loaded, and its
/// installed metadata is complete.
///
/// Returns `None` when R's completion must be used instead. Must be called
/// on the R main thread, to read the namespace registry.
pub fn namespace_names_with_policy(
    package: &str,
    policy: &StaticExportsPolicy,
) -> Option<NamespaceNames> {
    if !policy.allows(package)
        || crate::namespace_registry::namespace_is_loaded(package) != Some(false)
    {
        return None;
    }
    namespace_names(package).ok()
}

/// List the names `package::` resolves from the installed package.
pub fn namespace_names(package: &str) -> Result<NamespaceNames, Unavailable> {
    let paths = cached_lib_paths();
    if paths.is_empty() {
        return Err(Unavailable(
            "library paths have not been populated".to_owned(),
        ));
    }
    let package_dir = installed_package_dir(&paths, package).ok_or_else(|| {
        Unavailable(format!(
            "package {package:?} is not installed in the cached library paths"
        ))
    })?;
    read_namespace_names(&package_dir)
}

/// Read export and lazy data names below an installed package directory.
pub(crate) fn read_namespace_names(package_dir: &Path) -> Result<NamespaceNames, Unavailable> {
    let metadata = NamespaceMetadata::read_installed(package_dir)
        .map_err(|error| Unavailable(format!("failed to read namespace metadata: {error}")))?;
    let exports = complete_exports(&metadata)?;
    let lazydata = lazydata_names(package_dir)?;

    let exported: HashSet<&str> = exports.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    let lazydata_only = lazydata
        .into_iter()
        .filter(|name| !exported.contains(name.as_str()) && seen.insert(name.clone()))
        .collect();
    Ok(NamespaceNames {
        exports,
        lazydata_only,
    })
}

/// The declared export names, when they are the complete export set.
///
/// Export patterns are matched against the namespace at load time, and S4
/// class and method exports add generated names, so any of them makes the
/// declared list incomplete.
fn complete_exports(metadata: &NamespaceMetadata) -> Result<Vec<String>, Unavailable> {
    let exports = present(metadata.declared_exports(), "exports")?;
    for (field, name) in [
        (metadata.export_patterns(), "exportPatterns"),
        (metadata.export_classes(), "exportClasses"),
        (metadata.export_methods(), "exportMethods"),
        (metadata.export_class_patterns(), "exportClassPatterns"),
    ] {
        if !present(field, name)?.is_empty() {
            return Err(Unavailable(format!(
                "{name} makes the declared exports incomplete"
            )));
        }
    }

    let mut seen = HashSet::new();
    Ok(exports
        .iter()
        .map(|export| export.exported_name().to_owned())
        .filter(|name| seen.insert(name.clone()))
        .collect())
}

fn present<'a, T>(field: &'a MetadataField<T>, name: &str) -> Result<&'a T, Unavailable> {
    match field {
        MetadataField::Present(value) => Ok(value),
        MetadataField::Missing => Err(Unavailable(format!("{name} is missing"))),
        MetadataField::Invalid(error) => Err(Unavailable(format!("{name} is invalid: {error}"))),
        MetadataField::UnsupportedSchema { description } => Err(Unavailable(format!(
            "{name} has an unsupported schema: {description}"
        ))),
        _ => Err(Unavailable(format!("{name} has an unknown state"))),
    }
}

/// Names in the package's lazy data database.
///
/// A package without `data/Rdata.rdx` and `data/Rdata.rdb` has no lazy data.
/// An unreadable index, or only one of the two files, is an error rather
/// than an empty set, so R decides instead.
fn lazydata_names(package_dir: &Path) -> Result<Vec<String>, Unavailable> {
    let index = package_dir.join("data").join("Rdata.rdx");
    let data = package_dir.join("data").join("Rdata.rdb");
    match (index.is_file(), data.is_file()) {
        (false, false) => Ok(vec![]),
        (true, true) => LazyLoadIndex::open(&index)
            .map(|index| {
                index
                    .variables()
                    .iter()
                    .map(|variable| variable.name().to_owned())
                    .collect()
            })
            .map_err(|error| Unavailable(format!("failed to read lazy data index: {error}"))),
        _ => Err(Unavailable("lazy data database is incomplete".to_owned())),
    }
}
