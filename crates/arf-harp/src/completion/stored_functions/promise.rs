//! Classify an unforced lazy-load promise from the record it would read.

use super::{FunctionKind, db};
use crate::binding::{BindingState, inspect_binding};
use crate::ffi::top_level_exec;
use arf_libr::{RLibrary, SEXP, SexpType, r_library};
use rd_rds::lazyload::RecordLocation;
use std::ffi::{CStr, CString, c_char};
use std::path::{Path, PathBuf};

/// Classify an unforced promise from its expression and environment, as
/// returned by [`crate::binding::inspect_binding`] in
/// [`BindingState::Delayed`].
///
/// Only a promise reading a package's code database is recognized: its
/// expression must be `lazyLoadDBfetch(key, datafile, ...)` with a literal
/// two-element key, and `datafile` must already be a value in `env` naming
/// `R/<pkg>.rdb` of an installed package. Lazy data (`data/Rdata.rdb`),
/// `R/sysdata.rdb` and any other promise are [`FunctionKind::Unknown`].
/// Nothing is evaluated.
///
/// If the package was reinstalled after its namespace was loaded, the key
/// may name a different record of the new database; R itself would fail to
/// force such a promise.
///
/// # Safety
/// Must be called on the R main thread with R initialized; `expr` and `env`
/// must be valid R objects kept reachable by the caller.
pub unsafe fn delayed_function_kind(expr: SEXP, env: SEXP) -> FunctionKind {
    let Ok(lib) = r_library() else {
        return FunctionKind::Unknown;
    };
    let Some((location, datafile)) = (unsafe { fetch_call(lib, expr, env) }) else {
        return FunctionKind::Unknown;
    };
    let Some(package_dir) = code_db_package_dir(&datafile) else {
        return FunctionKind::Unknown;
    };
    match db::open(&package_dir) {
        Some(database) if same_file(database.data_path(), &datafile) => database.kind_at(location),
        _ => FunctionKind::Unknown,
    }
}

/// The record location and data file of a `lazyLoadDBfetch` call.
unsafe fn fetch_call(lib: &RLibrary, expr: SEXP, env: SEXP) -> Option<(RecordLocation, PathBuf)> {
    // Reading the call allocates nothing, but an ALTREP key could, so do it
    // under `R_ToplevelExec`. Only `Copy` values leave the closure.
    let fetch = CString::new("lazyLoadDBfetch").ok()?;
    let fetch = fetch.as_ptr();
    let parts = unsafe {
        top_level_exec(move || -> Option<(f64, f64, SEXP)> {
            if (lib.rf_typeof)(expr) != SexpType::LangSxp as i32
                || (lib.car)(expr) != (lib.rf_install)(fetch)
            {
                return None;
            }
            let args = (lib.cdr)(expr);
            let key = (lib.car)(args);
            let file = (lib.car)((lib.cdr)(args));
            if (lib.rf_xlength)(key) != 2 {
                return None;
            }
            let (offset, length) = match (lib.rf_typeof)(key) {
                t if t == SexpType::IntSxp as i32 => {
                    let values = (lib.integer)(key);
                    (f64::from(*values), f64::from(*values.add(1)))
                }
                t if t == SexpType::RealSxp as i32 => {
                    let values = (lib.real)(key);
                    (*values, *values.add(1))
                }
                _ => return None,
            };
            Some((offset, length, file))
        })
    }
    .ok()??;
    let (offset, length, file) = parts;
    let location = RecordLocation::new(non_negative(offset)?, non_negative(length)?);

    // `datafile` is a local variable of the frame that created the promise.
    let file = unsafe {
        if (lib.rf_typeof)(file) == SexpType::SymSxp as i32 {
            let name = CStr::from_ptr((lib.r_charsxp)((lib.printname)(file)));
            match inspect_binding(env, name.to_str().ok()?).ok()? {
                BindingState::Value(value) | BindingState::Forced(value) => value,
                _ => return None,
            }
        } else {
            file
        }
    };
    let path = unsafe { scalar_utf8_string(lib, file)? };
    Some((location, PathBuf::from(path)))
}

/// The contents of a length-one character vector, if valid UTF-8.
///
/// Reads `CHAR` without translation, so a non-ASCII path in a non-UTF-8
/// native encoding is not recognized.
unsafe fn scalar_utf8_string(lib: &RLibrary, value: SEXP) -> Option<String> {
    unsafe {
        if (lib.rf_typeof)(value) != SexpType::StrSxp as i32 || (lib.rf_xlength)(value) != 1 {
            return None;
        }
        let element = (lib.string_elt)(value, 0);
        if element == *lib.r_na_string {
            return None;
        }
        let ptr: *const c_char = (lib.r_charsxp)(element);
        CStr::from_ptr(ptr).to_str().ok().map(str::to_owned)
    }
}

fn non_negative(value: f64) -> Option<u64> {
    (value.is_finite() && value >= 0.0 && value.fract() == 0.0 && value <= u64::MAX as f64)
        .then_some(value as u64)
}

/// The package directory of a code database file `<pkg>/R/<pkg>.rdb`.
fn code_db_package_dir(datafile: &Path) -> Option<PathBuf> {
    let stem = datafile.file_stem()?.to_str()?;
    if datafile.extension()? != "rdb" {
        return None;
    }
    let r_dir = datafile.parent()?;
    if r_dir.file_name()? != "R" {
        return None;
    }
    let package_dir = r_dir.parent()?;
    (package_dir.file_name()?.to_str()? == stem).then(|| package_dir.to_owned())
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}
