//! Observe the console of a running arf from outside it.
//!
//! A process can be attached to only one console, and detaching the test
//! process would disturb the cases running in parallel. The probe therefore
//! runs as a child, which is this test binary started again with a filter for
//! `console_probe_child`.

use crate::common::try_poll_until;
use crate::support::{POLL_INTERVAL, WAIT};
use anyhow::{Context, Result, ensure};
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use tempfile::TempDir;
use windows_sys::Win32::System::Console::{
    AttachConsole, FreeConsole, GetConsoleMode, GetConsoleProcessList, INPUT_RECORD, KEY_EVENT,
    PeekConsoleInputW,
};

const PID_ENV: &str = "ARF_TEST_CONSOLE_PROBE_PID";
/// A number of Enter presses to wait for, or nothing to wait for arf to exit.
const ENTERS_ENV: &str = "ARF_TEST_CONSOLE_PROBE_ENTERS";
const DIRECTORY_ENV: &str = "ARF_TEST_CONSOLE_PROBE_DIRECTORY";

/// A process attached to the console of a running arf.
pub struct ConsoleProbe {
    child: Child,
    directory: TempDir,
}

impl ConsoleProbe {
    /// Attach to the console of `pid`, and watch its input queue until it holds
    /// `enters` presses of Enter which no process has read.
    ///
    /// Returns once the probe is attached, so that attaching cannot be mistaken
    /// for a process which a later evaluation starts.
    pub fn watch_for_enters(pid: u32, enters: usize) -> Result<Self> {
        Self::attach(pid, Some(enters))
    }

    /// Attach to the console of `pid`, and wait until every other process has
    /// left it. The probe keeps the console alive, so that it can see the mode
    /// which arf leaves to the shell that started it.
    pub fn watch_for_exit(pid: u32) -> Result<Self> {
        Self::attach(pid, None)
    }

    fn attach(pid: u32, enters: Option<usize>) -> Result<Self> {
        let directory = tempfile::tempdir()?;
        let output = File::create(directory.path().join("output"))?;
        let child = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "console_probe::console_probe_child",
                "--ignored",
                "--nocapture",
            ])
            .env(PID_ENV, pid.to_string())
            .env(
                ENTERS_ENV,
                enters.map(|enters| enters.to_string()).unwrap_or_default(),
            )
            .env(DIRECTORY_ENV, directory.path())
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output)
            .spawn()?;
        let mut probe = Self { child, directory };
        try_poll_until(WAIT, POLL_INTERVAL, || {
            if probe.directory.path().join("attached").exists() {
                return Ok(Some(()));
            }
            ensure!(
                probe.child.try_wait()?.is_none(),
                "console probe failed: {}",
                probe.output()
            );
            Ok(None)
        })?
        .context("console probe did not attach")?;
        Ok(probe)
    }

    /// Wait for the input, and return the characters of every queued key press.
    ///
    /// Windows queues input without echoing it while nothing reads the console,
    /// so the screen cannot show that the input has arrived.
    pub fn queued_input(self) -> Result<String> {
        self.report()
    }

    /// Wait for the exit, and return the console input modes from when the
    /// probe attached and from after the exit.
    pub fn input_modes(self) -> Result<(u32, u32)> {
        let report = self.report()?;
        let (attached, left) = report.split_once(' ').context("invalid report")?;
        Ok((attached.parse()?, left.parse()?))
    }

    fn report(mut self) -> Result<String> {
        let status = try_poll_until(WAIT + WAIT, POLL_INTERVAL, || Ok(self.child.try_wait()?))?
            .context("console probe did not finish")?;
        ensure!(status.success(), "console probe failed: {}", self.output());
        std::fs::read_to_string(self.directory.path().join("report"))
            .context("console probe left no report")
    }

    fn output(&self) -> String {
        let mut text = String::new();
        let _ = File::open(self.directory.path().join("output"))
            .and_then(|mut file| file.read_to_string(&mut text));
        text
    }
}

impl Drop for ConsoleProbe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Does nothing unless a `ConsoleProbe` started it.
#[test]
#[ignore = "runs as a child process of other tests"]
fn console_probe_child() -> Result<()> {
    let Ok(pid) = std::env::var(PID_ENV) else {
        return Ok(());
    };
    let enters = std::env::var(ENTERS_ENV)?;
    let directory: PathBuf = std::env::var_os(DIRECTORY_ENV)
        .context("missing report directory")?
        .into();
    attach_to_console_of(pid.parse()?)?;
    let input = OpenOptions::new().read(true).write(true).open("CONIN$")?;
    let attached_mode = input_mode(&input)?;
    std::fs::write(directory.join("attached"), "")?;
    if enters.is_empty() {
        try_poll_until(WAIT + WAIT, POLL_INTERVAL, || {
            Ok((attached_process_count()? == 1).then_some(()))
        })?
        .context("arf did not leave the console")?;
        std::fs::write(
            directory.join("report"),
            format!("{attached_mode} {}", input_mode(&input)?),
        )?;
        return Ok(());
    }
    let enters: usize = enters.parse()?;
    let mut last = String::new();
    let queued = try_poll_until(WAIT, POLL_INTERVAL, || {
        last = queued_characters(&input)?;
        Ok((last.matches('\r').count() >= enters).then(|| last.clone()))
    })?
    .with_context(|| format!("expected {enters} queued Enter presses, found {last:?}"))?;
    std::fs::write(directory.join("report"), queued)?;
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

fn attached_process_count() -> Result<u32> {
    let mut processes = [0; 64];
    let count = unsafe { GetConsoleProcessList(processes.as_mut_ptr(), 64) };
    ensure!(
        count != 0,
        "failed to list the console's processes: {}",
        std::io::Error::last_os_error()
    );
    Ok(count)
}

fn input_mode(input: &File) -> Result<u32> {
    let mut mode = 0;
    ensure!(
        unsafe { GetConsoleMode(input.as_raw_handle(), &mut mode) } != 0,
        "failed to read the console input mode: {}",
        std::io::Error::last_os_error()
    );
    Ok(mode)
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
