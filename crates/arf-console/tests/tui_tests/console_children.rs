//! Programs which share the console with arf on Windows.
//!
//! arf keeps VT input on between its own reads. Programs which read lines from
//! the console then get escape sequences for the cursor keys, so arf must not
//! leave it on for them.

use super::busy_paste::{BUSY_CODE, RELEASE_ENV, editor_input, queue_during_evaluation};
use super::console_probe::ConsoleProbe;
use super::support::{PROMPT, Terminal, run_case_with};
use anyhow::{Context, Result, ensure};
use std::time::Duration;
use windows_sys::Win32::System::Console::{
    ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_VIRTUAL_TERMINAL_INPUT,
};

const CHILD_ENV: &str = "ARF_TUI_CHILD";
const CHILD_SCRIPT: &str = "@echo off\r\nset /p LINE=CHILD\r\necho GOT [%LINE%]\r\n";

/// Start a program with `command` which reads one line from the console, edit
/// that line with a cursor key, and check what the program read. Then check
/// that arf still keeps the markers of a paste sent during an evaluation.
fn child_edits_its_line(name: &str, command: &str) -> Result<()> {
    let directory = tempfile::tempdir()?;
    let script = directory.path().join("child.cmd");
    let release = directory.path().join("release");
    std::fs::write(&script, CHILD_SCRIPT)?;
    run_case_with(
        Terminal::builder(name)
            .env(CHILD_ENV, script.to_string_lossy().into_owned())
            .env(RELEASE_ENV, release.to_string_lossy().into_owned()),
        |terminal| {
            terminal.wait_for_first_prompt()?;
            terminal.enter(command)?;
            terminal.wait_for("child's prompt", |_, line| line.trim_end() == "CHILD")?;
            // Nobody edits a line sooner than this after its prompt appears.
            std::thread::sleep(Duration::from_millis(250));
            terminal.write("ab")?;
            terminal.key("Left")?;
            terminal.write("c\r")?;
            terminal.wait_for("child's result", |state, line| {
                line.trim_end() == PROMPT && state.text.contains("GOT [")
            })?;
            let text = terminal.state()?.text;
            ensure!(
                text.lines().any(|line| line.trim_end() == "GOT [acb]"),
                "the cursor key did not edit the child's line: {text}"
            );

            queue_during_evaluation(
                terminal,
                BUSY_CODE,
                &editor_input("x <- c(\n  1,\n  2\n)\ncat('AFTER', sum(x), '\\n')"),
            )?;
            std::fs::write(&release, "release")?;
            terminal.wait_for_prompt(Some("AFTER 3"), PROMPT)?;
            terminal.quit()
        },
    )
}

#[test]
fn program_started_by_r_edits_its_line() -> Result<()> {
    child_edits_its_line(
        "child-of-r",
        "invisible(system2('cmd', c('/c', Sys.getenv('ARF_TUI_CHILD'))))",
    )
}

#[test]
fn program_started_by_the_system_command_edits_its_line() -> Result<()> {
    child_edits_its_line("child-of-system-command", ":system %ARF_TUI_CHILD%")
}

/// Quit arf after `session`, and check the mode which its parent gets back.
fn exit_restores_the_input_mode(
    name: &str,
    session: impl FnOnce(&Terminal) -> Result<()>,
) -> Result<()> {
    run_case_with(Terminal::builder(name), |terminal| {
        terminal.wait_for_first_prompt()?;
        session(terminal)?;
        let probe = ConsoleProbe::watch_for_exit(terminal.pid().context("missing arf PID")?)?;
        terminal.quit()?;
        // The line editor was reading when the probe attached, so the modes may
        // differ in what the editor changes, and in nothing else.
        let (editing, left) = probe.input_modes()?;
        let cooked = ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT;
        let expected = (editing | cooked) & !ENABLE_VIRTUAL_TERMINAL_INPUT;
        ensure!(
            left == expected,
            "expected the console input mode {expected:#06x} after the exit, found {left:#06x}"
        );
        Ok(())
    })
}

#[test]
fn quitting_turns_vt_input_off() -> Result<()> {
    exit_restores_the_input_mode("exit-mode", |terminal| {
        terminal.submit("42", "[1] 42", PROMPT)
    })
}

/// A restart runs a second arf on the same console, which takes the mode it
/// finds as the one to restore.
#[test]
fn quitting_after_a_restart_turns_vt_input_off() -> Result<()> {
    exit_restores_the_input_mode("exit-mode-restart", |terminal| {
        terminal.submit("42", "[1] 42", PROMPT)?;
        let checkpoint = terminal.checkpoint()?;
        terminal.enter(":restart")?;
        terminal.wait_for("restart confirmation", |_, line| line.contains("[y/N]:"))?;
        terminal.enter("y")?;
        terminal.wait_for_replacement_prompt(checkpoint, "replacement session")?;
        terminal.submit("43", "[1] 43", PROMPT)
    })
}
