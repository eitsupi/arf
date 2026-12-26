use super::terminal::{CliSession, output_events, wait_for_cli_json};
use super::{DEFAULT_CONFIG, PROMPT, SharedResources, Terminal, run_case_with};
use anyhow::{Context, Result, ensure};
use std::fs;
use std::time::Duration;

#[test]
fn recording_concatenates_output_without_input_or_resize_events() -> Result<()> {
    let recording = r#"{"version":3}
[0,"o","日"]
[0,"i","secret"]
[0,"r","80x24"]
[0,"o","本語\r\u001b[2K"]
"#;
    ensure!(output_events(recording)? == "日本語\r\x1b[2K");
    Ok(())
}

#[test]
fn fragmented_history_recording_does_not_contain_visual_result() -> Result<()> {
    // Reduced from a Windows ConPTY artifact: the corresponding saved screen
    // state displayed `[1] 3`, but this reduced raw recording does not contain
    // that visual result as a contiguous substring.
    let recording = r#"{"version":3}
[0,"o","[1] 2\r\n"]
[0,"o","\u001b[2K\rARF> "]
[0,"o","\u001b[2K\r[1]\r\u001b[3C 3\r\nARF> "]
"#;
    let output = output_events(recording)?;
    ensure!(
        output.matches("[1] 2").count() == 1,
        "initial result missing from fragmented recording: {output:?}"
    );
    ensure!(
        output.contains("\r\x1b[3C"),
        "cursor-control boundary missing from fragmented recording: {output:?}"
    );
    ensure!(
        !output.contains("[1] 3"),
        "raw recording unexpectedly contains the visual replay result: {output:?}"
    );
    Ok(())
}

#[test]
fn malformed_recordings_fail_instead_of_dropping_output() {
    for recording in [
        "",
        r#"{}
[0,"o",123]
"#,
        r#"{}
[0,"o"]
"#,
        r#"{}
truncated"#,
    ] {
        assert!(output_events(recording).is_err(), "accepted {recording:?}");
    }
}

#[test]
fn cli_json_wait_accepts_output_that_completes_after_the_first_read() -> Result<()> {
    // An exited CLI whose PTY output reaches the screen late, in pieces.
    let mut screens = [
        "",
        "{\n  \"error\": {\n",
        "{\n  \"error\": {\n    \"code\": \"LATE\"\n  }\n",
        "{\n  \"error\": {\n    \"code\": \"LATE\"\n  }\n}\n",
    ]
    .into_iter();
    let json = wait_for_cli_json(Duration::from_secs(30), Duration::ZERO, || {
        Ok(screens
            .next()
            .context("polled past the complete object")?
            .to_owned())
    })?;
    ensure!(json["error"]["code"] == "LATE", "wrong JSON: {json}");
    ensure!(screens.next().is_none(), "accepted an incomplete screen");
    Ok(())
}

#[test]
fn cli_json_wait_times_out_with_the_last_screen_and_reason() -> Result<()> {
    for (screen, reason) in [
        ("plain failure", "lacks a structured JSON object"),
        (r#"{"error": {}"#, "incomplete or invalid"),
    ] {
        let error = wait_for_cli_json(Duration::ZERO, Duration::ZERO, || Ok(screen.to_owned()))
            .err()
            .with_context(|| format!("accepted {screen:?}"))?;
        let message = format!("{error:#}");
        ensure!(
            message.contains("timed out")
                && message.contains(&format!("{screen:?}"))
                && message.contains(reason),
            "missing diagnostics: {message}"
        );
    }
    Ok(())
}

#[test]
fn cli_waits_ignore_diagnostics_that_cannot_be_saved() -> Result<()> {
    let work = tempfile::tempdir()?;
    let artifacts = work.path().join("cli");
    // A directory in place of the file makes every write fail.
    let state_file = artifacts.join("state.json");
    fs::create_dir_all(&state_file)?;
    let cli = CliSession::new(
        "cli-diagnostics",
        &["ipc", "eval"],
        work.path(),
        work.path(),
        artifacts,
    )?;
    ensure!(cli.wait_for_exit()? == 2, "wrong exit status");
    let json = cli.wait_for_json()?;
    ensure!(
        json["error"]["code"] == "NO_CODE_PROVIDED",
        "wrong JSON: {json}"
    );

    fs::remove_dir(&state_file)?;
    cli.wait_for_json()?;
    let saved = fs::read_to_string(&state_file)?;
    ensure!(
        saved.contains("NO_CODE_PROVIDED"),
        "screen was not saved: {saved}"
    );
    Ok(())
}

#[test]
fn builder_applies_process_settings_and_shares_ipc_resources() -> Result<()> {
    let cwd = tempfile::tempdir()?;
    let history = tempfile::tempdir()?;
    let artifacts = tempfile::tempdir()?;
    let second_artifacts = tempfile::tempdir()?;
    let current_dir = std::env::current_dir()?;
    let config_file = tempfile::Builder::new()
        .prefix("arf-tui-config-")
        .tempfile_in(&current_dir)?;
    fs::write(
        config_file.path(),
        "[startup]\nshow_banner = false\n[prompt]\nformat = 'PATH> '",
    )?;
    let config_relative = config_file
        .path()
        .file_name()
        .context("temporary config has no file name")?
        .to_owned();
    let resources = SharedResources::new()?;
    let cwd_text = cwd.path().to_string_lossy().replace('\\', "/");
    let shared_sessions = resources.sessions_dir().to_path_buf();

    run_case_with(
        Terminal::builder("builder-settings")
            .config("[startup]\nshow_banner = false\n".to_owned() + DEFAULT_CONFIG)
            .env("ARF_BUILDER_ENV", "configured")
            .cwd(cwd.path())
            .cols(90)
            .rows(20)
            .history_dir(history.path())
            .artifacts(artifacts.path())
            .resources(resources.clone()),
        |terminal| {
            terminal.wait_for_first_prompt()?;
            let state = terminal.state()?;
            ensure!(
                (state.cols, state.rows) == (90, 20),
                "wrong size: {state:?}"
            );
            ensure!(terminal.pid().is_some(), "missing arf PID");
            ensure!(
                terminal.sessions_dir() == shared_sessions,
                "wrong shared IPC directory"
            );
            ensure!(
                !state.text.contains("# arf console v"),
                "custom config did not disable the banner"
            );
            terminal.submit(
                "Sys.getenv('ARF_BUILDER_ENV')",
                r#"[1] "configured""#,
                PROMPT,
            )?;
            terminal.submit(
                &format!(
                    "normalizePath(getwd(), winslash='/') == normalizePath('{cwd_text}', winslash='/')"
                ),
                "[1] TRUE",
                PROMPT,
            )?;
            terminal.quit()
        },
    )?;
    ensure!(
        fs::read_dir(artifacts.path())?.next().is_some(),
        "recording artifacts were not retained"
    );
    ensure!(
        history.path().join("r.db").is_file(),
        "custom history directory did not contain r.db"
    );

    run_case_with(
        Terminal::builder("builder-shared-resource")
            .config_path(config_relative)
            .artifacts(second_artifacts.path())
            .resources(resources),
        |terminal| {
            terminal.wait_for_prompt(None, "PATH>")?;
            ensure!(
                terminal.sessions_dir() == shared_sessions,
                "second session did not reuse shared IPC directory"
            );
            terminal.quit()
        },
    )
}
