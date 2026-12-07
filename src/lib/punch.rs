//! Per-peer UDP punching errors from the local core's session counters.
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PunchFailure {
    pub count: u64,
    pub unrecognized: u64,
}

pub(super) type Failures = BTreeMap<u32, PunchFailure>;

pub(super) fn parse_stats(bytes: &[u8], local_id: u32) -> Option<Failures> {
    let rows: Vec<Value> = serde_json::from_slice(bytes).ok()?;
    let mut failures = Failures::new();
    for row in &rows {
        let Some((peer, count, unrecognized)) = error_sample(row, local_id) else {
            continue;
        };
        let entry = failures.entry(peer).or_default();
        entry.count = entry.count.saturating_add(count);
        if unrecognized {
            entry.unrecognized = entry.unrecognized.saturating_add(count);
        }
    }
    Some(failures)
}

fn error_sample(row: &Value, local_id: u32) -> Option<(u32, u64, bool)> {
    let label = |key: &str| row.get("labels")?.get(key)?.as_str();
    if row.get("name")?.as_str()? != "peer_rpc_errors"
        || label("service_name")? != "UdpHolePunchRpc"
        || label("status")? != "error"
    {
        return None;
    }
    let src: u32 = label("src_peer_id")?.parse().ok()?;
    let dst: u32 = label("dst_peer_id")?.parse().ok()?;
    let peer = match (src == local_id, dst == local_id) {
        (true, false) => dst,
        (false, true) => src,
        _ => return None,
    };
    let count: u64 = row.get("value")?.as_str()?.parse().ok()?;
    (count > 0).then(|| (peer, count, label("method_name") == Some("<Nil>")))
}

#[cfg(test)]
#[path = "../../tests/punch.rs"]
mod tests;
