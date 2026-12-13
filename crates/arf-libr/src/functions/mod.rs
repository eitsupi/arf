//! R function bindings loaded at runtime.

mod loader;

use crate::error::{RError, RResult};
use crate::types::*;
use libloading::{Library, Symbol};
use once_cell::sync::OnceCell;
use std::os::raw::{c_char, c_int};
use std::path::Path;

/// Global R library instance.
static R_LIBRARY: OnceCell<RLibrary> = OnceCell::new();

/// Container for the loaded R library and function pointers.
pub struct RLibrary {
    _library: Library,
    // Embedded R native routine registration. These are optional because R's
    // embedding-specific DllInfo is not available in every R build/context.
    pub r_get_embedding_dll_info: Option<unsafe extern "C" fn() -> *mut DllInfo>,
    pub r_register_routines: Option<
        unsafe extern "C" fn(
            *mut DllInfo,
            *const R_CMethodDef,
            *const R_CallMethodDef,
            *const R_FortranMethodDef,
            *const R_ExternalMethodDef,
        ) -> c_int,
    >,
    // Core functions
    pub rf_initialize_r: unsafe extern "C" fn(c_int, *const *const c_char) -> c_int,
    pub setup_rmainloop: unsafe extern "C" fn(),
    pub run_rmainloop: unsafe extern "C" fn(),
    pub rf_endembeddedr: unsafe extern "C" fn(c_int),

    // Parsing and evaluation
    pub r_parsevector: unsafe extern "C" fn(SEXP, c_int, *mut ParseStatus, SEXP) -> SEXP,
    pub rf_protect: unsafe extern "C" fn(SEXP) -> SEXP,
    pub rf_unprotect: unsafe extern "C" fn(c_int),
    /// Keep an object reachable across top-level R calls.
    pub r_preserve_object: unsafe extern "C" fn(SEXP),
    /// Release a root installed by `R_PreserveObject`.
    pub r_release_object: unsafe extern "C" fn(SEXP),
    pub r_tryeval: unsafe extern "C" fn(SEXP, SEXP, *mut c_int) -> SEXP,

    // String functions
    pub rf_mkchar: unsafe extern "C" fn(*const c_char) -> SEXP,
    pub rf_mkstring: unsafe extern "C" fn(*const c_char) -> SEXP,
    pub rf_scalarstringmaybe: unsafe extern "C" fn(SEXP) -> SEXP,
    pub r_charsxp: unsafe extern "C" fn(SEXP) -> *const c_char,

    // Vector functions
    pub rf_allocvector: unsafe extern "C" fn(c_int, isize) -> SEXP,
    pub rf_length: unsafe extern "C" fn(SEXP) -> c_int,
    pub rf_xlength: unsafe extern "C" fn(SEXP) -> isize,
    pub set_string_elt: unsafe extern "C" fn(SEXP, isize, SEXP),
    pub string_elt: unsafe extern "C" fn(SEXP, isize) -> SEXP,
    pub vector_elt: unsafe extern "C" fn(SEXP, isize) -> SEXP,
    pub set_vector_elt: unsafe extern "C" fn(SEXP, isize, SEXP) -> SEXP,

    // Encoding-aware string functions. The encoding argument is an R
    // `cetype_t`, passed as a C int (see the `CE_*` constants).
    pub rf_mkcharlence: unsafe extern "C" fn(*const c_char, c_int, c_int) -> SEXP,
    pub rf_translatecharutf8: unsafe extern "C" fn(SEXP) -> *const c_char,
    pub rf_getcharce: unsafe extern "C" fn(SEXP) -> c_int,

    // Transient allocation (R_alloc) stack mark, used to release temporary
    // buffers such as translated strings.
    pub vmaxget: unsafe extern "C" fn() -> *mut std::ffi::c_void,
    pub vmaxset: unsafe extern "C" fn(*const std::ffi::c_void),

    // Type checking
    pub altrep: Option<unsafe extern "C" fn(SEXP) -> c_int>,
    pub rf_typeof: unsafe extern "C" fn(SEXP) -> c_int,
    pub rf_isstring: unsafe extern "C" fn(SEXP) -> Rboolean,

    // Output
    pub rf_printvalue: unsafe extern "C" fn(SEXP),

    // Symbol installation
    pub rf_install: unsafe extern "C" fn(*const c_char) -> SEXP,
    /// `Rf_installTrChar`: install the symbol for a CHARSXP, translating it
    /// to the native encoding as R does for names given as strings.
    pub rf_installtrchar: unsafe extern "C" fn(SEXP) -> SEXP,
    /// `PRINTNAME`: the CHARSXP naming a symbol.
    pub printname: unsafe extern "C" fn(SEXP) -> SEXP,
    /// `R_BytecodeExpr`: the expression a byte-code object was compiled
    /// from; any other object is returned unchanged.
    pub r_bytecode_expr: unsafe extern "C" fn(SEXP) -> SEXP,

    // List construction
    pub rf_lcons: unsafe extern "C" fn(SEXP, SEXP) -> SEXP,
    pub rf_cons: unsafe extern "C" fn(SEXP, SEXP) -> SEXP,
    pub car: unsafe extern "C" fn(SEXP) -> SEXP,
    pub cdr: unsafe extern "C" fn(SEXP) -> SEXP,
    /// `ENCLOS`: the enclosing environment of an environment.
    pub enclos: unsafe extern "C" fn(SEXP) -> SEXP,

    // Logical vector access
    pub logical: unsafe extern "C" fn(SEXP) -> *mut c_int,

    // Integer vector access
    pub integer: unsafe extern "C" fn(SEXP) -> *mut c_int,

    // Double vector access and construction
    pub real: unsafe extern "C" fn(SEXP) -> *mut f64,
    pub rf_scalarreal: unsafe extern "C" fn(f64) -> SEXP,

    // Attribute access
    pub rf_getattrib: unsafe extern "C" fn(SEXP, SEXP) -> SEXP,
    pub rf_setattrib: unsafe extern "C" fn(SEXP, SEXP, SEXP) -> SEXP,

    // Top-level execution (for safe error handling)
    pub r_toplevelexec: unsafe extern "C-unwind" fn(
        Option<unsafe extern "C-unwind" fn(*mut std::ffi::c_void)>,
        *mut std::ffi::c_void,
    ) -> Rboolean,

    // Eval (without error handling - use inside R_ToplevelExec)
    pub rf_eval: unsafe extern "C" fn(SEXP, SEXP) -> SEXP,

    // Global symbols
    pub r_nilvalue: *mut SEXP,
    pub r_na_string: *mut SEXP,
    pub r_globalenv: *mut SEXP,
    pub r_baseenv: *mut SEXP,
    pub r_basenamespace: *mut SEXP,
    pub r_emptyenv: *mut SEXP,
    pub r_unboundvalue: *mut SEXP,
    pub r_namessymbol: *mut SEXP,
    pub r_classsymbol: *mut SEXP,

    // Environment and variable manipulation
    // Rf_findVar searches through enclosing environments
    pub rf_findvar: unsafe extern "C" fn(SEXP, SEXP) -> SEXP,
    /// Rf_findVarInFrame takes the environment first and looks only in it.
    pub rf_findvar_in_frame: unsafe extern "C" fn(SEXP, SEXP) -> SEXP,
    /// Available since R 4.2.0; used to inspect bindings without evaluating active bindings.
    pub r_exists_var_in_frame: Option<unsafe extern "C" fn(SEXP, SEXP) -> Rboolean>,
    /// `R_lsInternal3(env, all, sorted)` lists a frame's names without
    /// evaluating bindings. Used to test existence before R 4.2.0.
    pub r_ls_internal3: unsafe extern "C" fn(SEXP, Rboolean, Rboolean) -> SEXP,
    /// `R_MissingArg`, the value of a missing function argument binding.
    pub r_missingarg: *mut SEXP,
    /// Available since R 4.6.0: classify a binding without evaluating it.
    /// Returns an `R_BindingType_t` value (see [`crate::BindingType`]).
    pub r_get_binding_type: Option<unsafe extern "C" fn(SEXP, SEXP) -> c_int>,
    /// `R_NamespaceRegistry`: the environment of loaded namespaces, keyed by
    /// package name. Exported by every supported R, but outside the API
    /// since R 4.6.0, so it is optional.
    pub r_namespace_registry: Option<*mut SEXP>,
    /// Available since R 4.6.0: the expression of an unforced promise binding.
    pub r_delayed_binding_expression: Option<unsafe extern "C" fn(SEXP, SEXP) -> SEXP>,
    /// Available since R 4.6.0: the environment of an unforced promise binding.
    pub r_delayed_binding_environment: Option<unsafe extern "C" fn(SEXP, SEXP) -> SEXP>,
    /// Available since R 4.5.0: `R_getVar(sym, env, inherits)` returns a
    /// binding's value, forcing promises and calling active bindings.
    pub r_get_var: Option<unsafe extern "C" fn(SEXP, SEXP, Rboolean) -> SEXP>,
    /// Promise accessors. They are not part of R's API (R 4.6.0 removed
    /// `PRVALUE` from the headers) but are still exported; they are used only
    /// where `R_GetBindingType` is unavailable.
    pub prvalue: Option<unsafe extern "C" fn(SEXP) -> SEXP>,
    pub prcode: Option<unsafe extern "C" fn(SEXP) -> SEXP>,
    pub prenv: Option<unsafe extern "C" fn(SEXP) -> SEXP>,
    /// R_BindingIsActive and R_BindingIsLocked take the symbol before the environment.
    pub r_binding_is_active: unsafe extern "C" fn(SEXP, SEXP) -> Rboolean,
    pub r_binding_is_locked: unsafe extern "C" fn(SEXP, SEXP) -> Rboolean,
    pub rf_definevar: unsafe extern "C" fn(SEXP, SEXP, SEXP),
    pub rf_scalarlogical: unsafe extern "C" fn(c_int) -> SEXP,
    pub rf_scalarinteger: unsafe extern "C" fn(c_int) -> SEXP,
    /// Raise an R error from `format` and its arguments; never returns.
    ///
    /// R unwinds with `longjmp`, so every Rust value with a destructor must
    /// be dropped before calling this. Always pass a fixed `"%s"` format with
    /// the message as its argument, so `%` in the message is not interpreted.
    pub rf_errorcall: unsafe extern "C-unwind" fn(SEXP, *const c_char, ...) -> !,
    /// Get an R option directly without evaluating R code.
    pub rf_get_option1: unsafe extern "C" fn(SEXP) -> SEXP,
    /// Invoke R's standard interrupt handler. This can longjmp to an enclosing R context.
    pub rf_onintr: unsafe extern "C-unwind" fn(),

    // Stack limit (for embedded R)
    pub r_cstacklimit: *mut usize,

    // Console callbacks (Unix only - Windows uses Rstart params)
    #[cfg(unix)]
    pub ptr_r_readconsole: *mut ReadConsoleFunc,
    #[cfg(unix)]
    pub ptr_r_resetconsole: *mut Option<unsafe extern "C" fn()>,
    #[cfg(unix)]
    pub ptr_r_writeconsoleex: *mut WriteConsoleExFunc,
    #[cfg(unix)]
    pub ptr_r_writeconsole: *mut Option<unsafe extern "C" fn(*const c_char, c_int)>,

    // Console file pointers (must be NULL for callbacks to work)
    #[cfg(unix)]
    pub r_consolefile: *mut *mut std::ffi::c_void,
    #[cfg(unix)]
    pub r_outputfile: *mut *mut std::ffi::c_void,

    // Suicide callback (fatal error handler) - Unix only
    #[cfg(unix)]
    pub ptr_r_suicide: *mut Option<unsafe extern "C-unwind" fn(*const c_char)>,

    // Windows-specific initialization functions
    #[cfg(windows)]
    pub r_defparamsex: unsafe extern "C" fn(*mut crate::types::Rstart, c_int),
    #[cfg(windows)]
    pub r_setparams: unsafe extern "C" fn(*mut crate::types::Rstart),
    #[cfg(windows)]
    pub cmdlineoptions: unsafe extern "C" fn(c_int, *mut *mut c_char),
    #[cfg(windows)]
    pub r_common_command_line:
        unsafe extern "C" fn(*mut c_int, *mut *mut c_char, *mut crate::types::Rstart),

    // Windows readconsolecfg (from R.dll, not Rgraphapp.dll)
    #[cfg(windows)]
    pub readconsolecfg: unsafe extern "C" fn(),

    // Windows getRUser (returns R's `~` home directory)
    // Search order: R_USER → HOME → SHGetKnownFolderPath(Documents) → HOMEDRIVE+HOMEPATH → cwd
    #[cfg(windows)]
    pub get_r_user: unsafe extern "C" fn() -> *const c_char,

    // Windows Rgraphapp.dll functions (loaded separately, optional)
    #[cfg(windows)]
    pub ga_initapp: Option<unsafe extern "C" fn(c_int, *mut *mut c_char) -> c_int>,

    // R state variables
    pub r_interactive: *mut c_int,
    pub r_signalhandlers: *mut c_int,
    pub r_running_as_main_program: *mut c_int,

    // Interrupt pending flag (R_interrupts_pending, c_int).
    // On Unix this is what R's own SIGINT handler would set. On Windows the
    // front-end break flag is UserBreak (below), but R_interrupts_pending is
    // still where onintr() defers an interrupt that arrives while
    // R_interrupts_suspended is set, so it must be clearable on both platforms.
    pub r_interrupts_pending: *mut c_int,
    // Windows front-end break flag (UserBreak, Rboolean, c_int-sized).
    // R_ProcessEvents consumes it and calls onintr().
    #[cfg(windows)]
    pub user_break: *mut c_int,

    // Interrupt suspension flag (R_interrupts_suspended, Rboolean, c_int-sized).
    // Not part of R's documented API, but exposed by the installed header
    // R_ext/GraphicsDevice.h (BEGIN_SUSPEND_INTERRUPTS) for third-party use
    // and relied on by ark and reticulate. May be null if the symbol is
    // ever removed; callers must handle that by skipping suspension.
    pub r_interrupts_suspended: *mut c_int,

    // Windows CharacterMode global (used to switch from RGui to LinkDLL after init)
    #[cfg(windows)]
    pub character_mode: *mut c_int,

    // Event processing functions
    pub r_processevents: unsafe extern "C" fn(),

    // Unix-specific event processing
    #[cfg(unix)]
    pub r_checkactivity: unsafe extern "C" fn(c_int, c_int) -> *mut std::ffi::c_void,
    #[cfg(unix)]
    pub r_runhandlers: unsafe extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void),
    #[cfg(unix)]
    pub r_inputhandlers: *mut *mut std::ffi::c_void,

    // R_PolledEvents callback pointer (called by R periodically)
    #[cfg(unix)]
    pub ptr_r_polledevents: *mut Option<unsafe extern "C" fn()>,
    // Unix sleep interval between R_CheckUserInterrupt calls, in microseconds.
    #[cfg(unix)]
    pub r_wait_usec: *mut c_int,
}

// Safety: RLibrary contains only function pointers and raw pointers that are
// used in a thread-safe manner (R is single-threaded anyway).
unsafe impl Send for RLibrary {}
unsafe impl Sync for RLibrary {}

impl RLibrary {
    /// Look up an optional symbol of the loaded R library, such as an entry
    /// point outside R's API that only tests need.
    ///
    /// # Safety
    /// `T` must match the symbol's type: a function pointer type for a
    /// function, or a pointer to the variable's type for a variable.
    pub unsafe fn optional_symbol<T: Copy>(&self, name: &[u8]) -> Option<T> {
        unsafe { self._library.get::<T>(name).ok().map(|symbol| *symbol) }
    }

    /// Load the R library from the given path.
    ///
    /// On Unix, the library is loaded with RTLD_GLOBAL so that R packages
    /// can find libR.so symbols when loading their own shared libraries.
    ///
    /// On Windows, we preemptively load supporting R DLLs (Rgraphapp, Rlapack,
    /// Riconv, Rblas) before loading R.dll. This is necessary because R packages
    /// (including base packages like 'stats') link to these DLLs, and Windows
    /// searches the "Loaded-module list" when resolving DLL dependencies.
    pub fn load(library_path: &Path) -> RResult<Self> {
        unsafe {
            let library = loader::open_library(library_path)?;

            macro_rules! load_symbol {
                ($name:ident, $sym:expr) => {
                    let $name: Symbol<_> = library.get($sym).map_err(|_| {
                        RError::FunctionNotFound(String::from_utf8_lossy($sym).to_string())
                    })?;
                    let $name = *$name;
                };
            }

            let r_get_embedding_dll_info = library
                .get::<unsafe extern "C" fn() -> *mut DllInfo>(b"R_getEmbeddingDllInfo\0")
                .ok()
                .map(|symbol| *symbol);
            let r_register_routines = library
                .get::<unsafe extern "C" fn(
                    *mut DllInfo,
                    *const R_CMethodDef,
                    *const R_CallMethodDef,
                    *const R_FortranMethodDef,
                    *const R_ExternalMethodDef,
                ) -> c_int>(b"R_registerRoutines\0")
                .ok()
                .map(|symbol| *symbol);

            // Macro for loading global symbol pointers (platform-specific)
            // On Unix: Symbol::into_raw() returns os::unix::Symbol, then .into_raw() returns *mut c_void
            // On Windows: Symbol::into_raw() returns os::windows::Symbol<T>, then .into_raw() returns Option<FARPROC>
            #[cfg(unix)]
            macro_rules! load_ptr {
                ($name:ident, $sym:expr, $ty:ty) => {
                    let $name: Symbol<$ty> = library.get($sym).map_err(|_| {
                        RError::FunctionNotFound(String::from_utf8_lossy($sym).to_string())
                    })?;
                    let $name = $name.into_raw().into_raw() as *mut $ty;
                };
            }

            #[cfg(windows)]
            macro_rules! load_ptr {
                ($name:ident, $sym:expr, $ty:ty) => {
                    let $name: Symbol<$ty> = library.get($sym).map_err(|_| {
                        RError::FunctionNotFound(String::from_utf8_lossy($sym).to_string())
                    })?;
                    // On Windows, into_raw() returns os::windows::Symbol, then into_raw() returns Option<FARPROC>
                    // FARPROC is the address of the symbol, unwrap and cast to pointer
                    let $name = $name
                        .into_raw()
                        .into_raw()
                        .map(|f| f as usize as *mut $ty)
                        .unwrap_or(std::ptr::null_mut());
                };
            }

            // Load core functions
            load_symbol!(rf_initialize_r, b"Rf_initialize_R\0");
            load_symbol!(setup_rmainloop, b"setup_Rmainloop\0");
            load_symbol!(run_rmainloop, b"run_Rmainloop\0");
            load_symbol!(rf_endembeddedr, b"Rf_endEmbeddedR\0");

            // Load parsing and evaluation functions
            load_symbol!(r_parsevector, b"R_ParseVector\0");
            load_symbol!(rf_protect, b"Rf_protect\0");
            load_symbol!(rf_unprotect, b"Rf_unprotect\0");
            load_symbol!(r_preserve_object, b"R_PreserveObject\0");
            load_symbol!(r_release_object, b"R_ReleaseObject\0");
            load_symbol!(r_tryeval, b"R_tryEval\0");

            // Load string functions
            load_symbol!(rf_mkchar, b"Rf_mkChar\0");
            load_symbol!(rf_mkstring, b"Rf_mkString\0");
            load_symbol!(rf_scalarstringmaybe, b"Rf_ScalarString\0");
            load_symbol!(r_charsxp, b"R_CHAR\0");

            // Load vector functions
            load_symbol!(rf_allocvector, b"Rf_allocVector\0");
            load_symbol!(rf_length, b"Rf_length\0");
            load_symbol!(rf_xlength, b"Rf_xlength\0");
            load_symbol!(set_string_elt, b"SET_STRING_ELT\0");
            load_symbol!(string_elt, b"STRING_ELT\0");
            load_symbol!(vector_elt, b"VECTOR_ELT\0");
            load_symbol!(set_vector_elt, b"SET_VECTOR_ELT\0");

            // Load encoding-aware string functions
            load_symbol!(rf_mkcharlence, b"Rf_mkCharLenCE\0");
            load_symbol!(rf_translatecharutf8, b"Rf_translateCharUTF8\0");
            load_symbol!(rf_getcharce, b"Rf_getCharCE\0");

            // Load transient allocation stack mark functions
            load_symbol!(vmaxget, b"vmaxget\0");
            load_symbol!(vmaxset, b"vmaxset\0");

            // Load type checking functions
            load_symbol!(rf_typeof, b"TYPEOF\0");
            load_symbol!(rf_isstring, b"Rf_isString\0");

            // Load output functions
            load_symbol!(rf_printvalue, b"Rf_PrintValue\0");

            // Load symbol installation
            load_symbol!(rf_install, b"Rf_install\0");
            load_symbol!(rf_installtrchar, b"Rf_installTrChar\0");
            load_symbol!(printname, b"PRINTNAME\0");
            load_symbol!(r_bytecode_expr, b"R_BytecodeExpr\0");

            // Load list construction
            load_symbol!(rf_lcons, b"Rf_lcons\0");
            load_symbol!(rf_cons, b"Rf_cons\0");
            load_symbol!(car, b"CAR\0");
            load_symbol!(cdr, b"CDR\0");
            load_symbol!(enclos, b"ENCLOS\0");

            // Load logical access
            load_symbol!(logical, b"LOGICAL\0");

            // Load integer access
            load_symbol!(integer, b"INTEGER\0");

            // Load double access and construction
            load_symbol!(real, b"REAL\0");
            load_symbol!(rf_scalarreal, b"Rf_ScalarReal\0");

            // Load attribute access
            load_symbol!(rf_getattrib, b"Rf_getAttrib\0");
            load_symbol!(rf_setattrib, b"Rf_setAttrib\0");

            // Load top-level execution
            load_symbol!(r_toplevelexec, b"R_ToplevelExec\0");
            load_symbol!(rf_eval, b"Rf_eval\0");

            // Load global symbols
            load_ptr!(r_nilvalue, b"R_NilValue\0", SEXP);
            load_ptr!(r_na_string, b"R_NaString\0", SEXP);
            load_ptr!(r_globalenv, b"R_GlobalEnv\0", SEXP);
            load_ptr!(r_baseenv, b"R_BaseEnv\0", SEXP);
            load_ptr!(r_basenamespace, b"R_BaseNamespace\0", SEXP);
            load_ptr!(r_emptyenv, b"R_EmptyEnv\0", SEXP);
            load_ptr!(r_unboundvalue, b"R_UnboundValue\0", SEXP);
            load_ptr!(r_namessymbol, b"R_NamesSymbol\0", SEXP);
            load_ptr!(r_classsymbol, b"R_ClassSymbol\0", SEXP);

            // Load environment and variable manipulation functions
            // Rf_findVar takes (symbol, env) and searches through enclosing environments
            load_symbol!(rf_findvar, b"Rf_findVar\0");
            load_symbol!(rf_findvar_in_frame, b"Rf_findVarInFrame\0");
            let r_exists_var_in_frame = library
                .get::<unsafe extern "C" fn(SEXP, SEXP) -> Rboolean>(b"R_existsVarInFrame\0")
                .ok()
                .map(|symbol| *symbol);
            load_symbol!(r_binding_is_active, b"R_BindingIsActive\0");
            load_symbol!(r_binding_is_locked, b"R_BindingIsLocked\0");
            load_symbol!(r_ls_internal3, b"R_lsInternal3\0");
            load_ptr!(r_missingarg, b"R_MissingArg\0", SEXP);
            let r_namespace_registry = library
                .get::<*mut SEXP>(b"R_NamespaceRegistry\0")
                .ok()
                .map(|symbol| *symbol)
                .filter(|pointer| !pointer.is_null());
            let altrep = library
                .get::<unsafe extern "C" fn(SEXP) -> c_int>(b"ALTREP\0")
                .ok()
                .map(|symbol| *symbol);
            let r_get_binding_type = library
                .get::<unsafe extern "C" fn(SEXP, SEXP) -> c_int>(b"R_GetBindingType\0")
                .ok()
                .map(|symbol| *symbol);
            let r_delayed_binding_expression = library
                .get::<unsafe extern "C" fn(SEXP, SEXP) -> SEXP>(b"R_DelayedBindingExpression\0")
                .ok()
                .map(|symbol| *symbol);
            let r_delayed_binding_environment = library
                .get::<unsafe extern "C" fn(SEXP, SEXP) -> SEXP>(b"R_DelayedBindingEnvironment\0")
                .ok()
                .map(|symbol| *symbol);
            let r_get_var = library
                .get::<unsafe extern "C" fn(SEXP, SEXP, Rboolean) -> SEXP>(b"R_getVar\0")
                .ok()
                .map(|symbol| *symbol);
            let prvalue = library
                .get::<unsafe extern "C" fn(SEXP) -> SEXP>(b"PRVALUE\0")
                .ok()
                .map(|symbol| *symbol);
            let prcode = library
                .get::<unsafe extern "C" fn(SEXP) -> SEXP>(b"PRCODE\0")
                .ok()
                .map(|symbol| *symbol);
            let prenv = library
                .get::<unsafe extern "C" fn(SEXP) -> SEXP>(b"PRENV\0")
                .ok()
                .map(|symbol| *symbol);
            load_symbol!(rf_definevar, b"Rf_defineVar\0");
            load_symbol!(rf_scalarlogical, b"Rf_ScalarLogical\0");
            load_symbol!(rf_scalarinteger, b"Rf_ScalarInteger\0");
            load_symbol!(rf_errorcall, b"Rf_errorcall\0");
            load_symbol!(rf_get_option1, b"Rf_GetOption1\0");
            load_symbol!(rf_onintr, b"Rf_onintr\0");

            // Load stack limit pointer
            load_ptr!(r_cstacklimit, b"R_CStackLimit\0", usize);

            // Load console callbacks (Unix only - Windows uses Rstart params)
            #[cfg(unix)]
            load_ptr!(ptr_r_readconsole, b"ptr_R_ReadConsole\0", ReadConsoleFunc);
            #[cfg(unix)]
            load_ptr!(
                ptr_r_resetconsole,
                b"ptr_R_ResetConsole\0",
                Option<unsafe extern "C" fn()>
            );
            #[cfg(unix)]
            load_ptr!(
                ptr_r_writeconsoleex,
                b"ptr_R_WriteConsoleEx\0",
                WriteConsoleExFunc
            );
            #[cfg(unix)]
            load_ptr!(
                ptr_r_writeconsole,
                b"ptr_R_WriteConsole\0",
                Option<unsafe extern "C" fn(*const c_char, c_int)>
            );

            // Load console file pointers (Unix only)
            #[cfg(unix)]
            load_ptr!(r_consolefile, b"R_Consolefile\0", *mut std::ffi::c_void);
            #[cfg(unix)]
            load_ptr!(r_outputfile, b"R_Outputfile\0", *mut std::ffi::c_void);

            // Load suicide callback pointer (Unix only)
            #[cfg(unix)]
            load_ptr!(
                ptr_r_suicide,
                b"ptr_R_Suicide\0",
                Option<unsafe extern "C-unwind" fn(*const c_char)>
            );

            // Load Windows-specific initialization functions
            #[cfg(windows)]
            load_symbol!(r_defparamsex, b"R_DefParamsEx\0");
            #[cfg(windows)]
            load_symbol!(r_setparams, b"R_SetParams\0");
            #[cfg(windows)]
            load_symbol!(cmdlineoptions, b"cmdlineoptions\0");
            #[cfg(windows)]
            load_symbol!(r_common_command_line, b"R_common_command_line\0");
            // readconsolecfg is exported from R.dll, not Rgraphapp.dll
            #[cfg(windows)]
            load_symbol!(readconsolecfg, b"readconsolecfg\0");
            // getRUser returns R's `~` home directory as seen by R
            #[cfg(windows)]
            load_symbol!(get_r_user, b"getRUser\0");

            // Load Rgraphapp.dll functions (GA_initapp)
            #[cfg(windows)]
            let ga_initapp = {
                // Find Rgraphapp.dll in the same directory as R.dll
                let rgraphapp_path = library_path.parent().map(|p| p.join("Rgraphapp.dll"));

                log::info!(
                    "[WINDOWS] Looking for Rgraphapp.dll at: {:?}",
                    rgraphapp_path
                );

                if let Some(ref path) = rgraphapp_path {
                    if path.exists() {
                        log::info!("[WINDOWS] Rgraphapp.dll exists, loading...");

                        match crate::windows_loader::open(path) {
                            Ok(graphapp_lib) => {
                                log::info!("[WINDOWS] Rgraphapp.dll loaded successfully");
                                let graphapp_lib = Library::from(graphapp_lib);

                                let ga_initapp: Option<
                                    unsafe extern "C" fn(c_int, *mut *mut c_char) -> c_int,
                                > = graphapp_lib
                                    .get::<unsafe extern "C" fn(c_int, *mut *mut c_char) -> c_int>(
                                        b"GA_initapp\0",
                                    )
                                    .ok()
                                    .map(|s| *s);
                                log::info!(
                                    "[WINDOWS] GA_initapp: {}",
                                    if ga_initapp.is_some() {
                                        "found"
                                    } else {
                                        "not found"
                                    }
                                );

                                // Leak the library so it stays loaded
                                std::mem::forget(graphapp_lib);

                                ga_initapp
                            }
                            Err(e) => {
                                log::warn!("[WINDOWS] Failed to load Rgraphapp.dll: {:?}", e);
                                None
                            }
                        }
                    } else {
                        log::warn!("[WINDOWS] Rgraphapp.dll not found at {:?}", path);
                        None
                    }
                } else {
                    log::warn!("[WINDOWS] Could not determine Rgraphapp.dll path");
                    None
                }
            };

            // Load R state variables (as raw pointers - these are global ints, not pointers)
            // We need to get the address of these symbols, not their values.
            // library.get::<T>() requires size_of::<T>() to be pointer-sized
            // (Symbol<T> transmutes the symbol address into T), so get::<c_int>
            // always fails with IncompatibleSize on 64-bit targets. Use a
            // pointer-sized type and try_as_raw_ptr() to get the symbol address.
            #[cfg(unix)]
            let r_interactive: *mut c_int = library
                .get::<usize>(b"R_Interactive\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());
            #[cfg(unix)]
            let r_signalhandlers: *mut c_int = library
                .get::<usize>(b"R_SignalHandlers\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());
            #[cfg(unix)]
            let r_running_as_main_program: *mut c_int = library
                .get::<usize>(b"R_running_as_main_program\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());
            #[cfg(unix)]
            let r_interrupts_pending: *mut c_int = library
                .get::<usize>(b"R_interrupts_pending\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());
            #[cfg(unix)]
            let r_interrupts_suspended: *mut c_int = library
                .get::<usize>(b"R_interrupts_suspended\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());

            // On Windows, library.get::<T>() requires size_of::<T>() == size_of::<FARPROC>()
            // (pointer-sized). Using c_int (4 bytes) fails the size check on 64-bit Windows.
            // We use try_as_raw_ptr() to get the symbol address as a raw pointer instead.
            #[cfg(windows)]
            let r_interactive: *mut c_int = library
                .get::<usize>(b"R_Interactive\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());
            #[cfg(windows)]
            let r_signalhandlers: *mut c_int = library
                .get::<usize>(b"R_SignalHandlers\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());
            #[cfg(windows)]
            let r_running_as_main_program: *mut c_int = library
                .get::<usize>(b"R_running_as_main_program\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());
            #[cfg(windows)]
            let user_break: *mut c_int = library
                .get::<usize>(b"UserBreak\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());
            #[cfg(windows)]
            let r_interrupts_pending: *mut c_int = library
                .get::<usize>(b"R_interrupts_pending\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());
            #[cfg(windows)]
            let r_interrupts_suspended: *mut c_int = library
                .get::<usize>(b"R_interrupts_suspended\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());
            #[cfg(windows)]
            let character_mode: *mut c_int = library
                .get::<usize>(b"CharacterMode\0")
                .ok()
                .and_then(|s| s.try_as_raw_ptr())
                .map(|p| p as *mut c_int)
                .unwrap_or(std::ptr::null_mut());

            // Load event processing function (cross-platform)
            load_symbol!(r_processevents, b"R_ProcessEvents\0");

            // Load Unix-specific event processing functions
            #[cfg(unix)]
            load_symbol!(r_checkactivity, b"R_checkActivity\0");
            #[cfg(unix)]
            load_symbol!(r_runhandlers, b"R_runHandlers\0");
            #[cfg(unix)]
            let r_inputhandlers: *mut *mut std::ffi::c_void = library
                .get::<*mut std::ffi::c_void>(b"R_InputHandlers\0")
                .map(|s| s.into_raw().into_raw() as *mut *mut std::ffi::c_void)
                .unwrap_or(std::ptr::null_mut());
            #[cfg(unix)]
            load_ptr!(
                ptr_r_polledevents,
                b"R_PolledEvents\0",
                Option<unsafe extern "C" fn()>
            );
            #[cfg(unix)]
            let r_wait_usec = library
                .get::<usize>(b"R_wait_usec\0")
                .map(|symbol| symbol.into_raw().into_raw() as *mut c_int)
                .unwrap_or(std::ptr::null_mut());

            Ok(RLibrary {
                _library: library,
                r_get_embedding_dll_info,
                r_register_routines,
                rf_initialize_r,
                setup_rmainloop,
                run_rmainloop,
                rf_endembeddedr,
                r_parsevector,
                rf_protect,
                rf_unprotect,
                r_preserve_object,
                r_release_object,
                r_tryeval,
                rf_mkchar,
                rf_mkstring,
                rf_scalarstringmaybe,
                r_charsxp,
                rf_allocvector,
                rf_length,
                rf_xlength,
                set_string_elt,
                string_elt,
                vector_elt,
                set_vector_elt,
                rf_mkcharlence,
                rf_translatecharutf8,
                rf_getcharce,
                vmaxget,
                vmaxset,
                altrep,
                rf_typeof,
                rf_isstring,
                rf_printvalue,
                rf_install,
                rf_installtrchar,
                printname,
                r_bytecode_expr,
                rf_lcons,
                rf_cons,
                car,
                cdr,
                enclos,
                logical,
                integer,
                real,
                rf_scalarreal,
                rf_getattrib,
                rf_setattrib,
                r_toplevelexec,
                rf_eval,
                r_nilvalue,
                r_na_string,
                r_globalenv,
                r_baseenv,
                r_basenamespace,
                r_emptyenv,
                r_unboundvalue,
                r_namessymbol,
                r_classsymbol,
                rf_findvar,
                rf_findvar_in_frame,
                r_exists_var_in_frame,
                r_ls_internal3,
                r_missingarg,
                r_get_binding_type,
                r_namespace_registry,
                r_delayed_binding_expression,
                r_delayed_binding_environment,
                r_get_var,
                prvalue,
                prcode,
                prenv,
                r_binding_is_active,
                r_binding_is_locked,
                rf_definevar,
                rf_scalarlogical,
                rf_scalarinteger,
                rf_errorcall,
                rf_get_option1,
                rf_onintr,
                r_cstacklimit,
                #[cfg(unix)]
                ptr_r_readconsole,
                #[cfg(unix)]
                ptr_r_resetconsole,
                #[cfg(unix)]
                ptr_r_writeconsoleex,
                #[cfg(unix)]
                ptr_r_writeconsole,
                #[cfg(unix)]
                r_consolefile,
                #[cfg(unix)]
                r_outputfile,
                #[cfg(unix)]
                ptr_r_suicide,
                #[cfg(windows)]
                r_defparamsex,
                #[cfg(windows)]
                r_setparams,
                #[cfg(windows)]
                cmdlineoptions,
                #[cfg(windows)]
                r_common_command_line,
                #[cfg(windows)]
                readconsolecfg,
                #[cfg(windows)]
                get_r_user,
                #[cfg(windows)]
                ga_initapp,
                r_interactive,
                r_signalhandlers,
                r_running_as_main_program,
                r_interrupts_pending,
                #[cfg(windows)]
                user_break,
                r_interrupts_suspended,
                #[cfg(windows)]
                character_mode,
                r_processevents,
                #[cfg(unix)]
                r_checkactivity,
                #[cfg(unix)]
                r_runhandlers,
                #[cfg(unix)]
                r_inputhandlers,
                #[cfg(unix)]
                ptr_r_polledevents,
                #[cfg(unix)]
                r_wait_usec,
            })
        }
    }
}

/// Initialize the global R library.
pub(crate) fn init_r_library(library_path: &Path) -> RResult<()> {
    R_LIBRARY
        .set(RLibrary::load(library_path)?)
        .map_err(|_| RError::EvalError("R library already initialized".to_string()))
}

/// Get a reference to the global R library.
pub fn r_library() -> RResult<&'static RLibrary> {
    R_LIBRARY.get().ok_or(RError::NotInitialized)
}

/// Get R_NilValue.
pub fn r_nil_value() -> RResult<SEXP> {
    let lib = r_library()?;
    unsafe { Ok(*lib.r_nilvalue) }
}
