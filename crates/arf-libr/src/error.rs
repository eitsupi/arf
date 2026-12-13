//! Error types for libr.

use thiserror::Error;

/// Errors that can occur when working with R.
#[derive(Error, Debug)]
pub enum RError {
    /// Failed to load the R library.
    #[error("Failed to load R shared library at {}", path.display())]
    LoadError {
        path: std::path::PathBuf,
        #[source]
        source: libloading::Error,
    },

    /// R library not found.
    #[error("R library not found at: {0}")]
    LibraryNotFound(String),

    /// The executable is in a directory too shallow for R on Windows, which
    /// derives its home directory from the executable path and terminates
    /// the process when the path has too few directory levels.
    #[error(
        "The executable {} is in a directory too shallow for R on Windows. \
         R derives its installation path from the executable path and \
         terminates the process when the executable is not nested deeply enough. \
         Move the executable into a deeper directory, \
         at least {} below the drive root.",
        path.display(),
        directory_levels(*min_depth)
    )]
    ExecutablePathTooShallow {
        path: std::path::PathBuf,
        /// Minimum number of directories between the drive root and the
        /// executable.
        min_depth: usize,
    },

    /// R is not initialized.
    #[error("R is not initialized")]
    NotInitialized,

    /// R function not found.
    #[error("R function not found: {0}")]
    FunctionNotFound(String),

    /// R evaluation error.
    #[error("R evaluation error: {0}")]
    EvalError(String),

    /// R parse error.
    #[error("R parse error: {0}")]
    ParseError(String),
}

fn directory_levels(count: usize) -> String {
    if count == 1 {
        "1 directory level".to_string()
    } else {
        format!("{count} directory levels")
    }
}

/// Result type for libr operations.
pub type RResult<T> = Result<T, RError>;
