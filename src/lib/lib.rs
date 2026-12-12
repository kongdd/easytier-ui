pub mod classroom;
pub mod connection;
pub mod inspect;
#[cfg(feature = "gui")]
pub mod login;
pub mod profile;
pub mod remote;
#[cfg(feature = "gui")]
pub mod startup;

use std::fmt;
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

const TIMEOUT: Duration = Duration::from_secs(2);
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub id: Option<u32>,
    pub hostname: String,
    pub ip: String,
    pub cidr: String,
    pub cost: String,
    pub protocol: String,
    pub latency: String,
    pub upload: String,
    pub download: String,
    pub loss: String,
    pub nat: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub peers: Vec<Peer>,
}

impl Snapshot {
    pub fn local(&self) -> Option<&Peer> {
        let mut locals = self.peers.iter().filter(|peer| peer.is_local());
        let local = locals.next()?;
        locals.next().is_none().then_some(local)
    }

    pub fn has_route_to(&self, ip: Ipv4Addr) -> bool {
        let mut routes = self.peers.iter().filter(|p| p.ipv4() == Some(ip));
        routes.next().is_some_and(Peer::has_route) && routes.next().is_none()
    }

    /// The local IPv4 address, if a non-local route also advertises it.
    fn local_ipv4_conflict(&self) -> Option<Ipv4Addr> {
        self.local()?.ipv4().filter(|&ip| self.peers.iter().any(|p| p.advertises(ip)))
    }

    /// Show the local node first; keep conflicting claims only in the raw snapshot.
    pub fn visible_peers(&self) -> impl Iterator<Item = &Peer> {
        let local = self.local();
        let ip = local.and_then(Peer::ipv4);
        let remotes = self
            .peers
            .iter()
            .filter(move |p| !p.is_local() && ip.is_none_or(|ip| !p.advertises(ip)));
        local.into_iter().chain(remotes)
    }

    /// Visible nodes (including this host), direct routes and relayed routes.
    pub fn route_counts(&self) -> (usize, usize, usize) {
        let (mut nodes, mut direct, mut relay) = (0, 0, 0);
        for peer in self.visible_peers() {
            nodes += 1;
            direct += usize::from(peer.is_direct());
            relay += usize::from(peer.is_relay());
        }
        (nodes, direct, relay)
    }

    pub fn joined(&self) -> bool {
        self.visible_peers().any(Peer::has_route)
    }
}

/// Delay troubleshooting hints, never the loss of a previously verified connection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Link {
    NoSnapshot,
    AddressConflict,
    Alone,
    NoTeacher,
    NoReply,
    Connected,
}

impl Link {
    pub fn observe(
        view: Option<&Snapshot>,
        teacher: Ipv4Addr,
        probe: impl FnOnce() -> bool,
    ) -> Self {
        match view {
            None => Self::NoSnapshot,
            Some(s) if s.local_ipv4_conflict().is_some() => Self::AddressConflict,
            Some(s) if !s.joined() => Self::Alone,
            Some(s) if !s.has_route_to(teacher) => Self::NoTeacher,
            Some(_) if !probe() => Self::NoReply,
            Some(_) => Self::Connected,
        }
    }

    pub fn message(self, elapsed: Duration) -> &'static str {
        let overdue = elapsed >= Duration::from_secs(15);
        match self {
            Self::Connected => "已连接，课程网卡可达教师",
            Self::AddressConflict => "本机课程地址与其他节点冲突，请联系老师；不要手动更改 IP",
            Self::NoSnapshot if overdue => {
                "无法核实本机网络状态，请检查课程包内的 EasyTier 组件；仍在检测，可按 R 重试"
            }
            Self::Alone if overdue => {
                "未发现课程节点，请检查网络，并请教师确认课程入口可用；仍在检测，可按 R 重试"
            }
            Self::NoTeacher if overdue => {
                "没有唯一可用的教师路由，请教师确认已入网且课程地址无冲突；仍在检测，可按 R 重试"
            }
            Self::NoReply if overdue => {
                "教师路由可见，但课程网卡通信未验证；请教师检查路由和 ICMP 放行情况，勿关闭防火墙"
            }
            Self::NoSnapshot => "正在读取本机网络状态",
            Self::Alone => "正在连接，尚未发现其他课程节点",
            Self::NoTeacher | Self::NoReply => "已发现课程节点，尚未验证到教师的课程链路",
        }
    }
}

impl Peer {
    pub fn rounded_latency_ms(&self) -> Option<u64> {
        let ms = self.latency.parse::<f64>().ok()?;
        (ms.is_finite() && ms >= 0.0).then(|| ms.round() as u64)
    }

    pub fn is_local(&self) -> bool {
        self.cost.trim().eq_ignore_ascii_case("local")
    }

    fn has_route(&self) -> bool {
        self.route_hops().is_some()
    }

    pub fn is_direct(&self) -> bool {
        self.cost.trim() == "p2p"
    }

    /// Whether this peer is reached through a relay rather than directly.
    pub fn is_relay(&self) -> bool {
        self.route_hops().is_some_and(|n| n > 1)
    }

    pub fn route_hops(&self) -> Option<u32> {
        if self.is_direct() {
            return Some(1);
        }
        self.cost.trim().strip_prefix("relay(")?.strip_suffix(')')?.parse().ok().filter(|n| *n > 1)
    }

    fn advertises(&self, ip: Ipv4Addr) -> bool {
        !self.is_local() && self.ipv4() == Some(ip)
    }

    pub fn ipv4(&self) -> Option<Ipv4Addr> {
        self.ip.trim().split('/').next()?.parse().ok()
    }
}

impl fmt::Display for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "HOSTNAME IP COST PROTOCOL LATENCY UPLOAD DOWNLOAD LOSS NAT")?;
        for peer in &self.peers {
            writeln!(
                f,
                "{} {} {} {} {} {} {} {} {}",
                peer.hostname,
                peer.ip,
                peer.cost,
                peer.protocol,
                peer.latency,
                peer.upload,
                peer.download,
                peer.loss,
                peer.nat
            )?;
        }
        Ok(())
    }
}

fn field(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => "-".to_owned(),
    }
}

fn parse_peers(bytes: &[u8]) -> Option<Snapshot> {
    let json: Value = serde_json::from_slice(bytes).ok()?;
    let rows = json.as_array().or_else(|| json.get("peers")?.as_array())?;
    let mut peers = Vec::with_capacity(rows.len());
    for row in rows {
        if !row.is_object() {
            return None;
        }
        let mut ip = field(row, "ipv4");
        let mut cidr = field(row, "cidr");
        if ip == "-" || ip.is_empty() {
            ip.clone_from(&cidr);
        } else if cidr == "-" || cidr.is_empty() {
            cidr.clone_from(&ip);
        }
        peers.push(Peer {
            id: field(row, "id").parse().ok(),
            hostname: field(row, "hostname"),
            ip,
            cidr,
            cost: field(row, "cost"),
            protocol: field(row, "tunnel_proto"),
            latency: field(row, "lat_ms"),
            upload: field(row, "tx_bytes"),
            download: field(row, "rx_bytes"),
            loss: field(row, "loss_rate"),
            nat: field(row, "nat_type"),
            version: field(row, "version"),
        });
    }
    let view = Snapshot { peers };
    view.local()?;
    Some(view)
}

fn parse_snapshot(bytes: &[u8], expected_ip: Ipv4Addr) -> Option<Snapshot> {
    let view = parse_peers(bytes)?;
    (view.local()?.ipv4()? == expected_ip).then_some(view)
}

/// Query the CLI using a caller-configured command, accepting only the expected local node.
pub fn snapshot(cli: Command, rpc: SocketAddr, expected_ip: Ipv4Addr) -> Option<Snapshot> {
    parse_snapshot(&query_json(cli, rpc, &["peer"])?, expected_ip)
}

fn query_json(mut cli: Command, rpc: SocketAddr, args: &[&str]) -> Option<Vec<u8>> {
    let deadline = Instant::now() + TIMEOUT;
    let mut child = cli
        .arg("-p")
        .arg(rpc.to_string())
        .args(["-o", "json"])
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut output = Vec::new();
        let result = stdout.take(MAX_OUTPUT + 1).read_to_end(&mut output);
        let _ = tx.send(result.map(|_| output));
    });

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(
                    Duration::from_millis(10)
                        .min(deadline.saturating_duration_since(Instant::now())),
                );
            }
            _ => break None,
        }
    };
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    if !status?.success() {
        return None;
    }
    let output = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()?.ok()?;
    if output.len() as u64 > MAX_OUTPUT {
        return None;
    }
    Some(output)
}

#[cfg(test)]
#[path = "../../tests/monitor.rs"]
mod tests;
