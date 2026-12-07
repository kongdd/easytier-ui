use super::*;
use serde_json::json;

fn metric(src: &str, dst: &str, count: &str, method: &str) -> Value {
    json!({
        "name": "peer_rpc_errors",
        "value": count,
        "labels": {
            "src_peer_id": src,
            "dst_peer_id": dst,
            "service_name": "UdpHolePunchRpc",
            "method_name": method,
            "status": "error",
        }
    })
}

#[test]
fn joins_only_local_punch_errors_by_peer_id() {
    let mut other_service = metric("1", "4", "8", "<Nil>");
    other_service["labels"]["service_name"] = json!("DirectConnectorRpc");
    let mut other_metric = metric("4", "1", "7", "<Nil>");
    other_metric["name"] = json!("peer_rpc_duration_ms");
    let rows = [
        metric("2", "1", "2", "<Nil>"),
        metric("1", "2", "3", "select_punch_listener"),
        metric("1", "3", "1", "send_punch_packet_cone"),
        metric("8", "9", "9", "<Nil>"),
        metric("1", "1", "9", "<Nil>"),
        metric("1", "4", "0", "<Nil>"),
        other_service,
        other_metric,
    ];
    let failures = parse_stats(&serde_json::to_vec(&rows).unwrap(), 1).unwrap();
    assert_eq!(
        failures,
        BTreeMap::from([
            (2, PunchFailure { count: 5, unrecognized: 2 }),
            (3, PunchFailure { count: 1, unrecognized: 0 }),
        ])
    );
    assert!(parse_stats(b"{}", 1).is_none());
}
