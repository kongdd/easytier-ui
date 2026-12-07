use super::*;
use std::time::Instant;

#[test]
fn apple_script_passes_shell_metacharacters_as_data() {
    let value = "主机名 'quoted'; $(echo wrong)";
    let script = SCRIPT.replace(" with administrator privileges", "");
    let out = Command::new("/usr/bin/osascript")
        .args(["-e", &script, "--", "/usr/bin/printf", "%s", value])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim_end(), value);
}

#[test]
fn cancellation_before_grant_never_starts_core() {
    let lease = Lease::new().unwrap();
    let path = lease.path();
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("started");
    let mut core = Command::new("/usr/bin/touch");
    core.arg(&marker);
    let helper = thread::spawn(move || serve(&path, core));
    drop(lease);
    assert!(helper.join().unwrap().is_err());
    assert!(!marker.exists());
}

#[test]
fn closing_the_gui_lease_stops_and_reaps_only_its_core() {
    let mut lease = Lease::new().unwrap();
    let path = lease.path();
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("core.pid");
    let mut core = Command::new("/bin/sh");
    core.args([
        "-c",
        "printf '%s' \"$$\" > \"$1\"; exec /bin/sleep 30",
        "core",
    ])
    .arg(&marker);
    let helper = thread::spawn(move || serve(&path, core));
    let deadline = Instant::now() + Duration::from_secs(3);
    let pid = loop {
        lease.poll().unwrap();
        if let Ok(pid) = fs::read_to_string(&marker)
            && !pid.is_empty()
        {
            break pid;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    };
    assert!(lease.stream.is_some());
    drop(lease);
    helper.join().unwrap().unwrap();
    assert!(
        !Command::new("/bin/kill")
            .args(["-0", &pid])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    );
}
