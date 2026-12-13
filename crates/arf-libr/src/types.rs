//! R type definitions.
//!
//! These types mirror R's internal C types.

use std::os::raw::{c_char, c_int};
use std::os::raw::{c_uint, c_void};

/// R's SEXPREC structure (opaque).
#[repr(C)]
pub struct SEXPREC {
    _private: [u8; 0],
}

/// SEXP is a pointer to SEXPREC.
pub type SEXP = *mut SEXPREC;

/// R's opaque DLL registration information.
#[repr(C)]
pub struct DllInfo {
    _private: [u8; 0],
}

/// Function pointer accepted by R's native routine registration API.
#[allow(non_camel_case_types)]
pub type DL_FUNC = Option<unsafe extern "C" fn() -> *mut c_void>;

#[allow(non_camel_case_types)]
pub type R_NativePrimitiveArgType = c_uint;

/// C and Fortran routine definition used by R's registration API.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct R_CMethodDef {
    pub name: *const c_char,
    pub fun: DL_FUNC,
    pub num_args: c_int,
    pub types: *mut R_NativePrimitiveArgType,
}

#[allow(non_camel_case_types)]
pub type R_FortranMethodDef = R_CMethodDef;

/// A `.Call` routine definition used by `R_registerRoutines`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct R_CallMethodDef {
    pub name: *const c_char,
    pub fun: DL_FUNC,
    pub num_args: c_int,
}

#[allow(non_camel_case_types)]
pub type R_ExternalMethodDef = R_CallMethodDef;

/// R's Rboolean type.
pub type Rboolean = c_int;

/// R TRUE value.
pub const R_TRUE: Rboolean = 1;

/// R FALSE value.
pub const R_FALSE: Rboolean = 0;

/// Parse status returned by R_ParseVector.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseStatus {
    Null = 0,
    Ok = 1,
    Incomplete = 2,
    Error = 3,
    Eof = 4,
}

/// SEXP type tags.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SexpType {
    NilSxp = 0,
    SymSxp = 1,
    ListSxp = 2,
    ClosSxp = 3,
    EnvSxp = 4,
    PromSxp = 5,
    LangSxp = 6,
    SpecialSxp = 7,
    BuiltinSxp = 8,
    CharSxp = 9,
    LglSxp = 10,
    IntSxp = 13,
    RealSxp = 14,
    CplxSxp = 15,
    StrSxp = 16,
    DotSxp = 17,
    AnySxp = 18,
    VecSxp = 19,
    ExprSxp = 20,
    BcodeSxp = 21,
    ExtptrSxp = 22,
    WeakrefSxp = 23,
    RawSxp = 24,
    S4Sxp = 25,
}

/// R's `R_BindingType_t` (R 4.6.0 and later), returned by `R_GetBindingType`.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingType {
    Unbound = 0,
    Value = 1,
    Missing = 2,
    Delayed = 3,
    Forced = 4,
    Active = 5,
}

impl BindingType {
    /// Convert a raw `R_BindingType_t` value.
    pub fn from_raw(value: c_int) -> Option<Self> {
        match value {
            0 => Some(Self::Unbound),
            1 => Some(Self::Value),
            2 => Some(Self::Missing),
            3 => Some(Self::Delayed),
            4 => Some(Self::Forced),
            5 => Some(Self::Active),
            _ => None,
        }
    }
}

/// R's `cetype_t` encoding tag for a CHARSXP: native encoding.
pub const CE_NATIVE: c_int = 0;
/// R's `cetype_t` encoding tag for a CHARSXP: UTF-8.
pub const CE_UTF8: c_int = 1;
/// R's `cetype_t` encoding tag for a CHARSXP: Latin-1.
pub const CE_LATIN1: c_int = 2;
/// R's `cetype_t` encoding tag for a CHARSXP: raw bytes with no declared encoding.
pub const CE_BYTES: c_int = 3;

/// Pointer to C function for console read callback.
pub type ReadConsoleFunc = Option<
    unsafe extern "C-unwind" fn(
        prompt: *const c_char,
        buf: *mut c_char,
        buflen: c_int,
        hist: c_int,
    ) -> c_int,
>;

/// Pointer to C function for console write callback.
pub type WriteConsoleExFunc =
    Option<unsafe extern "C" fn(buf: *const c_char, buflen: c_int, otype: c_int)>;

// Windows-specific types for R initialization
// On Windows, R uses a params struct instead of global function pointers

/// Windows UI mode.
#[cfg(windows)]
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UImode {
    RGui = 0,
    RTerm = 1,
    LinkDLL = 2,
}

// R defines CharacterMode as a C enum (int-sized). Ensure our repr(u32)
// matches c_int so the pointer cast in sys.rs is safe.
#[cfg(windows)]
const _: () = assert!(
    std::mem::size_of::<UImode>() == std::mem::size_of::<std::ffi::c_int>(),
    "UImode size must match c_int (R's CharacterMode type)"
);

/// Windows startup action type.
#[cfg(windows)]
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaType {
    NoRestore = 0,
    Restore = 1,
    Default = 2,
    NoSave = 3,
    Save = 4,
    SaveAsk = 5,
    Suicide = 6,
}

/// Windows Rstart structure for R initialization.
///
/// On Windows, R uses this struct to configure console callbacks
/// instead of global function pointers like ptr_R_ReadConsole.
#[cfg(windows)]
#[repr(C)]
pub struct Rstart {
    pub r_quiet: Rboolean,
    pub r_no_echo: Rboolean,
    pub r_interactive: Rboolean,
    pub r_verbose: Rboolean,
    pub load_site_file: Rboolean,
    pub load_init_file: Rboolean,
    pub debug_init_file: Rboolean,
    pub restore_action: SaType,
    pub save_action: SaType,
    pub vsize: usize,
    pub nsize: usize,
    pub max_vsize: usize,
    pub max_nsize: usize,
    pub ppsize: usize,
    // Bitfield: NoRenviron (16 bits) + RstartVersion (16 bits)
    pub bitfield: u32,
    /// R 4.4.0+ (`--max-connections`). Before R 4.4.0 this slot is the
    /// padding before `rhome`, so the later fields keep their offsets on every
    /// supported (64-bit) Windows R. arf never reads or writes it: R 4.4.0+
    /// initializes it in R_DefParamsEx, while older R leaves the padding as is.
    pub nconnections: c_int,
    /// R_HOME path
    pub rhome: *mut c_char,
    /// HOME path
    pub home: *mut c_char,
    pub read_console: ReadConsoleFunc,
    pub write_console: Option<unsafe extern "C" fn(*const c_char, c_int)>,
    /// ProcessEvents callback
    pub callback: Option<unsafe extern "C" fn()>,
    pub show_message: Option<unsafe extern "C" fn(*const c_char)>,
    pub yes_no_cancel: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    pub busy: Option<unsafe extern "C" fn(c_int)>,
    pub character_mode: UImode,
    pub write_console_ex: WriteConsoleExFunc,
    /// R 4.0.0+
    pub emit_embedded_utf8: Rboolean,
    /// R 4.2.0+ (RstartVersion 1)
    pub cleanup: Option<unsafe extern "C" fn(SaType, c_int, c_int)>,
    pub clearerr_console: Option<unsafe extern "C" fn()>,
    pub flush_console: Option<unsafe extern "C" fn()>,
    pub reset_console: Option<unsafe extern "C" fn()>,
    pub suicide: Option<unsafe extern "C" fn(*const c_char)>,
}

// Windows R is 64-bit only since R 4.2.0, the oldest version arf can embed
// there. These offsets and the size follow R's RStartup.h for 64-bit Windows.
// They are the same for R 4.2.x through current R, because R 4.4.0 placed
// `nconnections` in the padding that preceded `rhome`.
#[cfg(windows)]
const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(
        size_of::<*mut c_char>() == 8,
        "Windows R requires a 64-bit target"
    );
    assert!(offset_of!(Rstart, bitfield) == 80);
    assert!(offset_of!(Rstart, nconnections) == 84);
    assert!(offset_of!(Rstart, rhome) == 88);
    assert!(offset_of!(Rstart, write_console_ex) == 160);
    assert!(offset_of!(Rstart, cleanup) == 176);
    assert!(size_of::<Rstart>() == 216);
};
