//! R on Windows derives its home directory from the host executable path and
//! terminates the process with a message box when that path is too short.
//! arf must refuse to initialize R from such a location instead.

use super::*;
use common::{sanitized_arf_command_at, wait_for_child_exit};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Opt-in, because the test writes directly below the drive root.
const OPT_IN: &str = "ARF_TEST_SHALLOW_EXECUTABLE";

const TIMEOUT: Duration = Duration::from_secs(60);

struct Run {
    success: bool,
    stdout: String,
    stderr: String,
}

fn run(dir: &Path, mut command: Command) -> Run {
    let stdout_path = dir.join("stdout.txt");
    let stderr_path = dir.join("stderr.txt");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(File::create(&stdout_path).unwrap())
        .stderr(File::create(&stderr_path).unwrap())
        .spawn()
        .expect("failed to start the copied arf");
    let exited = wait_for_child_exit(&mut child, TIMEOUT, Duration::from_millis(100)).unwrap();
    let stdout = fs::read_to_string(&stdout_path).unwrap();
    let stderr = fs::read_to_string(&stderr_path).unwrap();
    // A message box from R would leave the process waiting for input.
    assert!(
        exited,
        "arf did not exit within {TIMEOUT:?}\nstdout: {stdout}\nstderr: {stderr}"
    );
    Run {
        success: child.wait().unwrap().success(),
        stdout,
        stderr,
    }
}

/// A copy of arf one directory below the root of the temporary directory's
/// drive, e.g. `C:\.tmpXXXX\arf.exe`.
fn shallow_copy() -> Option<(tempfile::TempDir, PathBuf)> {
    if std::env::var_os(OPT_IN).is_none() {
        eprintln!("skipping: set {OPT_IN} to run this test");
        return None;
    }
    let root = std::env::temp_dir()
        .ancestors()
        .last()
        .expect("temporary directory has a root")
        .to_path_buf();
    let dir = tempfile::Builder::new()
        .prefix("arf-shallow-")
        .tempdir_in(&root)
        .expect("failed to create a directory below the drive root");
    let exe = dir.path().join("arf.exe");
    assert_eq!(
        exe.to_str().unwrap().matches('\\').count(),
        2,
        "expected a path one directory below a drive root: {}",
        exe.display()
    );
    fs::copy(env!("CARGO_BIN_EXE_arf"), &exe).expect("failed to copy arf");
    Some((dir, exe))
}

#[test]
#[cfg(target_arch = "x86_64")]
fn test_shallow_executable_fails_before_initializing_r() {
    let Some((dir, exe)) = shallow_copy() else {
        return;
    };
    let script = dir.path().join("script.R");
    fs::write(&script, "1 + 1\n").unwrap();

    let cases: [(&str, &[&std::ffi::OsStr]); 4] = [
        ("interactive", &["--vanilla".as_ref()]),
        (
            "eval",
            &["--vanilla".as_ref(), "-e".as_ref(), "1 + 1".as_ref()],
        ),
        (
            "script",
            &["--vanilla".as_ref(), "-f".as_ref(), script.as_os_str()],
        ),
        ("headless", &["headless".as_ref(), "--vanilla".as_ref()]),
    ];
    for (mode, args) in cases {
        let mut command = sanitized_arf_command_at(&exe);
        command.args(args).arg("--no-history");
        let output = run(dir.path(), command);
        assert!(
            !output.success,
            "{mode}: arf should fail\nstdout: {}\nstderr: {}",
            output.stdout, output.stderr
        );
        for expected in [
            exe.to_str().unwrap(),
            "too shallow for R on Windows",
            "deeper directory",
        ] {
            assert!(
                output.stderr.contains(expected),
                "{mode}: stderr should mention {expected:?}\nstderr: {}",
                output.stderr
            );
        }
        assert!(
            !output.stderr.contains("R evaluation will not be available"),
            "{mode}: arf should not start without R\nstderr: {}",
            output.stderr
        );
    }
}

#[test]
fn test_shallow_executable_runs_commands_without_r() {
    let Some((dir, exe)) = shallow_copy() else {
        return;
    };
    for args in [&["--version"][..], &["--help"], &["r", "resolve"]] {
        let mut command = sanitized_arf_command_at(&exe);
        command.args(args);
        let output = run(dir.path(), command);
        assert!(
            output.success,
            "{args:?} should succeed\nstdout: {}\nstderr: {}",
            output.stdout, output.stderr
        );
        assert!(
            !output.stderr.contains("too shallow"),
            "{args:?}\nstderr: {}",
            output.stderr
        );
    }
}
