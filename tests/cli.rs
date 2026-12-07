#![cfg(unix)]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

struct Fixture(tempfile::TempDir);

impl Fixture {
    fn new() -> Self {
        let tmp = Self(tempfile::tempdir_in("/tmp").unwrap());
        fs::copy(env!("CARGO_BIN_EXE_easytier"), tmp.path().join("easytier")).unwrap();
        tmp
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn script(&self, name: &str, script: &str) {
        let path = self.path().join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{script}")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(self.path().join("easytier"))
            .args(args)
            .env("HOME", self.path())
            .current_dir(self.path())
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.run(&["login", "out"]);
    }
}

#[test]
fn login_survives_the_launcher_and_logout_stops_only_its_core() {
    let tmp = Fixture::new();
    let original = "[flags]\nno_tun = true\np2p_only = true\ndisable_p2p = true\nlazy_p2p = true\n";
    let profile = tmp.path().join("local.toml");
    fs::write(&profile, original).unwrap();
    tmp.script(
        "easytier-core",
        r#"
        [ "$1" = --config-file ]
        grep -q '^p2p_only = false$' "$2"
        grep -q '^disable_p2p = false$' "$2"
        grep -q '^lazy_p2p = false$' "$2"
        grep -q '^need_p2p = true$' "$2"
        case " $* " in *' --check-config '*) exit 0;; esac
        printf '%s' "$$" > core.pid
        exec /bin/sleep 60
    "#,
    );
    tmp.script("easytier-cli", r#"
        case " $* " in
          *' stats show '*) echo '[{"name":"peer_rpc_errors","value":"4","labels":{"src_peer_id":"1","dst_peer_id":"42","service_name":"UdpHolePunchRpc","status":"error","method_name":"<Nil>"}}]';;
          *' peer '*) echo '[{"id":"1","cost":"Local"},{"id":"42","hostname":"target","ipv4":"10.5.0.2","cost":"relay(2)","nat_type":"Symmetric"},{"id":"43","hostname":"direct","cost":"p2p"}]';;
        esac
    "#);
    assert_eq!(tmp.ok(&["login", "status"]).trim(), "未登录");
    tmp.ok(&["login", "p2p", "local.toml"]);
    assert!(!tmp.run(&["login", "p2p", "local.toml"]).status.success());
    assert_eq!(fs::read_to_string(profile).unwrap(), original);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = tmp.ok(&["login", "status"]);
        if status.contains("target\t10.5.0.2\trelay(2)\t-\tSymmetric\t4\t4") {
            assert!(status.contains("direct\t-\tp2p\t-\t-\t-\t-"));
            assert!(status.contains("继续尝试"));
            break;
        }
        assert!(Instant::now() < deadline, "{status}");
        thread::sleep(Duration::from_millis(50));
    }
    let pid = fs::read_to_string(tmp.path().join("core.pid")).unwrap();
    assert_eq!(tmp.ok(&["login", "out"]).trim(), "已登出");
    assert!(!Command::new("/bin/kill").args(["-0", &pid]).output().unwrap().status.success());
    assert_eq!(tmp.ok(&["login", "status"]).trim(), "未登录");
}

#[test]
fn auth_lists_only_authorized_devices_and_preserves_unseen_credentials() {
    let tmp = Fixture::new();
    tmp.script("easytier-cli", r#"
        case " $* " in
          *' credential peers '*) echo '{"credentials":[{"credential_id":"issued","peers":[{"peer_id":42,"hostname":"device","ipv4":"10.5.0.2"}]},{"credential_id":"unseen","peers":[]}]}';;
          *' peer '*)
            tx=100; rx=200
            if [ -f sampled ]; then tx=200; rx=400; fi
            touch sampled
            printf '[{"id":"1","cost":"Local"},{"id":"42","ipv4":"10.5.0.2","cost":"p2p","lat_ms":"12","loss_rate":"0%%","tx_bytes":"%s B","rx_bytes":"%s B"},{"id":"47","hostname":"unauthorized","cost":"p2p"}]\n' "$tx" "$rx";;
        esac
    "#);
    let output = tmp.ok(&["auth", "list", "--rpc", "127.0.0.1:15888", "--instance", "issuer"]);
    let row = output.lines().find(|l| l.starts_with("issued\t")).unwrap();
    let columns: Vec<_> = row.split('\t').collect();
    assert_eq!(&columns[..5], ["issued", "device", "10.5.0.2", "12", "0%"]);
    for rate in &columns[5..] {
        assert!(rate.parse::<u64>().unwrap() > 0);
    }
    assert!(output.contains("unseen\t-\t-\t-\t-\t-\t-"));
    assert!(!output.contains("unauthorized"));
    assert!(!tmp.run(&["auth", "list", "--rpc", "192.0.2.1:15888"]).status.success());
}
