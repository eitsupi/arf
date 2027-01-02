//! Console mode restoration helpers.

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::atomic::AtomicPtr;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use windows_sys::Win32::{
        Foundation::{HANDLE, INVALID_HANDLE_VALUE},
        System::Console::{
            ENABLE_ECHO_INPUT, ENABLE_VIRTUAL_TERMINAL_INPUT, GetConsoleMode, GetStdHandle,
            STD_INPUT_HANDLE, SetConsoleMode,
        },
    };

    static ORIGINAL_INPUT_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static ORIGINAL_INPUT_MODE: AtomicU32 = AtomicU32::new(0);
    static HAS_ORIGINAL_INPUT_MODE: AtomicBool = AtomicBool::new(false);
    static ATEXIT_REGISTERED: AtomicBool = AtomicBool::new(false);

    /// Restores the original console input mode when dropped.
    ///
    /// `install()` disables input echo immediately so bracketed-paste payloads
    /// sent before the first reedline `read_line()` are not visibly echoed.
    ///
    /// R's `quit()` can terminate the process before Rust destructors run, so
    /// `install()` also registers an `atexit` handler using the same restore
    /// path. Calling the restore path more than once is harmless.
    pub(crate) struct ConsoleModeGuard;

    impl ConsoleModeGuard {
        pub(crate) fn install() -> Self {
            if !HAS_ORIGINAL_INPUT_MODE.load(Ordering::Acquire)
                && let Some(handle) = stdin_handle()
            {
                let mut mode = 0;
                if unsafe { GetConsoleMode(handle, &mut mode) } != 0 {
                    ORIGINAL_INPUT_HANDLE.store(handle, Ordering::Release);
                    ORIGINAL_INPUT_MODE.store(mode, Ordering::Release);
                    HAS_ORIGINAL_INPUT_MODE.store(true, Ordering::Release);
                    disable_echo_input(handle, mode);
                }
            }

            if HAS_ORIGINAL_INPUT_MODE.load(Ordering::Acquire) {
                register_atexit_restore();
            }

            Self
        }
    }

    impl Drop for ConsoleModeGuard {
        fn drop(&mut self) {
            restore_original_input_mode();
        }
    }

    /// Complete the handoff from startup input suppression to reedline.
    ///
    /// The patched crossterm Windows implementation does not restore a
    /// pre-raw snapshot when `disable_raw_mode()` runs. It reads the current
    /// mode and re-enables the three non-raw bits (`ENABLE_LINE_INPUT`,
    /// `ENABLE_ECHO_INPUT`, and `ENABLE_PROCESSED_INPUT`), so startup's
    /// echo-off mode cannot remain as the cooked baseline after the first
    /// read. Keep the guard's full snapshot until process exit, though, so
    /// cleanup still restores all console state, including VT-input bits.
    pub(crate) fn handoff_to_reedline() -> std::io::Result<()> {
        Ok(())
    }

    /// Keep VT input on between the line editor's reads.
    ///
    /// The console drops the bracketed paste markers from input which arrives
    /// while VT input is off, so a paste sent during an evaluation would be
    /// replayed as typed lines. reedline turns VT input on only for each read,
    /// and leaves it on afterwards if it was already on.
    pub(crate) fn keep_vt_input() {
        if let Some(handle) = handle_started_without_vt_input() {
            set_vt_input(handle, true);
        }
    }

    /// Run `f` without the VT input that `keep_vt_input` left on.
    ///
    /// Programs which read lines from the console get escape sequences instead
    /// of line editing while VT input is on. A program may also restore the
    /// mode it started with when it exits, as a restarted arf does.
    pub(crate) fn without_kept_vt_input<R>(f: impl FnOnce() -> R) -> R {
        let Some(handle) = handle_started_without_vt_input() else {
            return f();
        };
        let was_on = set_vt_input(handle, false);
        let result = f();
        if was_on {
            set_vt_input(handle, true);
        }
        result
    }

    /// The console input, unless arf inherited VT input and has to leave it on.
    fn handle_started_without_vt_input() -> Option<HANDLE> {
        (HAS_ORIGINAL_INPUT_MODE.load(Ordering::Acquire)
            && ORIGINAL_INPUT_MODE.load(Ordering::Acquire) & ENABLE_VIRTUAL_TERMINAL_INPUT == 0)
            .then(|| ORIGINAL_INPUT_HANDLE.load(Ordering::Acquire))
    }

    /// Turn VT input on or off, and return whether it was on.
    fn set_vt_input(handle: HANDLE, on: bool) -> bool {
        let mut mode = 0;
        if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
            log::warn!("Failed to read the console input mode");
            return false;
        }
        let was_on = mode & ENABLE_VIRTUAL_TERMINAL_INPUT != 0;
        if was_on != on
            && unsafe { SetConsoleMode(handle, mode ^ ENABLE_VIRTUAL_TERMINAL_INPUT) } == 0
        {
            log::warn!("Failed to change VT input");
        }
        was_on
    }

    fn stdin_handle() -> Option<HANDLE> {
        let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(handle)
        }
    }

    fn register_atexit_restore() {
        if ATEXIT_REGISTERED.swap(true, Ordering::AcqRel) {
            return;
        }

        let result = unsafe { libc::atexit(restore_original_input_mode_at_exit) };
        if result != 0 {
            ATEXIT_REGISTERED.store(false, Ordering::Release);
            log::warn!("Failed to register console mode restore with atexit");
        }
    }

    fn disable_echo_input(handle: HANDLE, mode: u32) {
        let new_mode = mode & !ENABLE_ECHO_INPUT;
        if new_mode != mode && unsafe { SetConsoleMode(handle, new_mode) } == 0 {
            log::warn!("Failed to disable console input echo");
        }
    }

    extern "C" fn restore_original_input_mode_at_exit() {
        restore_original_input_mode();
    }

    pub(crate) fn restore_original_input_mode() {
        if !HAS_ORIGINAL_INPUT_MODE.swap(false, Ordering::AcqRel) {
            return;
        }

        let handle = ORIGINAL_INPUT_HANDLE.load(Ordering::Acquire);
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return;
        }

        let mode = ORIGINAL_INPUT_MODE.load(Ordering::Acquire);
        if unsafe { SetConsoleMode(handle, mode) } == 0 {
            HAS_ORIGINAL_INPUT_MODE.store(true, Ordering::Release);
            log::warn!("Failed to restore original console input mode");
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::System::Console::ENABLE_LINE_INPUT;

        #[test]
        fn echo_input_is_cleared() {
            let mode_with_echo = ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT;
            let new_mode = mode_with_echo & !ENABLE_ECHO_INPUT;
            assert_eq!(0, new_mode & ENABLE_ECHO_INPUT, "echo bit must be cleared");
            assert_ne!(
                0,
                new_mode & ENABLE_LINE_INPUT,
                "other bits must be preserved"
            );
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use crate::sync::LockRecover;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    static ORIGINAL_TERMIOS: Mutex<Option<libc::termios>> = Mutex::new(None);
    // The startup snapshot remains available for Drop/atexit restoration after
    // the one-time handoff. Keeping these responsibilities separate prevents
    // the startup guard from becoming reedline's baseline terminal state.
    static STARTUP_RESTORE_PENDING: AtomicBool = AtomicBool::new(false);
    static ATEXIT_REGISTERED: AtomicBool = AtomicBool::new(false);

    /// Restores the original terminal mode when dropped.
    ///
    /// `install()` disables input echo immediately so bracketed-paste payloads
    /// sent before the first reedline `read_line()` are not visibly echoed.
    pub(crate) struct ConsoleModeGuard;

    impl ConsoleModeGuard {
        pub(crate) fn install() -> Self {
            let mut original = ORIGINAL_TERMIOS.lock_recover();

            if original.is_none() {
                let mut mode: libc::termios = unsafe { std::mem::zeroed() };
                if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut mode) } == 0 {
                    *original = Some(mode);
                    STARTUP_RESTORE_PENDING.store(true, Ordering::Release);
                    disable_echo_input(&mode);
                }
            }

            if original.is_some() {
                register_atexit_restore();
            }

            Self
        }
    }

    impl Drop for ConsoleModeGuard {
        fn drop(&mut self) {
            restore_original_input_mode();
        }
    }

    /// Restore the mode captured before startup suppression after reedline has
    /// returned from its first raw-mode read.
    ///
    /// Unix crossterm snapshots the complete termios immediately before
    /// enabling raw mode, then restores that snapshot in
    /// `disable_raw_mode()`. Because startup already cleared ECHO, that
    /// snapshot would otherwise become the cooked baseline again. This
    /// explicit handoff restores the true startup mode after the first read.
    ///
    /// This is deliberately called after `read_line()` returns. Restoring just
    /// before that call would leave a window in which early PTY input could be
    /// echoed before reedline enables raw mode. A failed restore leaves both
    /// the pending flag and the snapshot intact solely so Drop/atexit cleanup
    /// can retry it; normal R or standalone processing must stop while the
    /// terminal state is unknown.
    pub(crate) fn handoff_to_reedline() -> std::io::Result<()> {
        if !STARTUP_RESTORE_PENDING.load(Ordering::Acquire) {
            return Ok(());
        }

        let original = ORIGINAL_TERMIOS.lock_recover();

        let Some(mode) = original.as_ref() else {
            STARTUP_RESTORE_PENDING.store(false, Ordering::Release);
            return Ok(());
        };

        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, mode) } == 0 {
            STARTUP_RESTORE_PENDING.store(false, Ordering::Release);
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }

    /// Nothing to keep: the Unix line discipline queues paste markers as is.
    pub(crate) fn keep_vt_input() {}

    /// Run `f`. Only Windows keeps a mode which other programs must not see.
    pub(crate) fn without_kept_vt_input<R>(f: impl FnOnce() -> R) -> R {
        f()
    }

    fn register_atexit_restore() {
        if ATEXIT_REGISTERED.swap(true, Ordering::AcqRel) {
            return;
        }

        let result = unsafe { libc::atexit(restore_original_input_mode_at_exit) };
        if result != 0 {
            ATEXIT_REGISTERED.store(false, Ordering::Release);
            log::warn!("Failed to register terminal mode restore with atexit");
        }
    }

    fn disable_echo_input(mode: &libc::termios) {
        let mut new_mode = *mode;
        new_mode.c_lflag &= !libc::ECHO;
        if new_mode.c_lflag != mode.c_lflag
            && unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &new_mode) } != 0
        {
            log::warn!(
                "Failed to disable terminal input echo: {}",
                std::io::Error::last_os_error()
            );
        }
    }

    extern "C" fn restore_original_input_mode_at_exit() {
        restore_original_input_mode();
    }

    pub(crate) fn restore_original_input_mode() {
        let mut original = ORIGINAL_TERMIOS.lock_recover();

        let Some(mode) = original.as_ref() else {
            return;
        };

        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, mode) } == 0 {
            *original = None;
            STARTUP_RESTORE_PENDING.store(false, Ordering::Release);
        } else {
            log::warn!(
                "Failed to restore terminal input mode: {}",
                std::io::Error::last_os_error()
            );
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn echo_flag_is_cleared() {
            let flags = libc::ECHO | libc::ICANON | libc::ISIG;
            let cleared = flags & !libc::ECHO;
            assert_eq!(0, cleared & libc::ECHO);
            assert_ne!(0, cleared & libc::ICANON);
            assert_ne!(0, cleared & libc::ISIG);
        }
    }
}

pub(crate) use imp::ConsoleModeGuard;
pub(crate) use imp::handoff_to_reedline;
pub(crate) use imp::keep_vt_input;
#[cfg(unix)]
pub(crate) use imp::restore_original_input_mode;
pub(crate) use imp::without_kept_vt_input;
