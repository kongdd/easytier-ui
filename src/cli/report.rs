use easytier_ui::{
    Snapshot,
    connection::{Connection, PunchFailure, Status},
    inspect::{self, AuthorizedPeer},
};
use std::{
    fmt::Write,
    io,
    net::SocketAddr,
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn cell(value: &str) -> String {
    let text = value.trim().replace(char::is_control, "?");
    if text.is_empty() { "-".into() } else { text }
}

pub fn status(connection: &Connection, p2p: bool) -> String {
    let state = match connection.status() {
        Status::Checking => "检查配置中",
        Status::Authorizing => "等待系统授权",
        Status::Running if connection.refresh_failed() => "核心运行中，暂无法查询节点",
        Status::Running => match connection.snapshot() {
            Some(s) if s.joined() => "已加入组网",
            Some(_) => "等待远端节点",
            None => "等待核心就绪",
        },
        Status::Retrying => "重试中",
        Status::Stopped => "未登录",
    };
    let mut output = format!("{state}\n");
    if p2p {
        output.push_str("P2P 优先；直连未建立时保留中继，核心继续尝试符合条件的节点。\n");
    }
    if let Some(view) = connection.snapshot().filter(|_| !connection.refresh_failed()) {
        let failures: std::collections::BTreeMap<_, _> =
            connection.punch_failures().map(|(id, _, failure)| (id, failure)).collect();
        output.push_str("HOSTNAME\tIP\tROUTE\tPROTOCOL\tNAT\tUDP_RPC_ERRORS\tUNKNOWN_METHOD\n");
        for p in &view.peers {
            let failure = p.id.and_then(|id| failures.get(&id)).copied();
            let count = |field: fn(&PunchFailure) -> u64| {
                failure.map_or("-".into(), |err| field(err).to_string())
            };
            writeln!(
                output,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                cell(&p.hostname),
                cell(&p.ip),
                cell(&p.cost),
                cell(&p.protocol),
                cell(&p.nat),
                count(PunchFailure::count),
                count(PunchFailure::unrecognized)
            )
            .unwrap();
        }
    }
    output
}

pub fn auth(rpc: SocketAddr, selector: Option<(&str, &str)>) -> io::Result<()> {
    let cli = super::component("easytier-cli")?.canonicalize()?;
    let command = || {
        let mut cmd = Command::new(&cli);
        if let Some((flag, value)) = selector {
            cmd.arg(format!("{flag}={value}"));
        }
        cmd
    };
    let credentials = inspect::credentials(command(), rpc)?;
    let (before, after, elapsed) = if credentials.iter().any(|c| !c.peers.is_empty()) {
        let start = Instant::now();
        let before = inspect::peers(command(), rpc);
        let sampled = start + start.elapsed() / 2;
        thread::sleep(Duration::from_secs(1));
        let start = Instant::now();
        let after = inspect::peers(command(), rpc);
        let elapsed = start - sampled + start.elapsed() / 2;
        (before, after, elapsed)
    } else {
        (None, None, Duration::ZERO)
    };
    println!("CREDENTIAL\tHOSTNAME\tIP\tLATENCY(ms)\tLOSS\tTX(B/s)\tRX(B/s)");
    for c in credentials {
        if c.peers.is_empty() {
            println!("{}\t-\t-\t-\t-\t-\t-", cell(&c.credential_id));
        }
        for p in &c.peers {
            auth_row(&c.credential_id, p, before.as_ref(), after.as_ref(), elapsed);
        }
    }
    println!("只显示签发节点可核实的直连设备；空行项不代表离线。速率为采样估算。");
    Ok(())
}

fn auth_row(
    id: &str,
    peer: &AuthorizedPeer,
    before: Option<&Snapshot>,
    after: Option<&Snapshot>,
    elapsed: Duration,
) {
    let old = before.and_then(|view| peer.direct_route(view));
    let new = after.and_then(|view| peer.direct_route(view));
    let rate = |field: fn(&easytier_ui::Peer) -> &str| {
        old.zip(new)
            .filter(|(a, b)| a.ip == b.ip && a.hostname == b.hostname && a.protocol == b.protocol)
            .and_then(|(a, b)| inspect::bytes_per_second(field(a), field(b), elapsed))
            .map_or("-".into(), |bps| format!("{bps:.0}"))
    };
    let ip = peer.ipv4.iter().chain(&peer.ipv6).cloned().collect::<Vec<_>>().join(",");
    println!(
        "{}\t{}\t{}\t{}\t{}\t{}\t{}",
        cell(id),
        cell(&peer.hostname),
        cell(&ip),
        cell(new.map_or("-", |p| &p.latency)),
        cell(new.map_or("-", |p| &p.loss)),
        rate(|p| &p.upload),
        rate(|p| &p.download)
    );
}
