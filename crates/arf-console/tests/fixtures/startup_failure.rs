//! Stand-in for arf which never becomes ready.
//!
//! `STARTUP_FAILURE_MODE` selects how it fails. Descendants run until the file
//! named by `STARTUP_FAILURE_PID_FILE` is removed.

use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

fn main() {
    let role = std::env::args().nth(1).unwrap();
    let mode = std::env::var("STARTUP_FAILURE_MODE").unwrap();
    let pid_file = PathBuf::from(std::env::var_os("STARTUP_FAILURE_PID_FILE").unwrap());
    match (role.as_str(), mode.as_str()) {
        ("descendant", _) => return run_descendant(&pid_file, mode == "flood"),
        ("headless", _) => {
            std::fs::write(&pid_file, std::process::id().to_string()).unwrap();
            eprintln!("startup failure fixture");
            match mode.as_str() {
                "exit" => std::process::exit(3),
                "flood" => spawn_descendant(),
                _ => {}
            }
        }
        // The readiness probe
        ("ipc", "probe-descendant") => {
            // One descendant is enough, however often the probe is repeated.
            if std::fs::File::create_new(pid_file.with_extension("probe")).is_ok() {
                spawn_descendant();
            }
            eprintln!("probe failure fixture");
            std::process::exit(1);
        }
        _ => {}
    }
    std::thread::sleep(Duration::from_secs(60));
}

/// Start a process which inherits stdout and stderr and outlives this one.
fn spawn_descendant() {
    Command::new(std::env::current_exe().unwrap())
        .arg("descendant")
        .spawn()
        .unwrap();
}

fn run_descendant(pid_file: &std::path::Path, flood: bool) {
    let started = Instant::now();
    while pid_file.exists() && started.elapsed() < Duration::from_secs(60) {
        if flood {
            // No newline, and at a rate which does not fill the disk.
            let _ = std::io::stderr().write_all(&[b'x'; 64 * 1024]);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
