use super::*;

#[test]
fn privileged_profile_rejects_files_and_custom_interface_names() {
    assert!(validate_profile("ipv4 = '10.12.13.1/24'\n[flags]\ndisable_upnp = true").is_ok());
    for profile in [
        "credential_file = '/some/file'",
        "source = { source = 'web' }",
        "[flags]\ndev_name = 'utun2'",
    ] {
        assert!(validate_profile(profile).is_err(), "{profile}");
    }
}

#[test]
fn oversized_request_is_rejected_before_reading_the_body() {
    let (mut gui, mut helper) = UnixStream::pair().unwrap();
    gui.write_all(&((LIMIT + 1) as u32).to_be_bytes()).unwrap();
    assert!(Request::read(&mut helper).is_err());
}

#[test]
fn peer_identity_must_match_the_installer() {
    let (socket, _peer) = UnixStream::pair().unwrap();
    assert!(check_peer(&socket, uid()).is_ok());
    assert_eq!(check_peer(&socket, uid() ^ 1).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
}

#[test]
fn cancellation_before_start_never_starts_core() {
    let (gui, helper) = UnixStream::pair().unwrap();
    drop(gui);
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("started");
    let mut core = Command::new("/usr/bin/touch");
    core.arg(&marker);
    assert!(serve(helper, core).is_err());
    assert!(!marker.exists());
}

#[test]
fn closing_the_gui_lease_stops_and_reaps_only_its_core() {
    let (mut gui, helper) = UnixStream::pair().unwrap();
    gui.set_read_timeout(Some(TIMEOUT)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("core.pid");
    let mut core = Command::new("/bin/sh");
    core.args(["-c", "printf '%s' \"$$\" > \"$1\"; exec /bin/sleep 30", "core"]).arg(&marker);
    let worker = thread::spawn(move || serve(helper, core));
    let mut ack = [0];
    gui.read_exact(&mut ack).unwrap();
    assert_eq!(ack, [READY]);
    let deadline = Instant::now() + TIMEOUT;
    let pid = loop {
        if let Ok(pid) = fs::read_to_string(&marker)
            && !pid.is_empty()
        {
            break pid;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    };
    drop(gui);
    worker.join().unwrap().unwrap();
    assert!(
        !Command::new("/bin/kill")
            .args(["-0", &pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );
}
