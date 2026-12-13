use super::support::{DEFAULT_CONFIG, PROMPT, Terminal, run_case_with};
use anyhow::Result;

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
