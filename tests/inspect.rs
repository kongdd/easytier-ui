use super::*;

#[test]
fn estimates_rate_from_decimal_counters_without_reporting_resets() {
    let elapsed = Duration::from_secs(2);
    assert_eq!(bytes_per_second("500 kB", "1 MB", elapsed), Some(250_000.0));
    assert_eq!(bytes_per_second("1 MB", "1 MB", elapsed), Some(0.0));
    assert_eq!(bytes_per_second("1 MB", "500 kB", elapsed), None);
    assert_eq!(bytes_per_second("-", "1 MB", elapsed), None);
    assert_eq!(bytes_per_second("1 MB", "2 MB", Duration::ZERO), None);
}

#[test]
fn traffic_must_come_from_the_unique_direct_route_for_that_peer() {
    let view = |rows: &str| {
        let json = format!(r#"[{{"id":"1","cost":"Local"}},{rows}]"#);
        parse_peers(json.as_bytes()).unwrap()
    };
    let auth = AuthorizedPeer {
        peer_id: 42,
        hostname: "peer".into(),
        ipv4: Some("10.3.0.2".into()),
        ipv6: None,
    };
    let direct = r#"{"id":"42","ipv4":"10.3.0.2","cost":"p2p"}"#;
    assert!(auth.direct_route(&view(direct)).is_some());
    for row in [
        direct.replace("42", "43"),
        direct.replace("10.3.0.2", "10.3.0.3"),
        direct.replace("p2p", "relay(2)"),
        format!("{direct},{direct}"),
    ] {
        assert!(auth.direct_route(&view(&row)).is_none());
    }
}
