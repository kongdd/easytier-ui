//! Per-peer UDP punching errors from the local core's session counters.
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PunchFailure {
    pub errors: BTreeMap<PunchError, u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PunchError {
    pub method: String,
    pub reason: String,
}

impl PunchFailure {
    pub fn count(&self) -> u64 {
        self.errors.values().copied().fold(0, u64::saturating_add)
    }

    pub fn unrecognized(&self) -> u64 {
        self.errors
            .iter()
            .filter(|(error, _)| error.method == "<Nil>")
            .map(|(_, count)| *count)
            .fold(0, u64::saturating_add)
    }
}

pub(super) type Failures = BTreeMap<u32, PunchFailure>;

pub(super) fn parse_stats(bytes: &[u8], local_id: u32) -> Option<Failures> {
    let rows: Vec<Value> = serde_json::from_slice(bytes).ok()?;
    let mut failures = Failures::new();
    for row in &rows {
        if let Some((peer, error, count)) = error_sample(row, local_id) {
            let total = failures.entry(peer).or_default().errors.entry(error).or_default();
            *total = total.saturating_add(count);
        }
    }
    Some(failures)
}

fn error_sample(row: &Value, local_id: u32) -> Option<(u32, PunchError, u64)> {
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
    (count > 0).then(|| {
        let error = PunchError {
            method: label("method_name").unwrap_or_default().to_owned(),
            reason: label("error_type").unwrap_or_default().to_owned(),
        };
        (peer, error, count)
    })
}

#[cfg(test)]
#[path = "../../tests/punch.rs"]
mod tests;
