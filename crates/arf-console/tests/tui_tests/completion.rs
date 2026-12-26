use super::support::{DEFAULT_CONFIG, PROMPT, Terminal, run_case_with};
use anyhow::Result;

#[test]
fn fuzzy_namespace_completion_adds_parentheses_to_quoted_operators() -> Result<()> {
    let builder = Terminal::builder("fuzzy-namespace-quoted-operator")
        .config(format!(
            "{DEFAULT_CONFIG}[experimental.r_completion]\nfuzzy = true\n"
        ))
        .args(["--no-banner", "--no-auto-match"]);
    run_case_with(builder, |terminal| {
        terminal.wait_for_first_prompt()?;
        terminal.write("quote(base::")?;
        terminal.key("Tab")?;
        terminal.wait_for("quoted operator is offered as a function", |state, _| {
            state
                .text
                .lines()
                .any(|line| line.contains("base::`!`()") && line.ends_with("function"))
        })?;
        terminal.key("Enter")?;
        terminal.wait_for("quoted operator is accepted", |_, line| {
            line.trim_end().ends_with("quote(base::`!`()")
        })?;
        terminal.key("End")?;
        terminal.submit(")", "base::`!`()", PROMPT)?;
        terminal.quit()
    })
}

/// Fuzzy `pkg::` completion must offer lazy-loaded datasets, which
/// `getNamespaceExports()` does not list, without adding parentheses.
#[test]
fn fuzzy_namespace_completion_offers_lazy_data() -> Result<()> {
    let builder = Terminal::builder("fuzzy-namespace-lazy-data")
        .config(format!(
            "{DEFAULT_CONFIG}[experimental.r_completion]\nfuzzy = true\n"
        ))
        .args(["--no-banner", "--no-auto-match"]);
    run_case_with(builder, |terminal| {
        terminal.wait_for_first_prompt()?;
        terminal.write("datasets::mtcar")?;
        terminal.key("Tab")?;
        terminal.wait_for("lazy data is offered without parentheses", |state, _| {
            state
                .text
                .lines()
                .any(|line| line.trim() == "datasets::mtcars")
        })?;
        terminal.key("Enter")?;
        terminal.wait_for("lazy data candidate is accepted", |_, line| {
            line.trim_end().ends_with(" datasets::mtcars")
        })?;
        terminal.submit(" |> nrow()", "[1] 32", PROMPT)?;
        terminal.quit()
    })
}

/// With static exports, `pkg::` completion lists names from installed
/// metadata without loading the namespace, in both the prefix and the fuzzy
/// path. Function candidates get parentheses from the stored type in the
/// installed code database, still without loading the namespace.
#[test]
fn static_exports_complete_without_loading_namespace() -> Result<()> {
    for fuzzy in [false, true] {
        let builder = Terminal::builder(format!("static-exports-fuzzy-{fuzzy}"))
            .config(format!(
                "{DEFAULT_CONFIG}[experimental.r_completion]\nfuzzy = {fuzzy}\n\
                 [experimental.r_completion.static.exports]\nmode = \"prefer-static\"\n"
            ))
            .args(["--no-banner", "--no-auto-match"]);
        run_case_with(builder, |terminal| {
            terminal.wait_for_first_prompt()?;
            terminal.write("quote(splines::interpSpl")?;
            terminal.key("Tab")?;
            terminal.wait_for("static candidate is offered", |state, _| {
                state
                    .text
                    .lines()
                    .any(|line| line.contains("splines::interpSpline()"))
            })?;
            terminal.key("Enter")?;
            terminal.wait_for("static candidate is accepted", |_, line| {
                line.trim_end().ends_with("quote(splines::interpSpline()")
            })?;
            terminal.key("End")?;
            terminal.submit(")", "splines::interpSpline()", PROMPT)?;
            terminal.submit(
                r#"cat("splines loaded:", isNamespaceLoaded("splines"), "\n")"#,
                "splines loaded: FALSE",
                PROMPT,
            )?;
            terminal.quit()
        })?;
    }
    Ok(())
}

/// Completing a name bound to an unforced promise, in an attached
/// environment, leaves the promise unforced, with and without fuzzy
/// namespace completion.
#[test]
fn completion_does_not_force_promises() -> Result<()> {
    for fuzzy in [false, true] {
        let builder = Terminal::builder(format!("unforced-promise-fuzzy-{fuzzy}"))
            .config(format!(
                "{DEFAULT_CONFIG}[experimental.r_completion]\nfuzzy = {fuzzy}\n"
            ))
            .args(["--no-banner", "--no-auto-match"]);
        run_case_with(builder, |terminal| {
            terminal.wait_for_first_prompt()?;
            terminal.submit(
                r#"arf_forced <- FALSE; arf_env <- new.env(); delayedAssign("arfprobe_value", { arf_forced <<- TRUE; function() NULL }, assign.env = arf_env); attach(arf_env, name = "arfprobe"); cat("ready\n")"#,
                "ready",
                PROMPT,
            )?;
            terminal.write("quote(arfprobe_val")?;
            terminal.key("Tab")?;
            terminal.wait_for("promise name is offered", |state, _| {
                state
                    .text
                    .lines()
                    .any(|line| line.trim() == "arfprobe_value")
            })?;
            terminal.key("Enter")?;
            terminal.wait_for("promise name is completed", |_, line| {
                line.trim_end().ends_with("quote(arfprobe_value")
            })?;
            terminal.submit(")", "arfprobe_value", PROMPT)?;
            terminal.submit(
                r#"cat("forced:", arf_forced, "\n")"#,
                "forced: FALSE",
                PROMPT,
            )?;
            terminal.quit()
        })?;
    }
    Ok(())
}

/// In vi insert mode, Esc over the completion menu closes the menu and stays in
/// insert mode, so typing can continue.
#[test]
fn vi_escape_closes_completion_menu_and_stays_in_insert_mode() -> Result<()> {
    let builder = Terminal::builder("vi-escape-completion-menu")
        .config(format!(
            r#"{DEFAULT_CONFIG}
[prompt.vi.symbol]
insert = ""
normal = ""

[editor]
mode = "vi"
"#
        ))
        .args(["--no-banner", "--no-auto-match"]);
    run_case_with(builder, |terminal| {
        terminal.wait_for_first_prompt()?;
        terminal.write("Sys.ti")?;
        terminal.key("Tab")?;
        terminal.wait_for("completion menu opens", |state, _| {
            state.text.contains("Sys.timezone")
        })?;
        terminal.key("Escape")?;
        terminal.wait_for("completion menu closes", |state, line| {
            !state.text.contains("Sys.timezone") && line.contains("Sys.ti")
        })?;
        terminal.submit("me() > 0", "[1] TRUE", PROMPT)?;
        terminal.quit()
    })
}
