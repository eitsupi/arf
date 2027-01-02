//! Code sent by an editor while R is still evaluating the previous command.
//!
//! vscode-R wraps a selection in bracketed paste markers, and VS Code sends
//! its line breaks, and the Enter which runs it, as CR. The markers must
//! survive until the line editor reads again, whether or not it was reading
//! when they arrived. Otherwise each pasted line is replayed as typed input,
//! which auto-match edits and which can be submitted line by line.

use super::support::{POLL_INTERVAL, PROMPT, Terminal, WAIT, run_case_with};
use crate::common::{read_history_rows, wait_for_history_rows};
#[cfg(windows)]
use anyhow::Context;
use anyhow::{Result, ensure};

const RELEASE_ENV: &str = "ARF_TUI_RELEASE_FILE";
pub const SOURCE: &str = r#"x <- c(
  1,
  2,
  3
)
cat('SENT', sum(x), length(x), '\n')"#;

/// What the user gets from `SOURCE`: the value it computes, and the history
/// entries it leaves. Typed input can compute the right value too, but leaves
/// one entry for each expression instead of one for the whole paste.
#[derive(Debug, PartialEq)]
pub struct Outcome {
    printed: Vec<String>,
    history: Vec<String>,
}

impl Outcome {
    pub fn one_paste() -> Self {
        Self {
            printed: vec!["SENT 6 3".to_owned()],
            history: vec![SOURCE.to_owned()],
        }
    }
}

/// What arf is doing when the code arrives.
pub enum Receiver {
    Prompt,
    Evaluation,
    /// Evaluating, with the console modes changed since the last read.
    #[cfg(windows)]
    EvaluationWith(super::console_probe::PasteModes),
}

pub fn editor_input(source: &str) -> String {
    format!("\x1b[200~{}\x1b[201~\r", source.replace('\n', "\r"))
}

/// Wait until the terminal has queued all of `input` for arf's next read, so
/// that releasing R cannot overtake it.
#[cfg(windows)]
fn wait_until_queued(terminal: &Terminal, input: &str) -> Result<()> {
    let pid = terminal.pid().context("missing arf PID")?;
    let queued = super::console_probe::wait_for_queued_enters(pid, input.matches('\r').count())?;
    eprintln!("queued during evaluation: {queued:?}");
    Ok(())
}

/// The cooked terminal echoes input as it queues it.
#[cfg(unix)]
fn wait_until_queued(terminal: &Terminal, _input: &str) -> Result<()> {
    terminal.wait_for("echo of the queued input", |state, _| {
        state.text.contains("^[[201~")
    })
}

/// Send `SOURCE` to a new session, in the state given by `receiver`, and
/// pass what the user gets to `check`.
pub fn send_source(
    name: &str,
    auto_match: bool,
    receiver: Receiver,
    check: impl FnOnce(Outcome) -> Result<()>,
) -> Result<()> {
    let release_dir = tempfile::tempdir()?;
    let release_path = release_dir.path().join("release");
    let history = tempfile::tempdir()?;
    let database = history.path().join("r.db");
    let args = if auto_match {
        &[][..]
    } else {
        &["--no-auto-match"][..]
    };
    run_case_with(
        Terminal::builder(name)
            .args(args.iter().copied())
            .history_dir(history.path())
            .env(RELEASE_ENV, release_path.to_string_lossy().into_owned()),
        |terminal| {
            terminal.wait_for_first_prompt()?;
            let input = editor_input(SOURCE);
            if !matches!(receiver, Receiver::Prompt) {
                terminal.enter(&format!(
                    r#"cat('BUSY\n'); while (!file.exists(Sys.getenv('{RELEASE_ENV}'))) Sys.sleep(0.01)"#
                ))?;
                terminal.wait_for("evaluation is busy", |state, _| {
                    state.text.lines().any(|line| line.trim_end() == "BUSY")
                })?;
                #[cfg(windows)]
                if let Receiver::EvaluationWith(modes) = receiver {
                    let pid = terminal.pid().context("missing arf PID")?;
                    super::console_probe::set_paste_modes(pid, modes)?;
                }
                terminal.write(&input)?;
                wait_until_queued(terminal, &input)?;
                std::fs::write(&release_path, "release")?;
            } else {
                terminal.write(&input)?;
            }

            // Input which was split can end anywhere, so report what it did
            // instead of only that the expected screen never appeared.
            let settled = terminal.wait_for("result of the sent code", |state, line| {
                line.trim_end().ends_with(PROMPT)
                    && state.text.lines().any(|line| line.starts_with("SENT "))
            });
            if let Err(error) = settled {
                eprintln!("sent code did not finish: {error:#}");
            }
            let rows = wait_for_history_rows(
                &database,
                "sent code in history",
                WAIT,
                POLL_INTERVAL,
                |rows| rows.iter().any(|row| row.command.contains("'SENT'")),
            )
            .or_else(|_| read_history_rows(&database))?;
            check(Outcome {
                printed: terminal
                    .state()?
                    .text
                    .lines()
                    .filter(|line| line.starts_with("SENT "))
                    .map(|line| line.trim_end().to_owned())
                    .collect(),
                history: rows
                    .into_iter()
                    .map(|row| row.command)
                    .filter(|command| !command.contains(RELEASE_ENV))
                    .collect(),
            })
        },
    )
}

fn assert_runs_as_one_paste(name: &str, auto_match: bool, receiver: Receiver) -> Result<()> {
    send_source(name, auto_match, receiver, |outcome| {
        let expected = Outcome::one_paste();
        ensure!(
            outcome == expected,
            "expected {expected:?}, got {outcome:?}"
        );
        Ok(())
    })
}

#[test]
fn code_sent_at_the_prompt_runs_as_one_paste() -> Result<()> {
    assert_runs_as_one_paste("idle-paste", false, Receiver::Prompt)
}

#[test]
fn code_sent_at_the_prompt_runs_as_one_paste_with_auto_match() -> Result<()> {
    assert_runs_as_one_paste("idle-paste-auto-match", true, Receiver::Prompt)
}

#[test]
fn code_sent_during_evaluation_runs_as_one_paste() -> Result<()> {
    assert_runs_as_one_paste("busy-paste", false, Receiver::Evaluation)
}

#[test]
fn code_sent_during_evaluation_runs_as_one_paste_with_auto_match() -> Result<()> {
    assert_runs_as_one_paste("busy-paste-auto-match", true, Receiver::Evaluation)
}
