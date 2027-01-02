//! Code sent by an editor while R is still evaluating the previous command.
//!
//! vscode-R wraps a selection in bracketed paste markers, and VS Code sends
//! its line breaks, and the Enter which runs it, as CR. The markers must
//! survive until the line editor reads again, whether or not it was reading
//! when they arrived. Otherwise each pasted line is replayed as typed input,
//! which auto-match edits and which can be submitted line by line.

#[cfg(windows)]
use super::console_probe::ConsoleProbe;
use super::support::{POLL_INTERVAL, PROMPT, Terminal, WAIT, run_case_with};
use crate::common::{read_history_rows, wait_for_history_rows};
#[cfg(windows)]
use anyhow::Context;
use anyhow::{Result, ensure};

pub const RELEASE_ENV: &str = "ARF_TUI_RELEASE_FILE";
/// R code which stays busy until the release file exists.
pub const BUSY_CODE: &str =
    r#"cat('BUSY\n'); while (!file.exists(Sys.getenv('ARF_TUI_RELEASE_FILE'))) Sys.sleep(0.01)"#;
const SOURCE: &str = r#"x <- c(
  1,
  2,
  3
)
cat('SENT', sum(x), length(x), '\n')"#;

/// What the user gets from `SOURCE`: the value it computes, and the history
/// entries it leaves. Typed input can compute the right value too, but leaves
/// one entry for each expression instead of one for the whole paste.
#[derive(Debug, PartialEq)]
struct Outcome {
    printed: Vec<String>,
    history: Vec<String>,
}

pub fn editor_input(source: &str) -> String {
    format!("\x1b[200~{}\x1b[201~\r", source.replace('\n', "\r"))
}

/// Run `code`, which starts with `BUSY_CODE`, and write `input` while R is busy.
///
/// Returns once the terminal has queued all of the input for the next read, so
/// that releasing R cannot overtake it.
#[cfg(windows)]
pub fn queue_during_evaluation(terminal: &Terminal, code: &str, input: &str) -> Result<()> {
    let pid = terminal.pid().context("missing arf PID")?;
    let probe = ConsoleProbe::watch_for_enters(pid, input.matches('\r').count())?;
    start_evaluation(terminal, code)?;
    terminal.write(input)?;
    eprintln!("queued during evaluation: {:?}", probe.queued_input()?);
    Ok(())
}

/// The cooked terminal echoes input as it queues it.
#[cfg(unix)]
pub fn queue_during_evaluation(terminal: &Terminal, code: &str, input: &str) -> Result<()> {
    start_evaluation(terminal, code)?;
    terminal.write(input)?;
    terminal.wait_for("echo of the queued input", |state, _| {
        state.text.contains("^[[201~")
    })
}

fn start_evaluation(terminal: &Terminal, code: &str) -> Result<()> {
    terminal.enter(code)?;
    terminal.wait_for("evaluation is busy", |state, _| {
        state.text.lines().any(|line| line.trim_end() == "BUSY")
    })
}

/// Send `SOURCE` to a new session, at its prompt or while it is `busy`, and
/// pass what the user gets to `check`.
fn send_source(
    name: &str,
    auto_match: bool,
    busy: bool,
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
            if busy {
                queue_during_evaluation(terminal, BUSY_CODE, &input)?;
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

fn assert_runs_as_one_paste(name: &str, auto_match: bool, busy: bool) -> Result<()> {
    send_source(name, auto_match, busy, |outcome| {
        let expected = Outcome {
            printed: vec!["SENT 6 3".to_owned()],
            history: vec![SOURCE.to_owned()],
        };
        ensure!(
            outcome == expected,
            "expected {expected:?}, got {outcome:?}"
        );
        Ok(())
    })
}

#[test]
fn code_sent_at_the_prompt_runs_as_one_paste() -> Result<()> {
    assert_runs_as_one_paste("idle-paste", false, false)
}

#[test]
fn code_sent_at_the_prompt_runs_as_one_paste_with_auto_match() -> Result<()> {
    assert_runs_as_one_paste("idle-paste-auto-match", true, false)
}

#[test]
fn code_sent_during_evaluation_runs_as_one_paste() -> Result<()> {
    assert_runs_as_one_paste("busy-paste", false, true)
}

#[test]
fn code_sent_during_evaluation_runs_as_one_paste_with_auto_match() -> Result<()> {
    assert_runs_as_one_paste("busy-paste-auto-match", true, true)
}

/// The markers must not reach a prompt which the evaluation itself shows.
#[test]
fn paste_sent_during_evaluation_answers_readline() -> Result<()> {
    let release_dir = tempfile::tempdir()?;
    let release_path = release_dir.path().join("release");
    run_case_with(
        Terminal::builder("busy-paste-readline")
            .env(RELEASE_ENV, release_path.to_string_lossy().into_owned()),
        |terminal| {
            terminal.wait_for_first_prompt()?;
            queue_during_evaluation(
                terminal,
                &format!(
                    r#"{BUSY_CODE}; answer <- readline('ask> '); cat('ANSWER', nchar(answer), answer, '\n')"#
                ),
                &editor_input("pasted (answer)"),
            )?;
            std::fs::write(&release_path, "release")?;
            terminal.wait_for("answer and prompt", |state, line| {
                line.trim_end() == PROMPT
                    && state
                        .text
                        .lines()
                        .any(|line| line.trim_end() == "ANSWER 15 pasted (answer)")
            })?;
            terminal.quit()
        },
    )
}
