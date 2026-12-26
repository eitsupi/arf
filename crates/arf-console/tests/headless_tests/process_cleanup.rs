//! Tests for the harness itself: no failure path may leave a process, socket
//! or session file behind.

use super::common::compile_fixture_in;
use super::support::{HeadlessProcess, OutputReader};
use std::ffi::OsStr;
use std::io::Write;
use std::time::{Duration, Instant};

/// Start the failing fixture and return the reported error, after checking
/// that the process is gone.
fn startup_error(extra_args: &[&str], exit_early: bool, startup_timeout: Duration) -> String {
    let dir = tempfile::tempdir().expect("create temp dir");
    let program =
        compile_fixture_in("startup_failure", dir.path()).unwrap_or_else(|error| panic!("{error}"));
    let pid_file = dir.path().join("pid");
    let mut env = vec![("STARTUP_FAILURE_PID_FILE", pid_file.to_str().unwrap())];
    if exit_early {
        env.push(("STARTUP_FAILURE_EXIT", "1"));
    }
    let extra_args: Vec<&OsStr> = extra_args.iter().map(OsStr::new).collect();

    let started = Instant::now();
    let error =
        HeadlessProcess::spawn_program(&program, startup_timeout, &extra_args, &env, None, None)
            .err()
            .expect("the fixture never becomes ready");
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "startup failure took {:?}: {error}",
        started.elapsed()
    );

    let pid = std::fs::read_to_string(&pid_file)
        .unwrap_or_else(|e| panic!("fixture should record its PID: {e}; {error}"));
    assert!(error.contains(&format!("pid {pid}")), "{error}");
    #[cfg(unix)]
    assert_reaped(pid.parse().unwrap());
    error
}

/// A zombie still accepts signal 0, so this also detects a missing wait.
#[cfg(unix)]
fn assert_reaped(pid: u32) {
    assert_eq!(
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid as i32), None),
        Err(nix::errno::Errno::ESRCH),
        "process {pid} was not reaped"
    );
}

#[test]
fn startup_timeout_reaps_the_process() {
    let error = startup_error(&[], false, Duration::from_secs(2));
    assert!(error.starts_with("Timeout waiting"), "{error}");
    assert!(error.contains("startup failure fixture"), "{error}");
}

/// The readiness probe hangs as well, and must not outlast the deadline.
#[test]
fn startup_timeout_in_polling_mode_bounds_the_probe() {
    let error = startup_error(&["--quiet"], false, Duration::from_secs(2));
    assert!(error.starts_with("Timeout waiting"), "{error}");
    assert!(error.contains("probe did not finish"), "{error}");
}

#[test]
fn early_exit_is_reported_with_its_status() {
    let error = startup_error(&[], true, Duration::from_secs(60));
    assert!(error.contains("exited early with exit"), "{error}");
    assert!(error.contains("startup failure fixture"), "{error}");
}

/// Drop a real session and check that its socket and session file are gone.
fn assert_drop_removes_session(prepare: impl FnOnce(&HeadlessProcess)) {
    let sessions = tempfile::tempdir().expect("create sessions dir");
    let process = HeadlessProcess::spawn_with_sessions_dir(sessions.path().to_str().unwrap())
        .expect("Failed to spawn headless");
    let session_file = sessions.path().join(format!("{}.json", process.pid));
    let session: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&session_file).expect("read session file"))
            .expect("parse session file");
    let socket = std::path::PathBuf::from(session["socket_path"].as_str().unwrap());
    #[cfg(unix)]
    assert!(socket.exists(), "missing socket {}", socket.display());
    #[cfg(unix)]
    let pid = process.pid;
    prepare(&process);

    drop(process);

    #[cfg(unix)]
    assert_reaped(pid);
    assert!(!session_file.exists(), "session file was left behind");
    #[cfg(unix)]
    assert!(!socket.exists(), "{} was left behind", socket.display());
    #[cfg(not(unix))]
    let _ = socket;
}

#[test]
fn drop_removes_the_session_of_an_idle_process() {
    assert_drop_removes_session(|_| {});
}

/// R does not handle SIGTERM during an evaluation, so the process is killed
/// and cannot clean up after itself.
#[test]
fn drop_removes_the_session_of_a_busy_process() {
    assert_drop_removes_session(|process| {
        let marker = tempfile::tempdir().expect("create marker dir");
        let path = marker.path().join("started");
        let code = format!(
            r#"{{ file.create("{}"); Sys.sleep(60) }}"#,
            path.display().to_string().replace('\\', "/")
        );
        let result = process.ipc_send(&code).expect("ipc send should run");
        assert!(result.success, "{}", result.stderr);
        super::common::poll_until(Duration::from_secs(10), Duration::from_millis(20), || {
            path.exists().then_some(())
        })
        .expect("evaluation should start");
    });
}

/// Only the reader's own marker ends the output, not text which resembles it.
#[test]
fn marker_like_output_is_collected() {
    let (mut reader, mut writer) = OutputReader::start(|_| {}).expect("start reader");
    let output = "before\n\0end of headless process output\0\nafter";
    writer.write_all(output.as_bytes()).expect("write output");
    reader.finish();
    assert_eq!(reader.output(), output);
}

/// A descendant which keeps the output pipes open must not keep the readers,
/// and with them the drop, waiting.
#[cfg(unix)]
#[test]
fn drop_does_not_wait_for_descendants_holding_the_output() {
    let dir = tempfile::tempdir().expect("create temp dir");
    let pid_file = dir.path().join("pid");
    let process = HeadlessProcess::spawn().expect("Failed to spawn headless");
    let code = format!(
        r#"system2("sh", c("-c", shQuote("echo $$ > '{}'; exec sleep 60")), wait = FALSE)"#,
        pid_file.display()
    );
    let result = process.ipc_eval(&code).expect("ipc eval should run");
    assert!(result.success, "{}", result.stderr);
    let descendant =
        super::common::poll_until(Duration::from_secs(10), Duration::from_millis(20), || {
            std::fs::read_to_string(&pid_file).ok()?.trim().parse().ok()
        })
        .map(nix::unistd::Pid::from_raw)
        .expect("descendant should start");

    let started = Instant::now();
    drop(process);
    let elapsed = started.elapsed();

    nix::sys::signal::kill(descendant, nix::sys::signal::Signal::SIGKILL)
        .expect("descendant should have outlived the headless process");
    assert!(elapsed < Duration::from_secs(20), "drop took {elapsed:?}");
}

#[cfg(unix)]
#[test]
fn a_replaced_socket_is_not_removed() {
    use super::support::OwnedSocket;
    use std::os::unix::net::UnixListener;

    let dir = tempfile::tempdir().expect("create temp dir");
    let path = dir.path().join("test.sock");
    let _original = UnixListener::bind(&path).expect("bind socket");
    let original = OwnedSocket::new(path.clone()).expect("identify socket");

    // Both sockets exist until the rename, so their inodes differ.
    let replacement = dir.path().join("replacement.sock");
    let _replacement = UnixListener::bind(&replacement).expect("bind replacement");
    std::fs::rename(&replacement, &path).expect("replace socket");

    original.remove();
    assert!(path.exists(), "the replacement was removed");
    OwnedSocket::new(path.clone()).unwrap().remove();
    assert!(!path.exists(), "an owned socket was kept");
}
