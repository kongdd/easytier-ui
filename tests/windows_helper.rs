#![cfg(windows)]

use std::{
    process::Command,
    thread,
    time::{Duration, Instant},
};

#[test]
fn rejects_unknown_helper_operations_without_starting_gui() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_easytier-ui"))
        .args(["--rustdesk-direct-ip", "unknown"])
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert_eq!(status.code(), Some(6));
            return;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("invalid helper operation did not exit");
        }
        thread::sleep(Duration::from_millis(20));
    }
}
