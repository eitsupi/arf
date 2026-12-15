use super::support::{PROMPT, run_case};
use anyhow::Result;

#[test]
fn history_browser_reopens_after_writing_more_history() -> Result<()> {
    run_case(
        "history-browser",
        &["--no-auto-match", "--no-completion"],
        |terminal| {
            terminal.submit("1 + 1", "[1] 2", PROMPT)?;
            terminal.submit("print('hello')", r#"[1] "hello""#, PROMPT)?;
            terminal.enter(":history browse")?;
            terminal.wait_for("first history browser", |state, _| {
                state.text.contains("q exit") && state.text.contains("print('hello')")
            })?;
            terminal.key("q")?;
            terminal.wait_for_prompt(None, PROMPT)?;
            terminal.submit("42", "[1] 42", PROMPT)?;
            terminal.enter(":history browse")?;
            terminal.wait_for("reopened history browser", |state, _| {
                state.text.contains("q exit") && state.text.contains("42")
            })?;
            terminal.key("q")?;
            terminal.wait_for_prompt(None, PROMPT)?;
            terminal.submit("99", "[1] 99", PROMPT)
        },
    )
}

#[test]
fn history_menu_selection_replaces_existing_buffer() -> Result<()> {
    let command = "history_menu_replace_value <- 999";
    run_case(
        "history-menu-replace",
        &["--no-auto-match", "--no-completion"],
        |terminal| {
            terminal.submit_quiet(command, PROMPT)?;
            terminal.write("history_menu")?;
            terminal.wait_for("partial history input", |_, line| {
                line.trim_end().starts_with("ARF> history_menu")
            })?;
            terminal.write("\x12")?;
            terminal.wait_for("history item is visible", |state, _| {
                state.text.contains("Page 1:") && state.text.contains(command)
            })?;
            terminal.key("Enter")?;
            terminal.wait_for("history item replaces buffer", |_, line| {
                line.trim_end() == format!("ARF> {command}")
            })?;
            terminal.key("Enter")?;
            terminal.wait_for_prompt(None, PROMPT)?;
            terminal.submit("history_menu_replace_value", "[1] 999", PROMPT)
        },
    )
}

#[test]
fn history_menu_selection_replaces_auto_matched_quote_pair() -> Result<()> {
    run_case(
        "history-menu-quote-pair",
        &["--no-completion"],
        |terminal| {
            // Include a counter in the history item so the replay has a
            // result that cannot be confused with the initial evaluation.
            let command = r#"history_q <- get0("history_q", ifnotfound = 0) + 1; nchar("``") + history_q - 1"#;
            terminal.submit(command, "[1] 2", PROMPT)?;
            terminal.write("`")?;
            terminal.wait_for("auto-matched quote pair", |_, line| line.contains("``"))?;
            terminal.write("\x12")?;
            terminal.wait_for("quote history item is visible", |state, _| {
                state.text.contains("Page 1:") && state.text.contains(command)
            })?;
            terminal.key("Enter")?;
            terminal.wait_for("quote history item replaces buffer", |_, line| {
                line.trim_end() == format!("ARF> {command}")
            })?;
            terminal.key("Enter")?;
            terminal.wait_for_prompt(Some("[1] 3"), PROMPT)?;
            Ok(())
        },
    )
}

#[test]
fn history_menu_selection_replaces_auto_matched_paren_pair() -> Result<()> {
    run_case(
        "history-menu-paren-pair",
        &["--no-completion"],
        |terminal| {
            let command = r#"history_p <- get0("history_p", ifnotfound = 0) + 1; length(c()) + history_p - 1"#;
            terminal.submit(command, "[1] 0", PROMPT)?;
            terminal.write("c(")?;
            terminal.wait_for("auto-matched paren pair", |_, line| line.contains("c()"))?;
            terminal.write("\x12")?;
            terminal.wait_for("paren history item is visible", |state, _| {
                state.text.contains("Page 1:") && state.text.contains(command)
            })?;
            terminal.key("Enter")?;
            terminal.wait_for("paren history item replaces buffer", |_, line| {
                line.trim_end() == format!("ARF> {command}")
            })?;
            terminal.key("Enter")?;
            terminal.wait_for_prompt(Some("[1] 1"), PROMPT)?;
            Ok(())
        },
    )
}

#[test]
fn history_search_preserves_auto_matched_paren_pair() -> Result<()> {
    run_case(
        "history-menu-search-paren-pair",
        &["--no-completion"],
        |terminal| {
            let command = r#"history_s <- get0("history_s", ifnotfound = 0) + 1; length(c()) + history_s - 1"#;
            terminal.submit(command, "[1] 0", PROMPT)?;
            terminal.write("\x12")?;
            terminal.wait_for("history menu opens", |state, _| {
                state.text.contains("Page 1:")
            })?;
            terminal.write("c(")?;
            terminal.wait_for("auto-matched paren in history search", |_, line| {
                line.contains("c()")
            })?;
            terminal.key("Enter")?;
            terminal.wait_for("search result replaces buffer", |_, line| {
                line.trim_end() == format!("ARF> {command}")
            })?;
            terminal.key("Enter")?;
            terminal.wait_for_prompt(Some("[1] 1"), PROMPT)?;
            Ok(())
        },
    )
}

#[test]
fn history_recall_keeps_quote_pair_backspace_state_in_sync() -> Result<()> {
    run_case(
        "history-recall-quote-pair-backspace",
        &["--no-completion"],
        |terminal| {
            terminal.write(r#"""#)?;
            terminal.wait_for("empty auto-matched quote pair", |_, line| {
                line.trim_end() == r#"ARF> """#
            })?;
            terminal.key("Enter")?;
            terminal.wait_for_prompt(Some(r#"[1] """#), PROMPT)?;
            terminal.submit("1", "[1] 1", PROMPT)?;

            terminal.key("Up")?;
            terminal.key("Up")?;
            terminal.wait_for("recalled empty quote pair", |_, line| {
                line.trim_end() == r#"ARF> """#
            })?;
            terminal.key("Down")?;
            terminal.key("Up")?;
            terminal.wait_for("quote pair survives history navigation", |_, line| {
                line.trim_end() == r#"ARF> """#
            })?;
            terminal.key("Left")?;
            terminal.key("Backspace")?;
            terminal.wait_for("recalled quote pair is deleted", |_, line| {
                line.trim_end() == PROMPT
            })?;
            terminal.submit("1+1", "[1] 2", PROMPT)
        },
    )
}

#[test]
fn history_recall_keeps_bracket_pair_backspace_state_in_sync() -> Result<()> {
    run_case(
        "history-recall-bracket-pair-backspace",
        &["--no-completion"],
        |terminal| {
            terminal.write("{")?;
            terminal.wait_for("empty auto-matched bracket pair", |_, line| {
                line.trim_end() == "ARF> {}"
            })?;
            terminal.key("Enter")?;
            terminal.wait_for_prompt(Some("NULL"), PROMPT)?;
            terminal.submit("1", "[1] 1", PROMPT)?;

            terminal.key("Up")?;
            terminal.key("Up")?;
            terminal.wait_for("recalled empty bracket pair", |_, line| {
                line.trim_end() == "ARF> {}"
            })?;
            terminal.key("Down")?;
            terminal.key("Up")?;
            terminal.wait_for("bracket pair survives history navigation", |_, line| {
                line.trim_end() == "ARF> {}"
            })?;
            terminal.key("Left")?;
            terminal.key("Backspace")?;
            terminal.wait_for("recalled bracket pair is deleted", |_, line| {
                line.trim_end() == PROMPT
            })?;
            terminal.submit("1+1", "[1] 2", PROMPT)
        },
    )
}

#[test]
fn history_hint_before_auto_matched_closers_accepts_without_duplicates() -> Result<()> {
    run_case(
        "history-hint-before-closers",
        &["--no-completion"],
        |terminal| {
            let command = r#"hint_v <- get0("hint_v", ifnotfound = 0) + sum(c(1, 2), 3); hint_v"#;
            terminal.submit(command, r#"[1] 6"#, PROMPT)?;
            terminal.write(r#"hint_v <- get0("hint_v", ifnotfound = 0) + sum(c(1"#)?;
            terminal.wait_for("hint shown before the auto-matched closers", |_, line| {
                line.trim_end() == format!("ARF> {command}")
            })?;
            terminal.key("Right")?;
            terminal.key("Enter")?;
            terminal.wait_for_prompt(Some(r#"[1] 12"#), PROMPT)?;
            Ok(())
        },
    )
}

#[test]
fn keys_after_accepting_a_hint_before_closers_in_the_same_batch() -> Result<()> {
    run_case(
        "history-hint-before-closers-same-batch",
        &["--no-completion"],
        |terminal| {
            let command =
                r#"hint_b <- get0("hint_b", ifnotfound = 0) + sum(c(10, 20), 30); hint_b + 00"#;
            terminal.submit(command, r#"[1] 60"#, PROMPT)?;
            terminal.write(r#"hint_b <- get0("hint_b", ifnotfound = 0) + sum(c(10"#)?;
            terminal.wait_for("hint shown before the auto-matched closers", |_, line| {
                line.trim_end() == format!("{PROMPT} {command}")
            })?;
            // Accept the whole hint with Ctrl+E, then move back one word and
            // type, all in one input batch: the word move must start from the
            // accepted text, not from the buffer before the hint.
            terminal.keys(&["Ctrl+e", "Ctrl+Left", "9"])?;
            terminal.wait_for("digit typed before the last number", |_, line| {
                line.trim_end().ends_with(r#"hint_b + 900"#)
            })?;
            terminal.key("Enter")?;
            terminal.wait_for_prompt(Some(r#"[1] 1020"#), PROMPT)?;
            Ok(())
        },
    )
}

#[test]
fn word_by_word_hint_acceptance_keeps_nested_closers_once() -> Result<()> {
    run_case(
        "history-hint-word-acceptance",
        &["--no-completion"],
        |terminal| {
            let command =
                r#"hint_w <- get0("hint_w", ifnotfound = 0) + 1; paste(c("x)", "y"), hint_w)"#;
            let prefix = r#"hint_w <- get0("hint_w", ifnotfound = 0) + 1; paste(c("#;
            terminal.submit(command, r#"[1] "x) 1" "y 1""#, PROMPT)?;
            terminal.write(prefix)?;
            terminal.wait_for("hint shown before the auto-matched closers", |_, line| {
                line.trim_end() == format!("{PROMPT} {command}")
            })?;
            // Each step accepts one token of the hint and leaves the cursor
            // after it, with the hint still standing in for the closers.
            let column = |accepted: &str| PROMPT.len() + 1 + prefix.len() + accepted.len();
            for (key, accepted) in [
                ("Ctrl+Right", r#""x)""#),
                ("Alt+f", r#""x)","#),
                ("Ctrl+Right", r#""x)", "y""#),
                ("Alt+f", r#""x)", "y")"#),
            ] {
                terminal.key(key)?;
                terminal.wait_for(&format!("{key} accepts up to {accepted}"), |state, line| {
                    line.trim_end() == format!("{PROMPT} {command}")
                        && usize::from(state.cursor.x) == column(accepted)
                })?;
            }
            // Submitting now runs the accepted tokens with a single closer
            // left after the cursor.
            terminal.key("Enter")?;
            terminal.wait_for_prompt(Some(r#"[1] "x)" "y""#), PROMPT)
        },
    )
}
