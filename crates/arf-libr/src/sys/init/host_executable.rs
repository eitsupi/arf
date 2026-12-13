//! Guard against a known limitation of R on Windows.
//!
//! When R is embedded on Windows, `cmdlineoptions()` derives `R_HOME` from
//! the path of the host executable (as reported by
//! `GetModuleFileName(NULL, ...)`) by repeatedly dropping the part after the
//! last backslash. If the path contains fewer backslashes than R needs, R.dll
//! shows an "Installation problem" message box and exits the process, so arf
//! has no chance to report anything. This module checks the path before R is
//! initialized so arf can fail with an actionable error instead.
//!
//! The number of components R drops depends on how R was built:
//! - x64 builds install R.dll under `bin\x64` and drop three components.
//! - aarch64 builds install R.dll directly under `bin` and drop two
//!   components (aarch64 builds only exist from R 4.4 on, where the count
//!   depends on the build architecture).
//!
//! arf can only load an R.dll built for its own architecture, so arf's target
//! architecture determines which rule applies.

use std::path::{Path, PathBuf};

use crate::error::{RError, RResult};

/// Number of backslashes R requires in the host executable path.
#[cfg(windows)]
const REQUIRED_BACKSLASHES: usize = if cfg!(target_arch = "aarch64") { 2 } else { 3 };

/// Check that R can derive its home directory from `exe` without terminating
/// the process.
///
/// `exe` must be the module path as Windows reports it:
/// `std::env::current_exe()` calls `GetModuleFileNameW(NULL, ...)`, the wide
/// counterpart of the call R makes. R counts every backslash in that string,
/// including those in a UNC (`\\server\share`) or verbatim (`\\?\`) prefix,
/// and ignores forward slashes, so this check does the same instead of
/// interpreting the path's components. Canonicalizing the path first would
/// change what is counted.
///
/// R reads the ANSI form of the path. Under a double-byte code page, a trail
/// byte equal to a backslash would make R count more separators than this
/// check, so the check could only be stricter than R there. arf's manifest
/// selects the UTF-8 code page, which avoids that on current Windows.
pub(super) fn check_host_executable_path(exe: &Path, required: usize) -> RResult<()> {
    // Backslash is ASCII, so it can only appear as itself in the encoded
    // bytes of an `OsStr`, on Windows as well as on other platforms.
    let backslashes = exe
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .filter(|&&byte| byte == b'\\')
        .count();
    if backslashes >= required {
        Ok(())
    } else {
        // On a drive path (`C:\...`), every backslash but the one after the
        // drive letter adds a directory level.
        Err(RError::ExecutablePathTooShallow {
            path: PathBuf::from(exe),
            min_depth: required - 1,
        })
    }
}

/// Check the running executable before R is initialized on Windows.
#[cfg(windows)]
pub(super) fn check_current_executable() -> RResult<()> {
    match std::env::current_exe() {
        Ok(exe) => check_host_executable_path(&exe, REQUIRED_BACKSLASHES),
        Err(err) => {
            // Leave this case to R's own handling rather than inventing a
            // new failure here.
            log::warn!("Could not determine the executable path before initializing R: {err}");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const X64: usize = 3;
    const AARCH64: usize = 2;

    fn accepts(path: &str, required: usize) -> bool {
        check_host_executable_path(Path::new(path), required).is_ok()
    }

    #[test]
    fn x64_boundaries() {
        for (path, ok) in [
            (r"C:\arf.exe", false),
            (r"D:\arf\arf.exe", false),
            (r"D:\arf\bin\arf.exe", true),
            (r"C:\Users\me\.local\bin\arf.exe", true),
        ] {
            assert_eq!(accepts(path, X64), ok, "{path}");
        }
    }

    #[test]
    fn aarch64_boundaries() {
        for (path, ok) in [
            (r"C:\arf.exe", false),
            (r"D:\arf\arf.exe", true),
            (r"D:\arf\bin\arf.exe", true),
        ] {
            assert_eq!(accepts(path, AARCH64), ok, "{path}");
        }
    }

    #[test]
    fn unc_and_verbatim_prefixes_count_like_r() {
        // R strips at every backslash, including those of the prefix, so
        // these paths have enough separators for R's check even though the
        // executable sits directly in a share or drive root. Whether R then
        // initializes from such a location is outside this check.
        // Interpreting the prefix as a single path component would reject
        // them.
        for path in [
            r"\\server\share\arf.exe",
            r"\\?\C:\arf.exe",
            r"\\?\UNC\server\share\arf.exe",
        ] {
            assert!(accepts(path, X64), "{path}");
        }
    }

    #[test]
    fn forward_slashes_are_not_counted() {
        assert!(!accepts("C:/tools/arf/bin/arf.exe", X64));
        assert!(!accepts(r"C:/tools/arf\bin\arf.exe", X64));
        assert!(accepts(r"C:\tools/arf\bin\arf.exe", X64));
    }

    #[test]
    fn error_reports_path_limitation_and_workaround() {
        let path = r"D:\arf\arf.exe";
        let err = check_host_executable_path(Path::new(path), X64).unwrap_err();
        assert!(
            matches!(&err, RError::ExecutablePathTooShallow { path: p, min_depth: 2 } if p == Path::new(path))
        );
        let message = err.to_string();
        for expected in [
            path,
            "R on Windows",
            "deeper directory, at least 2 directory levels below the drive root",
        ] {
            assert!(
                message.contains(expected),
                "message should mention {expected:?}: {message}"
            );
        }

        let err = check_host_executable_path(Path::new(r"C:\arf.exe"), AARCH64).unwrap_err();
        assert!(
            err.to_string()
                .contains("at least 1 directory level below the drive root"),
            "{err}"
        );
    }
}
