use super::*;

#[test]
fn lease_closes_on_explicit_status_and_expires_without_confirmation() {
    let start = Instant::now();
    let mut lease = Lease::new(start);
    assert!(lease.due(start).unwrap());
    let (send, receive) = mpsc::channel();
    lease.pending = Some((start, receive));
    lease.next = start + LEASE_CHECK;
    assert!(!lease.due(start).unwrap());
    send.send(Ok(false)).unwrap();
    assert!(lease.due(start + Duration::from_secs(1)).is_err());

    let mut lease = Lease::new(start);
    let (send, receive) = mpsc::channel();
    lease.pending = Some((start, receive));
    lease.next = start + LEASE_CHECK;
    send.send(Err(io::Error::other("offline"))).unwrap();
    assert!(lease.due(start + LEASE_CHECK).unwrap());
    assert!(lease.due(start + LEASE_TTL).is_err());
}

#[test]
fn lease_uses_request_start_and_does_not_accept_late_replies() {
    let start = Instant::now();
    let sent = start + LEASE_CHECK;
    let mut lease = Lease::new(start);
    let (send, receive) = mpsc::channel();
    lease.pending = Some((sent, receive));
    lease.next = sent + LEASE_CHECK;
    send.send(Ok(true)).unwrap();
    assert!(!lease.due(sent + Duration::from_secs(1)).unwrap());
    assert_eq!(lease.expires, sent + LEASE_TTL);
    assert!(lease.due(sent + LEASE_TTL).is_err());
}
