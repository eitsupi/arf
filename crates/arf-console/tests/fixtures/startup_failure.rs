//! Stand-in for arf which never becomes ready.

use std::time::Duration;

fn main() {
    // Readiness probes must not overwrite the server's PID.
    if std::env::args().nth(1).as_deref() == Some("headless") {
        let pid_file = std::env::var_os("STARTUP_FAILURE_PID_FILE").unwrap();
        std::fs::write(pid_file, std::process::id().to_string()).unwrap();
        eprintln!("startup failure fixture");
        if std::env::var_os("STARTUP_FAILURE_EXIT").is_some() {
            std::process::exit(3);
        }
    }
    std::thread::sleep(Duration::from_secs(60));
}
