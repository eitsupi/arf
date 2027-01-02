//! Inspect and adjust the console of a running arf from outside it.
//!
//! A process can be attached to only one console, and detaching the test
//! process would disturb the cases running in parallel. Each request therefore
//! runs in a child, which is this test binary started again with a filter for
//! `console_probe_child`.

use crate::common::try_poll_until;
use crate::support::{POLL_INTERVAL, WAIT};
use anyhow::{Context, Result, ensure};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::windows::io::AsRawHandle;
use std::process::{Command, Stdio};
use windows_sys::Win32::System::Console::{
    AttachConsole, ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, FreeConsole,
    GetConsoleMode, INPUT_RECORD, KEY_EVENT, PeekConsoleInputW, SetConsoleMode,
};

const PID_ENV: &str = "ARF_TEST_CONSOLE_PROBE_PID";
const ENTERS_ENV: &str = "ARF_TEST_CONSOLE_PROBE_ENTERS";
const MODES_ENV: &str = "ARF_TEST_CONSOLE_PROBE_MODES";
const REPORT_ENV: &str = "ARF_TEST_CONSOLE_PROBE_REPORT";

/// The two settings which the line editor turns on together for a read.
#[derive(Clone, Copy, Debug)]
pub struct PasteModes {
    /// `ENABLE_VIRTUAL_TERMINAL_INPUT` on the console input buffer.
    pub vt_input: bool,
    /// Bracketed paste mode (`?2004`) in the terminal.
    pub bracketed_paste: bool,
}

/// Put the console of `pid` in `modes` until something else changes them.
pub fn set_paste_modes(pid: u32, modes: PasteModes) -> Result<()> {
    let value = format!("{} {}", modes.vt_input, modes.bracketed_paste);
    run_probe(pid, MODES_ENV, &value)?;
    Ok(())
}

/// Wait until the console of `pid` has queued `enters` presses of Enter which
/// no process has read, and return the characters of every queued key press.
///
/// Windows queues input without echoing it while nothing reads the console, so
/// the screen cannot show that the input has arrived.
pub fn wait_for_queued_enters(pid: u32, enters: usize) -> Result<String> {
    run_probe(pid, ENTERS_ENV, &enters.to_string())
}

fn run_probe(pid: u32, request: &str, value: &str) -> Result<String> {
    let directory = tempfile::tempdir()?;
    let report = directory.path().join("report");
    let output = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "console_probe::console_probe_child",
            "--ignored",
            "--nocapture",
        ])
        .env(PID_ENV, pid.to_string())
        .env(request, value)
        .env(REPORT_ENV, &report)
        .stdin(Stdio::null())
        .output()?;
    ensure!(
        output.status.success(),
        "console probe failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&report).context("console probe left no report")
}

/// Does nothing unless `run_probe` started it.
#[test]
#[ignore = "runs as a child process of other tests"]
fn console_probe_child() -> Result<()> {
    let Ok(pid) = std::env::var(PID_ENV) else {
        return Ok(());
    };
    let report = std::env::var_os(REPORT_ENV).context("missing report path")?;
    attach_to_console_of(pid.parse()?)?;
    if let Ok(modes) = std::env::var(MODES_ENV) {
        let (vt_input, bracketed_paste) = modes.split_once(' ').context("invalid modes")?;
        apply_paste_modes(PasteModes {
            vt_input: vt_input.parse()?,
            bracketed_paste: bracketed_paste.parse()?,
        })?;
        std::fs::write(report, "")?;
        return Ok(());
    }
    let enters: usize = std::env::var(ENTERS_ENV)?.parse()?;
    let input = open_console("CONIN$")?;
    let mut last = String::new();
    let queued = try_poll_until(WAIT, POLL_INTERVAL, || {
        last = queued_characters(&input)?;
        Ok((last.matches('\r').count() >= enters).then(|| last.clone()))
    })?
    .with_context(|| format!("expected {enters} queued Enter presses, found {last:?}"))?;
    std::fs::write(report, queued)?;
    Ok(())
}

/// Put the console of this process in `modes`.
pub fn apply_paste_modes(modes: PasteModes) -> Result<()> {
    let input = open_console("CONIN$")?;
    let mode = console_mode(&input)?;
    set_console_mode(
        &input,
        if modes.vt_input {
            mode | ENABLE_VIRTUAL_TERMINAL_INPUT
        } else {
            mode & !ENABLE_VIRTUAL_TERMINAL_INPUT
        },
    )?;

    let mut output = open_console("CONOUT$")?;
    let mode = console_mode(&output)?;
    set_console_mode(&output, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING)?;
    let written = output.write_all(if modes.bracketed_paste {
        b"\x1b[?2004h"
    } else {
        b"\x1b[?2004l"
    });
    set_console_mode(&output, mode)?;
    Ok(written?)
}

/// Return the input mode of this process's console, and its queued characters.
pub fn input_state() -> Result<(u32, String)> {
    let input = open_console("CONIN$")?;
    Ok((console_mode(&input)?, queued_characters(&input)?))
}

fn open_console(name: &str) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(name)
        .with_context(|| format!("failed to open {name}"))
}

fn console_mode(console: &File) -> Result<u32> {
    let mut mode = 0;
    ensure!(
        unsafe { GetConsoleMode(console.as_raw_handle(), &mut mode) } != 0,
        "failed to read the console mode: {}",
        std::io::Error::last_os_error()
    );
    Ok(mode)
}

fn set_console_mode(console: &File, mode: u32) -> Result<()> {
    ensure!(
        unsafe { SetConsoleMode(console.as_raw_handle(), mode) } != 0,
        "failed to set the console mode: {}",
        std::io::Error::last_os_error()
    );
    Ok(())
}

fn attach_to_console_of(pid: u32) -> Result<()> {
    // Fails when the test runner has no console, which is fine.
    unsafe { FreeConsole() };
    ensure!(
        unsafe { AttachConsole(pid) } != 0,
        "failed to attach to the console of {pid}: {}",
        std::io::Error::last_os_error()
    );
    Ok(())
}

/// Read the characters of the queued key presses without removing them.
fn queued_characters(input: &File) -> Result<String> {
    let mut records = vec![INPUT_RECORD::default(); 1024];
    let mut count = 0;
    ensure!(
        unsafe {
            PeekConsoleInputW(
                input.as_raw_handle(),
                records.as_mut_ptr(),
                records.len().try_into()?,
                &mut count,
            )
        } != 0,
        "failed to peek at the console input: {}",
        std::io::Error::last_os_error()
    );
    let units: Vec<u16> = records[..count as usize]
        .iter()
        .filter(|record| u32::from(record.EventType) == KEY_EVENT)
        // The event type selects the union member, and the console fills in
        // the UTF-16 member for the wide API.
        .map(|record| unsafe { record.Event.KeyEvent })
        .filter(|key| key.bKeyDown != 0)
        .map(|key| unsafe { key.uChar.UnicodeChar })
        .filter(|unit| *unit != 0)
        .collect();
    Ok(String::from_utf16_lossy(&units))
}
