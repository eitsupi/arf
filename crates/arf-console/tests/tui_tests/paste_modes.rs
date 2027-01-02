//! Which terminal setting decides whether a paste sent between two reads
//! keeps its markers.
//!
//! The line editor turns on two settings for each read and off again after it:
//! bracketed paste mode (`?2004`) in the terminal and, on Windows, VT input on
//! the console. These cases hold each setting on its own while nothing reads.
//! They observe the events from crossterm without R or the line editor, and
//! then, on Windows, what arf does with the same input.
//!
//! Every observation is printed even when the case passes.

#[cfg(windows)]
use super::busy_paste::{Outcome, Receiver, send_source};
use super::busy_paste::{SOURCE, editor_input};
#[cfg(windows)]
use super::console_probe::{
    PasteModes, apply_paste_modes, input_state, set_paste_modes, wait_for_queued_enters,
};
#[cfg(windows)]
use super::support::{ERROR_PROMPT, PROMPT, run_case};
use super::support::{POLL_INTERVAL, WAIT};
use crate::common::{poll_until, try_poll_until};
use anyhow::{Context, Result, bail, ensure};
use crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers, poll,
    read,
};
use crossterm::execute;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use serde_json::{Value, json};
use std::io::Write;
use std::time::Duration;
use tui_test::{OpenOptions, Operation, OperationResult, RunOptions, Session, State};

const REPORT_ENV: &str = "ARF_TEST_PASTE_MODES_REPORT";
const RELEASE_ENV: &str = "ARF_TEST_PASTE_MODES_RELEASE";
const VT_INPUT_ENV: &str = "ARF_TEST_PASTE_MODES_VT_INPUT";
const BRACKETED_PASTE_ENV: &str = "ARF_TEST_PASTE_MODES_BRACKETED_PASTE";
const READ_LINE_ENV: &str = "ARF_TEST_PASTE_MODES_READ_LINE";

/// Print `observation` past libtest's capture, which hides the output of
/// passing tests.
fn publish(case: &str, observation: &Value) -> Result<()> {
    let line = format!("paste-modes {case}: {observation}\n");
    std::io::stderr().lock().write_all(line.as_bytes())?;
    Ok(())
}

fn session_state(session: &Session) -> Result<State> {
    match session.execute(Operation::State)? {
        OperationResult::State(state) => Ok(*state),
        _ => bail!("unexpected state response"),
    }
}

/// Run `paste_modes_child` in its own terminal, send `input` between its two
/// reads, and return its report.
fn observe(
    case: &str,
    vt_input: bool,
    bracketed_paste: bool,
    read_line: bool,
    input: &str,
) -> Result<Value> {
    let directory = tempfile::tempdir()?;
    let report = directory.path().join("report.json");
    let release = directory.path().join("release");
    let session = Session::new(case);
    let defaults = OpenOptions::default();
    let opened = session.run(RunOptions {
        backend: defaults.backend,
        program: std::env::current_exe()?.to_string_lossy().into_owned(),
        args: [
            "--exact",
            "paste_modes::paste_modes_child",
            "--ignored",
            "--nocapture",
        ]
        .map(str::to_owned)
        .to_vec(),
        profile: defaults.profile,
        cols: defaults.cols,
        rows: defaults.rows,
        cwd: None,
        env: vec![
            (REPORT_ENV.to_owned(), report.to_string_lossy().into_owned()),
            (
                RELEASE_ENV.to_owned(),
                release.to_string_lossy().into_owned(),
            ),
            (VT_INPUT_ENV.to_owned(), vt_input.to_string()),
            (BRACKETED_PASTE_ENV.to_owned(), bracketed_paste.to_string()),
            (READ_LINE_ENV.to_owned(), read_line.to_string()),
        ],
        wait_ready: Some(false),
        restart: false,
        timeouts: defaults.timeouts,
        recording: defaults.recording,
        style: defaults.style,
    })?;

    let wait_for_text = |text: &str| {
        try_poll_until(WAIT, POLL_INTERVAL, || {
            let state = session_state(&session)?;
            ensure!(state.exited.is_none(), "child exited early: {state:?}");
            Ok(state.text.contains(text).then_some(()))
        })?
        .with_context(|| format!("{text:?} never appeared: {:?}", session_state(&session)))
    };
    wait_for_text("BUSY")?;
    session.execute(Operation::Write { data: input.into() })?;
    #[cfg(windows)]
    wait_for_queued_enters(
        opened.shell_pid.context("missing child PID")?,
        input.matches('\r').count(),
    )?;
    // The cooked terminal echoes input as it queues it.
    #[cfg(unix)]
    {
        let _ = opened;
        wait_for_text("^[[201~")?;
    }
    std::fs::write(&release, "release")?;

    let observation = poll_until(WAIT, POLL_INTERVAL, || {
        serde_json::from_slice(&std::fs::read(&report).ok()?).ok()
    })
    .with_context(|| format!("child left no report: {:?}", session_state(&session)))?;
    publish(case, &observation)?;
    session.close()?;
    Ok(observation)
}

/// Does nothing unless `observe` started it.
#[test]
#[ignore = "runs as a child process of other tests"]
fn paste_modes_child() -> Result<()> {
    let Some(report) = std::env::var_os(REPORT_ENV) else {
        return Ok(());
    };
    let release = std::env::var_os(RELEASE_ENV).context("missing release path")?;
    let bracketed_paste: bool = std::env::var(BRACKETED_PASTE_ENV)?.parse()?;
    let read_line: bool = std::env::var(READ_LINE_ENV)?.parse()?;
    let mut stdout = std::io::stdout();

    // One empty read, in the order the line editor uses, leaves the terminal
    // as an evaluation finds it.
    enable_raw_mode()?;
    execute!(stdout, EnableBracketedPaste)?;
    execute!(stdout, DisableBracketedPaste)?;
    disable_raw_mode()?;

    #[cfg(windows)]
    apply_paste_modes(PasteModes {
        vt_input: std::env::var(VT_INPUT_ENV)?.parse()?,
        bracketed_paste,
    })?;
    #[cfg(unix)]
    if bracketed_paste {
        stdout.write_all(b"\x1b[?2004h")?;
    }
    stdout.write_all(b"BUSY\r\n")?;
    stdout.flush()?;
    poll_until(WAIT, POLL_INTERVAL, || {
        std::path::Path::new(&release).exists().then_some(())
    })
    .context("never released")?;
    #[cfg(windows)]
    let busy = input_state()?;

    let mut received = Vec::new();
    if read_line {
        // What R, or a command it runs, gets from an ordinary line read.
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        received.push(json!({ "line": line }));
    } else {
        enable_raw_mode()?;
        execute!(stdout, EnableBracketedPaste)?;
        // All of the input was queued before the release, so a pause ends it.
        while poll(Duration::from_secs(1))? {
            record_event(&mut received, read()?);
        }
        execute!(stdout, DisableBracketedPaste)?;
        disable_raw_mode()?;
    }

    #[cfg(windows)]
    let observation = json!({
        "busy_input_mode": format!("{:#06x}", busy.0),
        "queued": busy.1,
        "received": received,
        "final_input_mode": format!("{:#06x}", input_state()?.0),
    });
    #[cfg(unix)]
    let observation = json!({ "received": received });
    std::fs::write(report, serde_json::to_vec(&observation)?)?;
    Ok(())
}

/// Append `event`, joining consecutive key presses into one text.
fn record_event(received: &mut Vec<Value>, event: Event) {
    let key = match event {
        Event::Paste(text) => {
            received.push(json!({ "paste": text }));
            return;
        }
        Event::Key(key) if key.kind != KeyEventKind::Release => key,
        _ => return,
    };
    let text = match key.code {
        KeyCode::Char('j') if key.modifiers == KeyModifiers::CONTROL => "\n".to_owned(),
        KeyCode::Char(character) => character.to_string(),
        KeyCode::Enter => "\r".to_owned(),
        code => format!("<{code:?}>"),
    };
    if let Some(Value::String(keys)) = received.last_mut().and_then(|last| last.get_mut("keys")) {
        keys.push_str(&text);
    } else {
        received.push(json!({ "keys": text }));
    }
}

fn pastes(observation: &Value) -> Vec<String> {
    observation["received"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|event| event["paste"].as_str())
        .map(|text| text.replace('\r', "\n"))
        .collect()
}

/// The Unix line discipline queues the markers as they are, so the terminal's
/// mode does not matter there. VT input is a Windows setting.
#[cfg(unix)]
#[test]
fn markers_queued_between_reads_make_a_paste_event() -> Result<()> {
    for bracketed_paste in [false, true] {
        let observation = observe(
            &format!("crossterm-paste-{bracketed_paste}"),
            false,
            bracketed_paste,
            false,
            &editor_input(SOURCE),
        )?;
        ensure!(pastes(&observation) == [SOURCE], "{observation}");
    }
    Ok(())
}

/// VT input decides whether the console queues the markers. The terminal's
/// paste mode only controls whether the terminal adds markers to a paste of
/// its own, which vscode-R does not use.
#[cfg(windows)]
#[test]
fn markers_queued_between_reads_need_vt_input() -> Result<()> {
    let mut mismatches = Vec::new();
    for vt_input in [false, true] {
        for bracketed_paste in [false, true] {
            let case = format!("crossterm-vt-{vt_input}-paste-{bracketed_paste}");
            let observation = observe(
                &case,
                vt_input,
                bracketed_paste,
                false,
                &editor_input(SOURCE),
            )?;
            let expected: &[&str] = if vt_input { &[SOURCE] } else { &[] };
            if pastes(&observation) != expected {
                mismatches.push(format!("{case}: {observation}"));
            }
        }
    }
    ensure!(mismatches.is_empty(), "{mismatches:#?}");
    Ok(())
}

/// The same combinations in arf, where only the modes during the evaluation
/// differ from ordinary use.
#[cfg(windows)]
#[test]
fn code_sent_during_evaluation_needs_vt_input() -> Result<()> {
    let mut mismatches = Vec::new();
    for auto_match in [false, true] {
        for vt_input in [false, true] {
            for bracketed_paste in [false, true] {
                let case = format!("arf-vt-{vt_input}-paste-{bracketed_paste}-match-{auto_match}");
                let modes = PasteModes {
                    vt_input,
                    bracketed_paste,
                };
                send_source(
                    &case,
                    auto_match,
                    Receiver::EvaluationWith(modes),
                    |outcome| {
                        publish(&case, &json!(format!("{outcome:?}")))?;
                        if (outcome == Outcome::one_paste()) != vt_input {
                            mismatches.push(format!("{case}: {outcome:?}"));
                        }
                        Ok(())
                    },
                )?;
            }
        }
    }
    ensure!(mismatches.is_empty(), "{mismatches:#?}");
    Ok(())
}

/// A cost of leaving VT input on: programs which read lines from the console
/// get escape sequences instead of line editing.
#[cfg(windows)]
#[test]
fn line_reads_lose_cursor_keys_with_vt_input() -> Result<()> {
    let line = |vt_input: bool| -> Result<String> {
        let observation = observe(
            &format!("line-read-vt-{vt_input}"),
            vt_input,
            false,
            true,
            "ab\x1b[Dc\r",
        )?;
        let line = observation["received"][0]["line"]
            .as_str()
            .context("missing line")?;
        Ok(line.trim_end().to_owned())
    };
    let without = line(false)?;
    let with = line(true)?;
    ensure!(
        without == "acb" && with != "acb",
        "without VT input: {without:?}, with VT input: {with:?}"
    );
    Ok(())
}

/// Ctrl+C must still interrupt R while VT input stays on.
#[cfg(windows)]
#[test]
fn ctrl_c_interrupts_evaluation_with_vt_input() -> Result<()> {
    run_case("interrupt-vt-input", &["--no-auto-match"], |terminal| {
        terminal.enter(r#"cat('BUSY\n'); Sys.sleep(30); cat('NOT_INTERRUPTED\n')"#)?;
        terminal.wait_for("evaluation is busy", |state, _| {
            state.text.lines().any(|line| line.trim_end() == "BUSY")
        })?;
        set_paste_modes(
            terminal.pid().context("missing arf PID")?,
            PasteModes {
                vt_input: true,
                bracketed_paste: false,
            },
        )?;
        terminal.key("Ctrl+C")?;
        terminal.wait_for("prompt after interrupt", |state, line| {
            matches!(line.trim_end(), PROMPT | ERROR_PROMPT)
                && !state
                    .text
                    .lines()
                    .any(|line| line.trim_end() == "NOT_INTERRUPTED")
        })?;
        terminal.submit("42", "[1] 42", PROMPT)
    })
}
