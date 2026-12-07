//! A session owns one background poller, independent of window redraws.
use super::{Launch, Wake, desktop_command, punch};
use crate::{Peer, Snapshot, parse_peers, query_json};
use std::{
    io,
    net::Ipv4Addr,
    path::Path,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

const CONFLICT_GRACE: Duration = Duration::from_secs(15);

#[derive(Clone, Default)]
pub(super) struct Sample {
    pub snapshot: Option<Arc<Snapshot>>,
    pub failed: bool,
    pub persistent_conflict: Option<Ipv4Addr>,
    conflict_since: Option<(Ipv4Addr, Instant)>,
    punches: Arc<punch::Failures>,
}

impl Sample {
    fn update(
        &mut self,
        snapshot: Option<Snapshot>,
        punches: Option<punch::Failures>,
        now: Instant,
    ) -> bool {
        let conflict = snapshot.as_ref().and_then(Snapshot::local_ipv4_conflict);
        let conflict_changed = self.update_conflict(conflict, now);
        let failed = snapshot.is_none();
        let snapshot = snapshot.filter(|next| Some(next) != self.snapshot.as_deref());
        let punches = punches.filter(|next| next != self.punches.as_ref());
        let changed =
            conflict_changed || failed != self.failed || snapshot.is_some() || punches.is_some();
        self.failed = failed;
        if let Some(snapshot) = snapshot {
            self.snapshot = Some(Arc::new(snapshot));
        }
        if let Some(punches) = punches {
            self.punches = Arc::new(punches);
        }
        changed
    }

    fn update_conflict(&mut self, ip: Option<Ipv4Addr>, now: Instant) -> bool {
        self.conflict_since = ip.map(|ip| {
            self.conflict_since.filter(|&(previous, _)| previous == ip).unwrap_or((ip, now))
        });
        let confirmed = self
            .conflict_since
            .filter(|&(_, since)| now.duration_since(since) >= CONFLICT_GRACE)
            .map(|(ip, _)| ip);
        std::mem::replace(&mut self.persistent_conflict, confirmed) != confirmed
    }

    pub(super) fn punch_failures(
        &self,
    ) -> impl Iterator<Item = (u32, &Peer, &punch::PunchFailure)> {
        self.snapshot.iter().flat_map(|view| view.visible_peers()).filter_map(|peer| {
            if self.failed || !peer.is_relay() {
                return None;
            }
            let id = peer.id?;
            Some((id, peer, self.punches.get(&id)?))
        })
    }
}

pub(super) struct Monitor {
    refresh: mpsc::SyncSender<()>,
    sample: Arc<Mutex<Sample>>,
}

impl Monitor {
    pub fn start(cli: &Path, launch: &Launch, wake: Option<Wake>) -> io::Result<Self> {
        let (refresh, requests) = mpsc::sync_channel(1);
        let sample = Arc::new(Mutex::new(Sample::default()));
        let shared = Arc::downgrade(&sample);
        let (cli, rpc, instance) = (cli.to_owned(), launch.rpc, launch.instance.clone());
        thread::Builder::new().name("easytier-peers".into()).spawn(move || {
            let query = |args: &[&str]| {
                let mut cmd = desktop_command(&cli).ok()?;
                cmd.args(["-n", &instance]);
                query_json(cmd, rpc, args)
            };
            let mut next_stats = Instant::now();
            loop {
                let snapshot = query(&["peer"]).and_then(|data| parse_peers(&data));
                let punches = snapshot.as_ref().and_then(|view| {
                    let local_id = view.local()?.id?;
                    if Instant::now() < next_stats || !view.visible_peers().any(Peer::is_relay) {
                        return None;
                    }
                    next_stats = Instant::now() + Duration::from_secs(5);
                    punch::parse_stats(&query(&["stats", "show"])?, local_id)
                });
                let Some(sample) = shared.upgrade() else {
                    break;
                };
                let changed = sample.lock().unwrap().update(snapshot, punches, Instant::now());
                drop(sample);
                if changed && let Some(wake) = &wake {
                    wake();
                }
                if requests.recv_timeout(Duration::from_secs(1))
                    == Err(mpsc::RecvTimeoutError::Disconnected)
                {
                    break;
                }
            }
        })?;
        Ok(Self { refresh, sample })
    }

    pub fn sample(&self) -> Sample {
        self.sample.lock().unwrap().clone()
    }

    pub fn refresh_now(&self) {
        let _ = self.refresh.try_send(());
    }
}

#[cfg(test)]
#[path = "../../tests/peer_monitor.rs"]
mod tests;
