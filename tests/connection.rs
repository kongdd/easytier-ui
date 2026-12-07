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
    assert_eq!(
        config["peer"][0]["uri"].as_str(),
        Some("tcp://127.0.0.1:11010")
    );
    let error = draft.save(&path).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[test]
fn incomplete_or_invalid_draft_leaves_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.toml");
    let invalid = [
        Draft {
            password: String::new(),
            ..draft()
        },
        Draft {
            hostname: "node\nname".into(),
            ..draft()
        },
    ];
    for draft in invalid {
        assert_eq!(
            draft.save(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(!path.exists());
    }
}

#[test]
fn blank_hostname_uses_the_core_default() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("network.toml");
    Draft {
        hostname: " ".into(),
        ..draft()
    }
    .save(&path)
    .unwrap();
    assert!(ProfileInfo::read(&path).unwrap().hostname.is_none());
}

#[cfg(unix)]
mod unix {
    use easytier_ui::connection::{Connection, Status};
    use std::{
        fs,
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
[ "$5" = -o ] && [ "$6" = json ] && [ "$7" = peer ] || exit 2
if [ -f offline ]; then
    printf 'failed\n' >> attempts
    exit 3
fi
printf '[{"hostname":"%s","cost":"Local","ipv4":"10.0.0.1","cidr":"10.0.0.1/24","version":"2.7.1"},{"hostname":"peer","cost":"p2p"}]' "$(tail -n 1 active)"
"#,
        );
        Connection::new(dir.join("fake core"))
    }

    fn until(mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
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
        until(|| {
            fs::read_to_string(dir.path().join("attempts"))
                .unwrap()
                .lines()
                .count()
                >= 3
        });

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

        let active = dir.path().join("active");
        let state = fs::read_to_string(&active).unwrap();
        fs::write(active, state.replace("本机名称", "已更新")).unwrap();
        fs::remove_file(dir.path().join("offline")).unwrap();
        connection.refresh_now();
        until(|| {
            connection.poll().unwrap();
            !connection.refresh_failed()
        });
        assert_eq!(
            connection.snapshot().unwrap().local().unwrap().hostname,
            "已更新"
        );

        let pid = fs::read_to_string(profile.with_extension("toml.pid")).unwrap();
        connection.disconnect();
        assert_eq!(connection.status(), Status::Stopped);
        assert!(connection.snapshot().is_none());
        assert!(!connection.refresh_failed());
        let status = std::process::Command::new("/bin/kill")
            .args(["-0", &pid])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(!status.success());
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
