//! Tests for the harness itself: no failure path may leave a process, socket
//! or session file behind.

use super::common::compile_fixture_in;
use super::support::{HeadlessProcess, OUTPUT_LIMIT, OutputFile};
use std::ffi::OsStr;
use std::io::Write;
use std::time::{Duration, Instant};

/// Start the failing fixture and return the reported error, after checking
/// that the process is gone.
fn startup_error(extra_args: &[&str], mode: &str, startup_timeout: Duration) -> String {
    let dir = tempfile::tempdir().expect("create temp dir");
    let program =
        compile_fixture_in("startup_failure", dir.path()).unwrap_or_else(|error| panic!("{error}"));
    let pid_file = dir.path().join("pid");
    let env = [
        ("STARTUP_FAILURE_PID_FILE", pid_file.to_str().unwrap()),
        ("STARTUP_FAILURE_MODE", mode),
    ];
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
    // This also ends the fixture's descendants.
    std::fs::remove_file(&pid_file).expect("remove PID file");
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
    let error = startup_error(&[], "hang", Duration::from_secs(2));
    assert!(error.starts_with("Timeout waiting"), "{error}");
    assert!(error.contains("startup failure fixture"), "{error}");
}

/// The readiness probe hangs as well, and must not outlast the deadline.
#[test]
fn startup_timeout_in_polling_mode_bounds_the_probe() {
    let error = startup_error(&["--quiet"], "hang", Duration::from_secs(2));
    assert!(error.starts_with("Timeout waiting"), "{error}");
    assert!(error.contains("probe did not finish"), "{error}");
}

#[test]
fn early_exit_is_reported_with_its_status() {
    let error = startup_error(&[], "exit", Duration::from_secs(60));
    assert!(error.contains("exited early with exit"), "{error}");
    assert!(error.contains("startup failure fixture"), "{error}");
}

/// A descendant which keeps writing must neither delay the report nor make it
/// grow without bounds.
#[test]
fn startup_timeout_ignores_descendants_flooding_the_output() {
    let error = startup_error(&[], "flood", Duration::from_secs(2));
    assert!(error.starts_with("Timeout waiting"), "{}", &error[..200]);
    assert!(error.contains("startup failure fixture"));
    assert!(error.contains("[output truncated]"));
    assert!(error.len() < OUTPUT_LIMIT as usize + 1000);
}

#[test]
fn long_output_is_shortened_but_scanned_completely() {
    let (output, mut writer) = OutputFile::create().expect("create output file");
    let filler = vec![b'x'; OUTPUT_LIMIT as usize - 10];
    // The message spans the first two parts which are scanned.
    for part in [b"first\n", &filler[..], b"message", &filler, b"\nlast\n"] {
        writer.write_all(part).expect("write output");
    }

    let contents = output.contents();
    assert!(contents.starts_with("first\n"));
    assert!(contents.ends_with("\nlast\n"));
    assert!(!contents.contains("message"));
    assert!(contents.len() < OUTPUT_LIMIT as usize + 100);

    let mut position = 0;
    assert!(!output.scan_for("message", &mut position));
    assert!(output.scan_for("message", &mut position));
}

/// The probe has exited, but its descendant still holds its stderr.
#[test]
fn startup_timeout_ignores_descendants_of_the_probe() {
    let error = startup_error(&["--quiet"], "probe-descendant", Duration::from_secs(2));
    assert!(error.starts_with("Timeout waiting"), "{error}");
    assert!(error.contains("probe failure fixture"), "{error}");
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

/// Kill a real session, let `replace` change its session file, stop the
/// process and return whether the file still exists.
fn session_file_survives(replace: impl FnOnce(&mut serde_json::Value)) -> bool {
    let sessions = tempfile::tempdir().expect("create sessions dir");
    let mut process = HeadlessProcess::spawn_with_sessions_dir(sessions.path().to_str().unwrap())
        .expect("Failed to spawn headless");
    process.kill();
    let path = sessions.path().join(format!("{}.json", process.pid));
    let contents = std::fs::read(&path).expect("read session file");
    let mut session = serde_json::from_slice(&contents).expect("parse session file");
    replace(&mut session);
    std::fs::write(&path, session.to_string()).expect("replace session file");

    process.stop();
    let survived = path.exists();

    // Whatever appears after the first stop belongs to someone else.
    std::fs::write(&path, contents).expect("write session file");
    drop(process);
    assert!(path.exists(), "a repeated stop removed the session file");
    survived
}

#[test]
fn only_the_own_session_file_is_removed() {
    assert!(!session_file_survives(|_| {}), "own file was kept");
    for (key, value) in [
        ("pid", serde_json::json!(1)),
        ("started_at", serde_json::json!("2020-01-01T00:00:00+00:00")),
        ("started_at", serde_json::json!("2100-01-01T00:00:00+00:00")),
    ] {
        assert!(
            session_file_survives(|session| session[key] = value.clone()),
            "file with {key} {value} was removed"
        );
    }
}

/// A dead process with the same PID may have left a session file, which is
/// there until arf overwrites it.
#[cfg(unix)]
#[test]
fn a_stale_session_file_does_not_hide_the_own_one() {
    let sessions = tempfile::tempdir().expect("create sessions dir");
    // `sh headless ...` runs this script, and arf then takes over its PID.
    let script = r#"
printf '{"pid": %s, "started_at": "2020-01-01T00:00:00+00:00", "socket_path": "/nonexistent"}' $$ \
    > "$ARF_IPC_SESSIONS_DIR/$$.json"
exec "$ARF_UNDER_TEST" headless "$@"
"#;
    std::fs::write(sessions.path().join("headless"), script).expect("write script");
    let mut process = HeadlessProcess::spawn_program(
        "/bin/sh".as_ref(),
        Duration::from_secs(30),
        &[],
        &[
            ("ARF_IPC_SESSIONS_DIR", sessions.path().to_str().unwrap()),
            ("ARF_UNDER_TEST", env!("CARGO_BIN_EXE_arf")),
        ],
        Some(sessions.path()),
        None,
    )
    .expect("Failed to spawn headless");
    let path = sessions.path().join(format!("{}.json", process.pid));
    let session: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).expect("read session file"))
            .expect("parse session file");
    let socket = std::path::PathBuf::from(session["socket_path"].as_str().unwrap());
    assert!(socket.exists(), "missing socket {}", socket.display());

    process.kill();
    process.stop();
    assert!(!path.exists(), "session file was left behind");
    assert!(!socket.exists(), "{} was left behind", socket.display());
}

/// The files identified at startup stay the only ones to remove, also when
/// they are replaced while the process still runs.
#[test]
fn files_replaced_before_the_process_is_reaped_are_kept() {
    let sessions = tempfile::tempdir().expect("create sessions dir");
    let mut process = HeadlessProcess::spawn_with_sessions_dir(sessions.path().to_str().unwrap())
        .expect("Failed to spawn headless");
    let path = sessions.path().join(format!("{}.json", process.pid));
    let contents = std::fs::read(&path).expect("read session file");
    let mut session: serde_json::Value =
        serde_json::from_slice(&contents).expect("parse session file");
    #[cfg(unix)]
    let (socket, _listener) = {
        // Both sockets exist until the rename, so their inodes differ. They
        // share a directory, because sessions may be on another file system.
        let socket = std::path::PathBuf::from(session["socket_path"].as_str().unwrap());
        let replacement = socket.with_extension("new");
        let listener =
            std::os::unix::net::UnixListener::bind(&replacement).expect("bind replacement");
        let renamed = std::fs::rename(&replacement, &socket);
        if renamed.is_err() {
            let _ = std::fs::remove_file(&replacement);
        }
        renamed.expect("replace socket");
        (socket, listener)
    };
    session["started_at"] = serde_json::json!("2100-01-01T00:00:00+00:00");
    std::fs::write(&path, session.to_string()).expect("replace session file");

    assert!(process.try_wait().expect("poll headless").is_none());
    // Not a graceful stop, during which arf would remove files itself.
    process.kill();
    process.stop();

    let session_file_kept = path.exists();
    #[cfg(unix)]
    let socket_kept = {
        let kept = socket.exists();
        let _ = std::fs::remove_file(&socket);
        kept
    };
    assert!(session_file_kept, "the replaced session file was removed");
    #[cfg(unix)]
    assert!(socket_kept, "the replaced socket was removed");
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
