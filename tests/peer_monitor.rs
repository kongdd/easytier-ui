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
