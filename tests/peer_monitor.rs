use super::*;

#[test]
fn samples_only_signal_changes_and_keep_the_last_good_snapshot() {
    let mut sample = Sample::default();
    let snapshot = Snapshot { peers: vec![] };

    assert!(sample.update(Some(snapshot.clone()), None));
    assert!(!sample.update(Some(snapshot.clone()), None));
    assert!(sample.update(None, None));
    assert_eq!(sample.snapshot.as_deref(), Some(&snapshot));
    assert!(!sample.update(None, None));
    assert!(sample.update(Some(snapshot.clone()), None));

    let punches = [(42, punch::PunchFailure { count: 1, unrecognized: 0 })].into();
    assert!(sample.update(Some(snapshot.clone()), Some(punches)));
    assert!(!sample.update(Some(snapshot.clone()), None));
    assert!(sample.update(Some(snapshot), Some(punch::Failures::new())));
}
