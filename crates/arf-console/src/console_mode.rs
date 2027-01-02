//! Console mode restoration helpers.

#[cfg(windows)]
mod imp {
    use crate::sync::LockRecover;
    use std::ffi::c_void;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicPtr;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
    use std::time::Duration;
    use windows_sys::Win32::{
        Foundation::{HANDLE, INVALID_HANDLE_VALUE},
        System::Console::{
            ENABLE_ECHO_INPUT, ENABLE_VIRTUAL_TERMINAL_INPUT, GetConsoleMode,
            GetConsoleProcessList, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
        },
    };

    static ORIGINAL_INPUT_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static ORIGINAL_INPUT_MODE: AtomicU32 = AtomicU32::new(0);
    static HAS_ORIGINAL_INPUT_MODE: AtomicBool = AtomicBool::new(false);
    static ATEXIT_REGISTERED: AtomicBool = AtomicBool::new(false);

    /// The evaluation being watched for child processes, if any. The watcher
    /// changes the console only while it holds this lock, so clearing the value
    /// stops it before the R thread changes the console itself.
    static WATCHED_EVALUATION: Mutex<Option<Evaluation>> = Mutex::new(None);
    static NEXT_EVALUATION_ID: AtomicU64 = AtomicU64::new(0);
    const WATCH_INTERVAL: Duration = Duration::from_millis(20);

    struct Evaluation {
        id: u64,
        /// The input mode which the evaluation started with.
        mode: u32,
        /// The processes which already shared the console with arf.
        processes: Vec<u32>,
    }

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
    /// and always leaves it off afterwards, even if it was on before.
    ///
    /// Call this when R asks for input, which also stops the watcher, and again
    /// after each read. Call `release_vt_input_to_children` when R gets the
    /// input.
    pub(crate) fn keep_vt_input() {
        *WATCHED_EVALUATION.lock_recover() = None;
        if let Some(handle) = handle_started_without_vt_input() {
            set_vt_input(handle, true);
        }
    }

    /// Turn VT input off once the evaluation that is about to start runs a
    /// program on this console.
    ///
    /// Programs which read lines from the console get escape sequences instead
    /// of line editing while VT input is on. R starts programs without telling
    /// arf, so watch the processes attached to the console. After one starts,
    /// VT input stays off until R asks for input again: turning it back on
    /// could change the console while something else is using it.
    pub(crate) fn release_vt_input_to_children() {
        let Some(handle) = handle_started_without_vt_input() else {
            return;
        };
        let Some(mode) = input_mode(handle) else {
            return;
        };
        if mode & ENABLE_VIRTUAL_TERMINAL_INPUT == 0 {
            return;
        }
        let Some(processes) = console_processes() else {
            set_vt_input(handle, false);
            return;
        };
        let mut watched = WATCHED_EVALUATION.lock_recover();
        let id = NEXT_EVALUATION_ID.fetch_add(1, Ordering::Relaxed);
        let watcher = std::thread::Builder::new()
            .name("arf-console-watch".to_owned())
            .spawn(move || while watch_for_children(id) {});
        if let Err(error) = watcher {
            log::warn!("Failed to watch for console programs: {error}");
            set_vt_input(handle, false);
            return;
        }
        *watched = Some(Evaluation {
            id,
            mode,
            processes,
        });
    }

    /// Check once for a new process, and return whether to check again.
    fn watch_for_children(id: u64) -> bool {
        std::thread::sleep(WATCH_INTERVAL);
        let mut watched = WATCHED_EVALUATION.lock_recover();
        let Some(evaluation) = watched.as_ref().filter(|evaluation| evaluation.id == id) else {
            return false;
        };
        let started = console_processes().is_none_or(|processes| {
            processes
                .iter()
                .any(|process| !evaluation.processes.contains(process))
        });
        if !started {
            return true;
        }
        // A program which has already changed the mode wants what it set. The
        // console cannot compare and set in one step, so decide and write from
        // one reading to leave the program as little time as possible between.
        let handle = ORIGINAL_INPUT_HANDLE.load(Ordering::Acquire);
        let released = evaluation.mode & !ENABLE_VIRTUAL_TERMINAL_INPUT;
        if input_mode(handle) == Some(evaluation.mode)
            && unsafe { SetConsoleMode(handle, released) } == 0
        {
            log::warn!("Failed to turn VT input off for a console program");
        }
        *watched = None;
        false
    }

    /// The processes attached to this console, or `None` if they are unknown.
    fn console_processes() -> Option<Vec<u32>> {
        let mut processes = vec![0; 64];
        loop {
            let capacity = processes.len().try_into().ok()?;
            let count = unsafe { GetConsoleProcessList(processes.as_mut_ptr(), capacity) };
            if count == 0 {
                return None;
            }
            let count = count as usize;
            // A list that does not fit is not stored at all.
            let fits = count <= processes.len();
            processes.resize(count, 0);
            if fits {
                return Some(processes);
            }
        }
    }

    /// Run `f` without the VT input that `keep_vt_input` left on.
    ///
    /// Use this for programs which arf itself starts on the console, and for
    /// arf's own line reads. It covers a program from its start, which matters
    /// if the program saves the mode to restore it later, as a restarted arf
    /// does.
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
        let Some(mode) = input_mode(handle) else {
            return false;
        };
        let was_on = mode & ENABLE_VIRTUAL_TERMINAL_INPUT != 0;
        if was_on != on
            && unsafe { SetConsoleMode(handle, mode ^ ENABLE_VIRTUAL_TERMINAL_INPUT) } == 0
        {
            log::warn!("Failed to change VT input");
        }
        was_on
    }

    fn input_mode(handle: HANDLE) -> Option<u32> {
        let mut mode = 0;
        if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
            log::warn!("Failed to read the console input mode");
            return None;
        }
        Some(mode)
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
        // Stop the watcher, but do not wait for it: this also runs at exit,
        // when its thread may already be gone.
        if let Ok(mut watched) = WATCHED_EVALUATION.try_lock() {
            *watched = None;
        }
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

    /// Nothing is kept, so there is nothing to release.
    pub(crate) fn release_vt_input_to_children() {}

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
pub(crate) use imp::release_vt_input_to_children;
#[cfg(unix)]
pub(crate) use imp::restore_original_input_mode;
pub(crate) use imp::without_kept_vt_input;
