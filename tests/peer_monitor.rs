use super::*;

#[test]
fn samples_only_signal_changes_and_keep_the_last_good_snapshot() {
    let mut sample = Sample::default();
    let snapshot = Snapshot { peers: vec![] };
    let now = Instant::now();

    assert!(sample.update(Some(snapshot.clone()), None, now));
    assert!(!sample.update(Some(snapshot.clone()), None, now));
    assert!(sample.update(None, None, now));
    assert_eq!(sample.snapshot.as_deref(), Some(&snapshot));
    assert!(!sample.update(None, None, now));
    assert!(sample.update(Some(snapshot.clone()), None, now));

    let error =
        punch::PunchError { method: "select_punch_listener".into(), reason: "Timeout".into() };
    let punches = [(42, punch::PunchFailure { errors: [(error, 1)].into() })].into();
    assert!(sample.update(Some(snapshot.clone()), Some(punches), now));
    assert!(!sample.update(Some(snapshot.clone()), None, now));
    assert!(sample.update(Some(snapshot), Some(punch::Failures::new()), now));
}

#[test]
fn connection_time_survives_refresh_failures_but_not_route_loss() {
    let mut sample = Sample::default();
    let alone = parse_peers(br#"[{"cost":"Local"}]"#).unwrap();
    let direct = parse_peers(br#"[{"cost":"Local"},{"cost":"p2p"}]"#).unwrap();
    let relay = parse_peers(br#"[{"cost":"Local"},{"cost":"relay(2)"}]"#).unwrap();
    let start = Instant::now();
    let later = start + Duration::from_secs(60);

    sample.update(Some(alone.clone()), None, start);
    assert_eq!(sample.joined_at, None);
    sample.update(Some(direct.clone()), None, start);
    let joined = sample.joined_at.unwrap();
    assert_eq!(joined.1, start);
    sample.update(None, None, later);
    assert_eq!(sample.joined_at, Some(joined));
    sample.update(Some(relay), None, later);
    assert_eq!(sample.joined_at, Some(joined));
    sample.update(Some(alone), None, later);
    assert_eq!(sample.joined_at, None);
    sample.update(Some(direct), None, later);
    assert_eq!(sample.joined_at.unwrap().1, later);
}

#[test]
fn rates_follow_direct_tunnels_across_reordering_resets_and_failed_samples() {
    let mut sample = Sample::default();
    let mut view = parse_peers(
        br#"[
        {"cost":"Local"},
        {"cost":"p2p","id":1,"tx_bytes":"100 B","rx_bytes":"1 kB"},
        {"cost":"p2p","id":2,"tx_bytes":"300 B","rx_bytes":"2 kB"},
        {"cost":"relay(2)","id":3,"tx_bytes":"10 B"}
    ]"#,
    )
    .unwrap();
    let start = Instant::now();
    let at = |s| start + Duration::from_secs(s);
    sample.update(Some(view.clone()), None, start);
    assert_eq!(sample.rates, (None, None));
    view.peers[1].upload = "500 B".into();
    view.peers[1].download = "0 B".into();
    view.peers[2].upload = "500 B".into();
    view.peers[2].download = "3 kB".into();
    view.peers[3].upload = "2 MB".into();
    view.peers.swap(1, 2);
    sample.update(Some(view.clone()), None, at(2));
    assert_eq!(sample.rates, (Some(300.0), Some(500.0)));
    assert_eq!(sample.peer_rates[&1], (Some(200.0), None));
    assert_eq!(sample.peer_rates[&2], (Some(100.0), Some(500.0)));
    assert!(!sample.peer_rates.contains_key(&3));
    assert!(sample.update(Some(view.clone()), None, at(3)));
    assert_eq!(sample.rates, (Some(0.0), Some(0.0)));
    assert!(!sample.update(Some(view.clone()), None, at(4)));
    sample.update(None, None, at(5));
    assert_eq!(sample.rates, (None, None));
    sample.update(Some(view.clone()), None, at(6));
    assert_eq!(sample.rates, (None, None));
    view.peers[1].id = Some(42);
    view.peers[1].upload = "10 MB".into();
    sample.update(Some(view), None, at(7));
    assert!(!sample.peer_rates.contains_key(&42));
    assert_eq!(sample.rates, (Some(0.0), Some(0.0)));
}

#[test]
fn only_a_continuous_local_address_conflict_is_reported() {
    let mut sample = Sample::default();
    let mut clean = parse_peers(
        br#"[
            {"cost":"Local","ipv4":"10.144.77.1/24"},
            {"cost":"relay(3)","ipv4":"10.144.77.1"}
        ]"#,
    )
    .unwrap();
    let conflict = clean.clone();
    clean.peers.pop();
    assert!(!conflict.joined());
    let now = Instant::now();
    let before_grace = now + CONFLICT_GRACE - Duration::from_secs(1);

    assert!(sample.update(Some(conflict.clone()), None, now));
    assert!(!sample.update(Some(conflict.clone()), None, before_grace));
    assert_eq!(sample.persistent_conflict, None);
    assert!(sample.update(Some(clean.clone()), None, before_grace));
    assert_eq!(sample.persistent_conflict, None);

    let again = now + CONFLICT_GRACE;
    assert!(sample.update(Some(conflict.clone()), None, again));
    assert!(sample.update(None, None, again + CONFLICT_GRACE));
    assert_eq!(sample.persistent_conflict, None);
    assert_eq!(sample.snapshot.as_deref(), Some(&conflict));

    let recovered = again + CONFLICT_GRACE;
    assert!(sample.update(Some(conflict.clone()), None, recovered));
    assert_eq!(sample.persistent_conflict, None);
    assert!(sample.update(Some(conflict), None, recovered + CONFLICT_GRACE));
    assert_eq!(sample.persistent_conflict, Some(Ipv4Addr::new(10, 144, 77, 1)));
    assert!(sample.update(Some(clean), None, recovered + CONFLICT_GRACE));
    assert_eq!(sample.persistent_conflict, None);
}
