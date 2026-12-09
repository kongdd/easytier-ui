use super::*;
use crate::Peer;
use serde_json::json;
use std::fs;

const CODE: &str = "0123456789ab4def8123456789abcdef";
const NETWORK: &str = "etui-class-f123456789ab4def8123456789abcde0";
const RELAY: &str = "tcp://relay.example.com:11010";
const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

fn access(relay: &str, network: &str, key: &str) -> Access {
    serde_json::from_value(json!({
        "code": CODE, "network": network, "relay": relay, "key": key,
    }))
    .unwrap()
}

#[test]
fn teacher_and_student_join_the_same_gateway_with_separate_authentication() {
    let read = |teacher| {
        let file = access(RELAY, NETWORK, KEY).profile(teacher).unwrap();
        assert!(crate::profile::ProfileInfo::read(file.path()).unwrap().uses_tun());
        fs::read_to_string(file.path()).unwrap().parse::<toml::Table>().unwrap()
    };
    let teacher = read(true);
    let student = read(false);
    assert_eq!(teacher["dhcp"].as_bool(), Some(true));
    assert_eq!(student["dhcp"].as_bool(), Some(true));
    assert_eq!(teacher["network_identity"]["network_name"].as_str(), Some(NETWORK));
    assert_eq!(teacher["network_identity"]["network_secret"].as_str(), Some(KEY));
    assert_eq!(student["network_identity"]["network_name"].as_str(), Some(NETWORK));
    assert!(student["network_identity"].get("network_secret").is_none());
    assert_eq!(student["secure_mode"]["local_private_key"].as_str(), Some(KEY));
    assert_eq!(student["peer"][0]["uri"].as_str(), Some(RELAY));
    assert_eq!(student["secure_mode"]["enabled"].as_bool(), Some(true));
    assert_eq!(teacher["hostname"].as_str().and_then(parse_member), Some(Member::Teacher));
    assert!(matches!(
        student["hostname"].as_str().and_then(parse_member),
        Some(Member::Student(_))
    ));
}

#[test]
fn classroom_profiles_use_the_assigned_subnet_and_teacher_address() {
    let mut access = access(RELAY, NETWORK, KEY);
    for (cidr, expected) in
        [("10.200.0.0/24", "10.200.0.1/24"), ("10.200.255.0/24", "10.200.255.1/24")]
    {
        access.cidr = Some(cidr.into());
        let teacher = access.profile(true).unwrap();
        let student = access.profile(false).unwrap();
        let teacher = fs::read_to_string(teacher.path()).unwrap().parse::<toml::Table>().unwrap();
        let student = fs::read_to_string(student.path()).unwrap().parse::<toml::Table>().unwrap();
        assert_eq!(teacher["dhcp"].as_bool(), Some(false));
        assert_eq!(teacher["ipv4"].as_str(), Some(expected));
        assert_eq!(student["dhcp"].as_str(), Some(cidr));
        assert!(student.get("ipv4").is_none());
    }
    for cidr in ["10.200.1.1/24", "10.200.1.0/16", "10.201.1.0/24", "not-a-cidr"] {
        access.cidr = Some(cidr.into());
        assert!(access.profile(true).is_err());
        assert!(access.profile(false).is_err());
    }
}

#[test]
fn local_gateway_does_not_bind_a_physical_interface() {
    for (relay, expected) in [
        ("tcp://127.0.0.1:22020", false),
        ("tcp://127.0.0.2:22020", false),
        ("tcp://[::1]:22020", false),
        ("tcp://localhost:22020", false),
        (RELAY, true),
        ("tcp://172.31.250.1:22020", true),
    ] {
        for teacher in [true, false] {
            let file = access(relay, NETWORK, KEY).profile(teacher).unwrap();
            let config = fs::read_to_string(file.path()).unwrap().parse::<toml::Table>().unwrap();
            assert_eq!(config["flags"]["bind_device"].as_bool(), Some(expected));
        }
    }
}

#[test]
fn classroom_p2p_prefers_teacher_connections_and_keeps_relay() {
    let mut access = access(RELAY, NETWORK, KEY);
    for p2p in [false, true] {
        access.p2p = p2p;
        for teacher in [false, true] {
            let file = access.profile(teacher).unwrap();
            let config = fs::read_to_string(file.path()).unwrap().parse::<toml::Table>().unwrap();
            let flags = &config["flags"];
            assert_eq!(flags["disable_p2p"].as_bool(), Some(!p2p));
            assert_eq!(flags["disable_tcp_hole_punching"].as_bool(), Some(!p2p));
            assert_eq!(flags["disable_udp_hole_punching"].as_bool(), Some(!p2p));
            assert_eq!(flags["p2p_only"].as_bool(), Some(false));
            assert_eq!(flags["need_p2p"].as_bool(), Some(p2p && teacher));
            assert_eq!(flags["lazy_p2p"].as_bool(), Some(p2p && !teacher));
            assert_eq!(config["listeners"].as_array().unwrap().len(), if p2p { 2 } else { 0 });
        }
    }
}

#[test]
fn classroom_rejects_unexpected_network_parameters() {
    for (relay, network, key) in [
        ("", NETWORK, KEY),
        ("tcp://localhost:0", NETWORK, KEY),
        ("tcp://x@y.test:1", NETWORK, KEY),
        (RELAY, "unrelated", KEY),
        (RELAY, NETWORK, "invalid"),
    ] {
        assert_eq!(
            access(relay, network, key).profile(false).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}

#[cfg(feature = "gui")]
#[test]
fn classroom_api_requires_https_except_for_testing_on_loopback() {
    use api::Client;
    assert!(Client::new("https://classes.example.org/school").is_ok());
    assert!(Client::new("http://127.0.0.1:17452").is_ok());
    for address in [
        "http://classes.example.org",
        "https://login@classes.example.org",
        "https://classes.example.org?a=b",
        "https://classes.example.org/#fragment",
    ] {
        assert!(Client::new(address).is_err());
    }
}

#[test]
fn classroom_local_address_distinguishes_pending_assigned_and_conflict() {
    assert_eq!(local_address(None), LocalAddress::Unknown);
    let mut view = Snapshot { peers: vec![peer("local", "-", "Local")] };
    assert_eq!(local_address(Some(&view)), LocalAddress::Unassigned);
    view.peers[0] = peer("local", "10.200.1.2", "Local");
    let ip = Ipv4Addr::new(10, 200, 1, 2);
    assert_eq!(local_address(Some(&view)), LocalAddress::Assigned(ip));
    view.peers.push(peer("other", "10.200.1.2", "relay(2)"));
    assert_eq!(local_address(Some(&view)), LocalAddress::Conflict(ip));
}

#[test]
fn roster_requires_a_teacher_for_students_and_ignores_invalid_or_unroutable_peers() {
    let view = Snapshot {
        peers: vec![
            peer("local", "10.0.0.1", "Local"),
            peer("etui-class-student:abcd1234", "10.0.0.2", "relay(2)"),
            peer("etui-class-student:abcd5678", "10.0.0.3", "-"),
            peer("etui-class-student:invalid", "10.0.0.4", "p2p"),
            peer("relay", "10.0.0.5", "p2p"),
        ],
    };
    assert!(roster(&view, false).is_none());
    let rows = roster(&view, true).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, Member::Student("abcd1234"));
    assert_eq!(rows[0].1.peer_ip(), Ipv4Addr::new(10, 0, 0, 2));
    assert_eq!(Some(rows[0].1), Targets::for_peer(&view, &view.peers[1]));

    let mut view = view;
    view.peers.push(peer(TEACHER, "10.0.0.6", "p2p"));
    assert_eq!(roster(&view, false).unwrap()[1].0, Member::Teacher);
    view.peers.push(peer("conflict", "10.0.0.6", "p2p"));
    assert!(roster(&view, false).is_none());
}

fn peer(hostname: &str, ip: &str, cost: &str) -> Peer {
    Peer {
        id: None,
        hostname: hostname.into(),
        ip: ip.into(),
        cidr: ip.into(),
        cost: cost.into(),
        protocol: String::new(),
        latency: String::new(),
        upload: String::new(),
        download: String::new(),
        loss: String::new(),
        nat: String::new(),
        version: String::new(),
    }
}
