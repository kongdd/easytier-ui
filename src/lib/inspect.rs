//! Read-only EasyTier management queries and traffic measurements.
use crate::{Peer, Snapshot, parse_peers, query_json};
use serde::Deserialize;
use std::{io, net::SocketAddr, process::Command, time::Duration};

pub fn peers(cli: Command, rpc: SocketAddr) -> Option<Snapshot> {
    parse_peers(&query_json(cli, rpc, &["peer"])?)
}

#[derive(Deserialize)]
pub struct Credential {
    pub credential_id: String,
    pub peers: Vec<AuthorizedPeer>,
}

#[derive(Deserialize)]
pub struct AuthorizedPeer {
    pub peer_id: u32,
    pub hostname: String,
    pub ipv4: Option<String>,
    pub ipv6: Option<String>,
}

impl AuthorizedPeer {
    pub fn direct_route<'a>(&self, view: &'a Snapshot) -> Option<&'a Peer> {
        let mut routes = view.peers.iter().filter(|p| p.id == Some(self.peer_id));
        let route = routes.next()?;
        (routes.next().is_none()
            && route.cost == "p2p"
            && self.ipv4.as_ref().is_none_or(|ip| *ip == route.ip))
        .then_some(route)
    }
}

pub fn credentials(cli: Command, rpc: SocketAddr) -> io::Result<Vec<Credential>> {
    #[derive(Deserialize)]
    struct Response {
        credentials: Vec<Credential>,
    }
    let data = query_json(cli, rpc, &["credential", "peers"]).ok_or_else(|| {
        io::Error::other("无法查询授权；请指定保存凭证且支持 credential peers 的签发节点")
    })?;
    serde_json::from_slice::<Response>(&data)
        .map(|response| response.credentials)
        .map_err(|_| io::Error::other("无法识别授权列表；多实例时请指定实例"))
}

/// Upload and download in bytes per second. Missing counters are not zero traffic.
pub type Rates = (Option<f64>, Option<f64>);
pub type PeerRates = std::collections::HashMap<u32, Rates>;

/// Relayed peers share the next hop's counters; only direct tunnels are measurable.
pub(crate) fn link_rates(before: &Snapshot, after: &Snapshot, elapsed: Duration) -> PeerRates {
    let previous: std::collections::HashMap<_, _> =
        before.visible_peers().filter(|p| p.is_direct()).filter_map(|p| Some((p.id?, p))).collect();
    let mut rates = PeerRates::new();
    for peer in after.visible_peers().filter(|p| p.is_direct()) {
        let Some(id) = peer.id else { continue };
        let Some(old) = previous.get(&id) else { continue };
        let up = bytes_per_second(&old.upload, &peer.upload, elapsed);
        let down = bytes_per_second(&old.download, &peer.download, elapsed);
        if up.is_some() || down.is_some() {
            rates.insert(id, (up, down));
        }
    }
    rates
}

pub(crate) fn total_rates(rates: &PeerRates) -> Rates {
    let mut total = Rates::default();
    for &(up, down) in rates.values() {
        if let Some(n) = up {
            *total.0.get_or_insert(0.0) += n;
        }
        if let Some(n) = down {
            *total.1.get_or_insert(0.0) += n;
        }
    }
    total
}

/// Approximate B/s: upstream peer JSON already rounds the byte counters.
pub fn bytes_per_second(before: &str, after: &str, elapsed: Duration) -> Option<f64> {
    let delta = bytes(after)? - bytes(before)?;
    (delta >= 0.0 && !elapsed.is_zero()).then(|| delta / elapsed.as_secs_f64())
}

pub fn bytes(text: &str) -> Option<f64> {
    let mut parts = text.split_whitespace();
    let value = parts.next()?.parse::<f64>().ok()?;
    let scale = match parts.next().unwrap_or("B") {
        "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        "PB" => 1e15,
        _ => return None,
    };
    let bytes = value * scale;
    (bytes.is_finite() && bytes >= 0.0 && parts.next().is_none()).then_some(bytes)
}

#[cfg(test)]
#[path = "../../tests/inspect.rs"]
mod tests;
