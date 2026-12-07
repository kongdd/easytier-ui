use super::*;

fn snapshot() -> Snapshot {
    crate::parse_peers(
        br#"[
        {"cost": "local", "ipv4": "10.144.77.1"},
        {"cost": "p2p", "cidr": "10.144.77.2/24"},
        {"cost": "relay(2)", "ipv4": "10.144.77.3"},
        {"cost": "p2p", "hostname": "relay-without-ip"}
    ]"#,
    )
    .unwrap()
}

#[test]
fn control_allows_either_approval_method_and_invitation_requests_click() {
    let view = snapshot();
    for (row, ip) in [(1, "10.144.77.2"), (2, "10.144.77.3")] {
        let targets = Targets::for_peer(&view, &view.peers[row]).unwrap();
        assert_eq!(connect_args(targets.peer), ["--connect", ip]);
        let invitation = targets.invitation();
        assert!(invitation.ends_with("rustdesk --connect 10.144.77.1 --request-approval"));
        assert!(!invitation.contains(ip));
        assert!(!invitation.contains("password"));
    }
}

#[test]
fn rejects_local_and_peers_without_an_unambiguous_usable_address() {
    let mut view = snapshot();
    for row in [0, 3] {
        assert_eq!(Targets::for_peer(&view, &view.peers[row]), None);
    }
    for ip in [
        "0.0.0.0",
        "127.0.0.1",
        "169.254.0.1",
        "224.0.0.1",
        "255.255.255.255",
        "10.0.0.1?password=x",
    ] {
        view.peers[1].ip = ip.into();
        assert_eq!(Targets::for_peer(&view, &view.peers[1]), None);
    }
    for ip in ["10.144.77.1", "10.144.77.3"] {
        view.peers[1].ip = ip.into();
        assert_eq!(Targets::for_peer(&view, &view.peers[2]), None);
    }
    view.peers[1].ip = "10.144.77.2".into();
    view.peers[1].cost = "-".into();
    assert_eq!(Targets::for_peer(&view, &view.peers[1]), None);
}
