use easytier_ui::profile::{Draft, ProfileInfo, default_profile};
use std::{fs, io};

fn draft() -> Draft {
    Draft {
        hostname: " 本机 \"测试\" ".into(),
        network: "  test  ".into(),
        password: "quoted \"password\" # ".into(),
        peer: " tcp://127.0.0.1:11010 ".into(),
    }
}

#[test]
fn preselects_only_an_unambiguous_toml_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("easytier");
    assert_eq!(default_profile(&dir).unwrap(), None);
    fs::create_dir(&dir).unwrap();
    fs::create_dir(dir.join("archive.toml")).unwrap();
    fs::write(dir.join("private.env"), "").unwrap();
    assert_eq!(default_profile(&dir).unwrap(), None);

    let profile = dir.join("macbook-air.toml");
    draft().save(&profile).unwrap();
    assert_eq!(default_profile(&dir).unwrap(), Some(profile));
    draft().save(&dir.join("another.toml")).unwrap();
    assert_eq!(default_profile(&dir).unwrap(), None);
}

#[test]
fn detects_tun_without_requiring_it_for_relays() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("network.toml");
    for (config, expected) in [
        ("ipv4 = '10.12.13.1/24'", true),
        ("ipv6 = 'fd00::1/64'", true),
        ("dhcp = true", true),
        ("dhcp = '10.12.13.0/24'", true),
        ("ipv4 = ''\ndhcp = false", false),
        ("ipv4 = '10.12.13.1/24'\n[flags]\nno_tun = true", false),
        ("[flags]\n", false),
    ] {
        fs::write(&profile, config).unwrap();
        assert_eq!(ProfileInfo::read(&profile).unwrap().uses_tun(), expected);
    }
}

#[test]
fn saves_a_new_profile_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("network.toml");
    let draft = draft();
    draft.save(&path).unwrap();
    let original = fs::read_to_string(&path).unwrap();
    let config: toml::Table = toml::from_str(&original).unwrap();
    let profile = ProfileInfo::read(&path).unwrap();
    assert_eq!(profile.hostname.as_deref(), Some("本机 \"测试\""));
    assert_eq!(profile.network(), "test");
    assert_eq!(config["dhcp"].as_bool(), Some(true));
    assert_eq!(
        config["network_identity"]["network_secret"].as_str(),
        Some(draft.password.as_str())
    );
    assert_eq!(config["peer"][0]["uri"].as_str(), Some("tcp://127.0.0.1:11010"));
    let error = draft.save(&path).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[test]
fn incomplete_or_invalid_draft_leaves_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.toml");
    let invalid = [
        Draft { password: String::new(), ..draft() },
        Draft { hostname: "node\nname".into(), ..draft() },
    ];
    for draft in invalid {
        assert_eq!(draft.save(&path).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(!path.exists());
    }
}

#[test]
fn blank_hostname_uses_the_core_default() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("network.toml");
    Draft { hostname: " ".into(), ..draft() }.save(&path).unwrap();
    assert!(ProfileInfo::read(&path).unwrap().hostname.is_none());
}

#[cfg(unix)]
mod unix {
    use easytier_ui::connection::{Connection, Refresh, Status};
    use std::{
        fs,
        net::TcpListener,
        os::unix::fs::PermissionsExt,
        path::Path,
        thread,
        time::{Duration, Instant},
    };

    fn script(dir: &Path, name: &str, contents: &str) {
        let path = dir.join(name);
        fs::write(&path, contents).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn fake_core(dir: &Path) -> Connection {
        script(
            dir,
            "fake core",
            r#"#!/bin/sh
[ "$1" = --config-file ] && [ "$3" = --rpc-portal ] && [ "$5" = --instance-name ] && [ "$7" = --disable-env-parsing ] || exit 2
case "$4" in 127.0.0.1:[1-9]*) ;; *) exit 2 ;; esac
profile=$2 rpc=$4 instance=$6
if [ "${8#--hostname=}" != "$8" ]; then
    hostname=${8#--hostname=}
    shift
fi
if [ "$8" = --check-config ]; then
    [ "$(head -n 1 "$profile")" = '# accepted by fixture' ]
else
    printf '%s\n' "$rpc" "$instance" "$hostname" > "$(dirname "$0")/active"
    printf '%s' "$$" > "$profile.pid"
    exec sleep 30
fi
"#,
        );
        script(
            dir,
            "easytier-cli",
            r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
[ "$1" = -n ] && [ "$2" = "$(head -n 2 active | tail -n 1)" ] || exit 2
[ "$3" = -p ] && [ "$4" = "$(head -n 1 active)" ] || exit 2
[ "$5" = -o ] && [ "$6" = json ] || exit 2
case "$7:$8" in
peer:)
    if [ -f offline ]; then
        printf 'failed\n' >> attempts
        exit 3
    fi
    cost=p2p
    [ ! -f relay ] || cost='relay(2)'
    printf '[{"id":"10","hostname":"%s","cost":"Local","ipv4":"10.0.0.1","cidr":"10.0.0.1/24","version":"2.7.1"},{"id":"20","hostname":"peer","cost":"%s"}]' "$(tail -n 1 active)" "$cost"
    ;;
stats:show)
    if [ -f punch-error ]; then
        printf '%s' '[
            {"name":"peer_rpc_errors","value":"1","labels":{"src_peer_id":"20","dst_peer_id":"10","service_name":"UdpHolePunchRpc","status":"error","method_name":"<Nil>"}},
            {"name":"peer_rpc_errors","value":"2","labels":{"src_peer_id":"10","dst_peer_id":"20","service_name":"UdpHolePunchRpc","status":"error","method_name":"select_punch_listener","error_type":"Timeout(Elapsed(()))"}}
        ]'
    else
        printf '[]'
    fi
    touch stats-polled
    ;;
*) exit 2 ;;
esac
"#,
        );
        Connection::new(dir.join("fake core"))
    }

    fn until(mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while !ready() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn process_alive(pid: &str) -> bool {
        std::process::Command::new("/bin/kill")
            .args(["-0", pid])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    #[test]
    fn runs_original_profile_and_monitors_only_its_instance() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("existing profile.toml");
        let original =
            "# accepted by fixture\nhostname = 'old'\n[advanced]\nunknown_key = 'kept'\n";
        fs::write(&profile, original).unwrap();
        let mut connection = fake_core(dir.path());
        connection.connect(&profile, " 本机名称 ").unwrap();
        assert_eq!(connection.status(), Status::Checking);
        assert!(connection.snapshot().is_none());
        assert!(!connection.refresh_failed());
        assert!(connection.connect(&profile, "duplicate").is_err());

        fs::write(dir.path().join("offline"), "").unwrap();
        until(|| {
            connection.poll().unwrap();
            connection.refresh_failed()
        });
        assert!(connection.snapshot().is_none());
        assert_eq!(connection.status(), Status::Running);
        // Retries must continue even when the window never polls.
        until(|| fs::read_to_string(dir.path().join("attempts")).unwrap().lines().count() >= 3);

        fs::remove_file(dir.path().join("offline")).unwrap();
        until(|| {
            connection.poll().unwrap();
            connection.snapshot().is_some()
        });
        assert!(!connection.refresh_failed());
        let view = connection.snapshot().unwrap();
        assert!(view.joined());
        let local = view.local().unwrap();
        assert_eq!(local.hostname, "本机名称");
        assert_eq!(local.cidr, "10.0.0.1/24");
        assert_eq!(local.version, "2.7.1");

        fs::write(dir.path().join("offline"), "").unwrap();
        until(|| {
            connection.poll().unwrap();
            connection.refresh_failed()
        });
        assert_eq!(connection.status(), Status::Running);
        let cached = connection.snapshot().unwrap();
        assert_eq!(cached.peers.len(), 2);
        assert_eq!(cached.local().unwrap().cidr, "10.0.0.1/24");
        connection.refresh_now();
        until(|| {
            connection.poll().unwrap();
            matches!(connection.manual_refresh(), Refresh::Finished { success: false, .. })
        });

        let active = dir.path().join("active");
        let state = fs::read_to_string(&active).unwrap();
        fs::write(active, state.replace("本机名称", "已更新")).unwrap();
        fs::remove_file(dir.path().join("offline")).unwrap();
        connection.refresh_now();
        until(|| {
            connection.poll().unwrap();
            matches!(connection.manual_refresh(), Refresh::Finished { success: true, .. })
        });
        assert!(!connection.refresh_failed());
        assert_eq!(connection.snapshot().unwrap().local().unwrap().hostname, "已更新");

        let pid = fs::read_to_string(profile.with_extension("toml.pid")).unwrap();
        connection.disconnect();
        assert_eq!(connection.status(), Status::Stopped);
        assert!(connection.snapshot().is_none());
        assert!(!connection.refresh_failed());
        assert_eq!(connection.manual_refresh(), Refresh::Idle);
        assert!(!process_alive(&pid));
        assert_eq!(fs::read_to_string(profile).unwrap(), original);
    }

    #[test]
    fn punch_retry_requires_an_error_on_a_relay_and_replaces_only_the_current_session() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name| dir.path().join(name);
        let profile = path("profile.toml");
        let original = "# accepted by fixture\n";
        fs::write(&profile, original).unwrap();
        fs::write(path("relay"), "").unwrap();
        let mut connection = fake_core(dir.path());
        connection.connect(&profile, "本机").unwrap();
        until(|| {
            connection.poll().unwrap();
            connection.snapshot().is_some() && path("stats-polled").exists()
        });
        assert!(connection.retry_punch(20).is_err());
        assert_eq!(connection.punch_failures().count(), 0);

        fs::write(path("punch-error"), "").unwrap();
        until(|| {
            connection.poll().unwrap();
            connection.punch_failures().next().is_some()
        });
        let (id, peer, failure) = connection.punch_failures().next().unwrap();
        assert_eq!((id, peer.hostname.as_str(), failure.unrecognized()), (20, "peer", 1));
        assert_eq!(failure.count(), 3);
        assert!(failure.errors.iter().any(|(error, &count)| {
            error.method == "select_punch_listener"
                && error.reason == "Timeout(Elapsed(()))"
                && count == 2
        }));
        assert!(connection.retry_punch(99).is_err());

        fs::remove_file(path("relay")).unwrap();
        connection.refresh_now();
        until(|| {
            connection.poll().unwrap();
            connection.punch_failures().next().is_none()
        });
        assert!(connection.retry_punch(20).is_err());
        fs::write(path("relay"), "").unwrap();
        connection.refresh_now();
        until(|| {
            connection.poll().unwrap();
            connection.punch_failures().next().is_some()
        });

        let first = fs::read_to_string(path("active")).unwrap();
        let pid = fs::read_to_string(profile.with_extension("toml.pid")).unwrap();
        let old_rpc = TcpListener::bind(first.lines().next().unwrap()).unwrap();
        fs::remove_file(path("punch-error")).unwrap();
        connection.retry_punch(20).unwrap();
        assert!(!process_alive(&pid));
        assert_eq!(connection.status(), Status::Retrying);
        assert!(connection.snapshot().is_none());
        assert!(connection.retry_punch(20).is_err());
        connection.poll().unwrap();
        assert_eq!(connection.status(), Status::Retrying);
        drop(old_rpc);
        until(|| {
            connection.poll().unwrap();
            connection.snapshot().is_some()
        });
        let second = fs::read_to_string(path("active")).unwrap();
        assert_ne!(first.lines().nth(1), second.lines().nth(1));
        assert_eq!(second.lines().nth(2), Some("本机"));
        assert_eq!(connection.punch_failures().count(), 0);
        assert_eq!(fs::read_to_string(profile).unwrap(), original);
    }

    #[test]
    fn failed_validation_never_starts_the_network() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("invalid.toml");
        fs::write(&profile, "bad = [").unwrap();
        let mut connection = fake_core(dir.path());
        connection.connect(&profile, "").unwrap();
        until(|| connection.poll().is_err());
        assert_eq!(connection.status(), Status::Stopped);
        assert!(connection.snapshot().is_none());
        assert!(!profile.with_extension("toml.pid").exists());
    }
}
