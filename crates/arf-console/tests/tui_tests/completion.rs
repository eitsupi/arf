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
