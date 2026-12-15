//! Command-line compatibility checks that hold independently of the parser.
//!
//! These run the real binary and only assert the observable contract: which
//! command lines are accepted, which are rejected with the usage-error exit
//! code, and which value or option the rejection names. Message wording,
//! placeholders, and ordering are intentionally left unpinned.

use super::*;

/// A command line that must fail to parse.
struct Rejection {
    args: &'static [&'static str],
    env: &'static [(&'static str, &'static str)],
    /// A fragment that identifies the offending option or value.
    mentions: &'static str,
}

fn assert_rejected(rejection: &Rejection) {
    let output = sanitized_arf_command()
        .envs(rejection.env.iter().copied())
        .args(rejection.args)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|error| panic!("failed to run arf {:?}: {error}", rejection.args));
    assert_rejected_output(&output, rejection.args, rejection.mentions);
}

fn assert_rejected_output(output: &Output, args: &[impl std::fmt::Debug], mentions: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(2),
        "{args:?} should be a usage error: {stderr}"
    );
    assert!(
        stderr.contains(mentions),
        "{args:?} should mention {mentions:?}: {stderr}"
    );
    assert!(
        output.stdout.is_empty(),
        "{args:?} should print nothing on stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn test_unknown_options_are_rejected() {
    for rejection in [
        Rejection {
            args: &["--bogus", "-e", "1"],
            env: &[],
            mentions: "--bogus",
        },
        Rejection {
            args: &["headless", "--bogus"],
            env: &[],
            mentions: "--bogus",
        },
        Rejection {
            args: &["history", "schema", "--bogus"],
            env: &[],
            mentions: "--bogus",
        },
        Rejection {
            args: &["r", "resolve", "--bogus"],
            env: &[],
            mentions: "--bogus",
        },
        Rejection {
            args: &["ipc", "list", "--bogus"],
            env: &[],
            mentions: "--bogus",
        },
        Rejection {
            args: &["no-such-command"],
            env: &[],
            mentions: "no-such-command",
        },
    ] {
        assert_rejected(&rejection);
    }
}

#[test]
fn test_repeated_single_value_options_are_rejected() {
    for rejection in [
        Rejection {
            args: &["-e", "1", "-e", "2"],
            env: &[],
            mentions: "--eval",
        },
        Rejection {
            args: &["--ipc-bind", "a", "--ipc-bind", "b", "--with-ipc"],
            env: &[],
            mentions: "--ipc-bind",
        },
        Rejection {
            args: &["headless", "--config", "a", "--config", "b"],
            env: &[],
            mentions: "--config",
        },
        Rejection {
            args: &["ipc", "eval", "--pid", "1", "--pid", "2", "1"],
            env: &[],
            mentions: "--pid",
        },
    ] {
        assert_rejected(&rejection);
    }
}

#[test]
fn test_conflicting_options_are_rejected() {
    for rejection in [
        Rejection {
            args: &["-e", "1", "-f", "x.R"],
            env: &[],
            mentions: "--file",
        },
        Rejection {
            args: &["--r-home", "/r", "--with-r-version", "4", "-e", "1"],
            env: &[],
            mentions: "--with-r-version",
        },
        Rejection {
            args: &["headless", "--r-home", "/r", "--r-provider", "pixi"],
            env: &[],
            mentions: "--r-provider",
        },
        Rejection {
            args: &[
                "r",
                "resolve",
                "--with-r-version",
                "4",
                "--r-provider",
                "pixi",
            ],
            env: &[],
            mentions: "--r-provider",
        },
        Rejection {
            args: &["--save", "--no-save", "-e", "1"],
            env: &[],
            mentions: "--no-save",
        },
        Rejection {
            args: &["--restore-data", "--no-restore", "-e", "1"],
            env: &[],
            mentions: "--no-restore",
        },
        Rejection {
            args: &["ipc", "r-help", "show", "mean", "--help-key", "k"],
            env: &[],
            mentions: "--package",
        },
    ] {
        assert_rejected(&rejection);
    }
}

#[test]
fn test_invalid_option_values_are_rejected() {
    for rejection in [
        Rejection {
            args: &["--r-provider", "nope", "-e", "1"],
            env: &[],
            mentions: "nope",
        },
        Rejection {
            args: &["--reprex", "nope", "-e", "1"],
            env: &[],
            mentions: "nope",
        },
        Rejection {
            args: &["--max-connections", "many", "-e", "1"],
            env: &[],
            mentions: "many",
        },
        Rejection {
            args: &["completions", "nu"],
            env: &[],
            mentions: "nu",
        },
        Rejection {
            args: &["history", "import", "--from", "nope"],
            env: &[],
            mentions: "nope",
        },
        Rejection {
            args: &["ipc", "call", "h", "--queue-timeout", "0"],
            env: &[],
            mentions: "--queue-timeout",
        },
        Rejection {
            args: &["ipc", "eval", "--execution-timeout", "300001", "1"],
            env: &[],
            mentions: "--execution-timeout",
        },
        Rejection {
            args: &["ipc", "history", "--limit", "0"],
            env: &[],
            mentions: "--limit",
        },
        Rejection {
            args: &["ipc", "r-help", "search", "--limit", "201"],
            env: &[],
            mentions: "--limit",
        },
        Rejection {
            args: &["ipc", "interrupt", "--execution-id", "-1"],
            env: &[],
            mentions: "--execution-id",
        },
    ] {
        assert_rejected(&rejection);
    }
}

#[test]
fn test_empty_history_directory_is_rejected() {
    for rejection in [
        Rejection {
            args: &["--history-dir", "", "history", "schema"],
            env: &[],
            mentions: "--history-dir",
        },
        Rejection {
            args: &["headless", "--history-dir", ""],
            env: &[],
            mentions: "--history-dir",
        },
        Rejection {
            args: &["history", "schema"],
            env: &[("ARF_HISTORY_DIR", "")],
            mentions: "--history-dir",
        },
    ] {
        assert_rejected(&rejection);
    }
}

#[cfg(unix)]
#[test]
fn test_non_utf8_text_values_are_rejected() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let args = [OsStr::new("-e"), OsStr::from_bytes(b"1\xff")];
    let output = sanitized_arf_command()
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("failed to run arf");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(output.stdout.is_empty());
}

#[cfg(unix)]
#[test]
fn test_config_check_keeps_non_utf8_config_path() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = tempfile::TempDir::new().expect("failed to create directory");
    let path = dir.path().join(OsStr::from_bytes(b"missing-\xff.toml"));
    let output = sanitized_arf_command()
        .args([
            OsStr::new("config"),
            OsStr::new("check"),
            OsStr::new("--config"),
        ])
        .arg(&path)
        .output()
        .expect("failed to run arf config check");
    let stderr = String::from_utf8_lossy(&output.stderr);

    // The path reaches the loader, which reports it as missing; it is not
    // refused while parsing.
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("missing-"), "{stderr}");
}

#[test]
fn test_completions_accepts_every_supported_shell() {
    for shell in ["bash", "elvish", "fish", "powershell", "zsh"] {
        let output = sanitized_arf_command()
            .args(["completions", shell])
            .output()
            .unwrap_or_else(|error| panic!("failed to run arf completions {shell}: {error}"));
        assert!(
            output.status.success(),
            "arf completions {shell} should succeed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("arf"),
            "{shell} script should register arf: {stdout}"
        );
    }
}

#[test]
fn test_help_requests_succeed() {
    for args in [
        &["-h"][..],
        &["--help"],
        &["help"],
        &["help", "headless"],
        &["headless", "--help"],
        &["ipc", "help"],
        &["ipc", "r-help", "show", "--help"],
        &["history", "import", "-h"],
    ] {
        let output = sanitized_arf_command()
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("failed to run arf {args:?}: {error}"));
        assert!(
            output.status.success(),
            "arf {args:?} should succeed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("Usage:"),
            "arf {args:?} should print a help page"
        );
    }
}

#[test]
fn test_short_help_hides_options_that_long_help_shows() {
    let run = |flag: &str| {
        let output = sanitized_arf_command()
            .arg(flag)
            .output()
            .expect("failed to run arf");
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let short = run("-h");
    let long = run("--help");

    for visible in ["--eval", "--vanilla", "--with-ipc"] {
        assert!(short.contains(visible), "-h should show {visible}: {short}");
        assert!(
            long.contains(visible),
            "--help should show {visible}: {long}"
        );
    }
    for long_only in ["--no-environ", "--history-dir", "--quiet"] {
        assert!(!short.contains(long_only), "-h should hide {long_only}");
        assert!(long.contains(long_only), "--help should show {long_only}");
    }
    for hidden in ["--slave", "--no-r-auto-discovery", "--max-ppsize", "--args"] {
        assert!(!long.contains(hidden), "--help should hide {hidden}");
    }
}

/// Every R-compatible flag, including hidden no-ops and aliases, is accepted
/// on the console command line.
#[test]
fn test_r_compatible_flags_are_accepted() {
    let output = sanitized_arf_command()
        .args([
            "--silent",
            "--no-echo",
            "--interactive",
            "--slave",
            "--verbose",
            "--encoding",
            "UTF-8",
            "-d",
            "gdb",
            "--debugger-args",
            "x",
            "-g",
            "X11",
            "--arch",
            "x86_64",
            "--args",
            "--no-readline",
            "--no-restore-history",
            "--max-connections",
            "128",
            "--max-ppsize",
            "10000",
            "--min-nsize",
            "1M",
            "--min-vsize",
            "4M",
            "--no-environ",
            "--no-site-file",
            "--no-init-file",
            "--no-save",
            "--no-restore",
            "--no-restore-data",
            "--no-banner",
            "-e",
            r#"cat("compat-ok\n")"#,
        ])
        .output()
        .expect("failed to run arf");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("compat-ok"),
        "{stderr}"
    );
}

#[test]
fn test_short_quiet_and_vanilla_are_accepted() {
    let output = sanitized_arf_command()
        .args(["-q", "--vanilla", "--file=-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            child
                .stdin
                .take()
                .expect("stdin is piped")
                .write_all(br#"cat("stdin-ok\n")"#)?;
            child.wait_with_output()
        })
        .expect("failed to run arf");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("stdin-ok"),
        "{stderr}"
    );
}
