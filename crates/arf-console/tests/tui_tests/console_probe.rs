//! Inspect the console of a running arf from outside it.
//!
//! A process can be attached to only one console, and detaching the test
//! process would disturb the cases running in parallel. Each request therefore
//! runs in a child, which is this test binary started again with a filter for
//! `console_probe_child`.

use crate::common::try_poll_until;
use crate::support::{POLL_INTERVAL, WAIT};
use anyhow::{Context, Result, ensure};
use std::fs::{File, OpenOptions};
use std::os::windows::io::AsRawHandle;
use std::process::{Command, Stdio};
use windows_sys::Win32::System::Console::{
    AttachConsole, FreeConsole, INPUT_RECORD, KEY_EVENT, PeekConsoleInputW,
};

const PID_ENV: &str = "ARF_TEST_CONSOLE_PROBE_PID";
const ENTERS_ENV: &str = "ARF_TEST_CONSOLE_PROBE_ENTERS";
const REPORT_ENV: &str = "ARF_TEST_CONSOLE_PROBE_REPORT";

/// Wait until the console of `pid` has queued `enters` presses of Enter which
/// no process has read, and return the characters of every queued key press.
///
/// Windows queues input without echoing it while nothing reads the console, so
/// the screen cannot show that the input has arrived.
pub fn wait_for_queued_enters(pid: u32, enters: usize) -> Result<String> {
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
        .env(ENTERS_ENV, enters.to_string())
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

/// Does nothing unless `wait_for_queued_enters` started it.
#[test]
#[ignore = "runs as a child process of other tests"]
fn console_probe_child() -> Result<()> {
    let Ok(pid) = std::env::var(PID_ENV) else {
        return Ok(());
    };
    let enters: usize = std::env::var(ENTERS_ENV)?.parse()?;
    let report = std::env::var_os(REPORT_ENV).context("missing report path")?;
    attach_to_console_of(pid.parse()?)?;
    let input = OpenOptions::new().read(true).write(true).open("CONIN$")?;
    let mut last = String::new();
    let queued = try_poll_until(WAIT, POLL_INTERVAL, || {
        last = queued_characters(&input)?;
        Ok((last.matches('\r').count() >= enters).then(|| last.clone()))
    })?
    .with_context(|| format!("expected {enters} queued Enter presses, found {last:?}"))?;
    std::fs::write(report, queued)?;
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
