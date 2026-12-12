//! A session owns one background poller, independent of window redraws.
use super::{Launch, Wake, desktop_command, punch};
use crate::{
    Peer, Snapshot,
    inspect::{self, PeerRates, Rates},
    parse_peers, query_json,
};
use std::{
    io,
    net::Ipv4Addr,
    path::Path,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant, SystemTime},
};

const CONFLICT_GRACE: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Refresh {
    #[default]
    Idle,
    Pending,
    Finished {
        at: Instant,
        success: bool,
    },
}

#[derive(Clone, Default)]
pub(super) struct Sample {
    pub manual: Refresh,
    pub joined_at: Option<(SystemTime, Instant)>,
    pub rates: Rates,
    pub peer_rates: Arc<PeerRates>,
    sampled_at: Option<Instant>,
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
        let rates_changed = self.update_rates(snapshot.as_ref(), now);
        let failed = snapshot.is_none();
        let snapshot = snapshot.filter(|next| Some(next) != self.snapshot.as_deref());
        let punches = punches.filter(|next| next != self.punches.as_ref());
        let changed = rates_changed
            || conflict_changed
            || failed != self.failed
            || snapshot.is_some()
            || punches.is_some();
        self.failed = failed;
        if let Some(snapshot) = snapshot {
            if snapshot.joined() {
                self.joined_at.get_or_insert_with(|| (SystemTime::now(), now));
            } else {
                self.joined_at = None;
            }
            self.snapshot = Some(Arc::new(snapshot));
        }
        if let Some(punches) = punches {
            self.punches = Arc::new(punches);
        }
        changed
    }

    fn update_rates(&mut self, next: Option<&Snapshot>, now: Instant) -> bool {
        let rates = match (self.snapshot.as_deref(), self.sampled_at, next) {
            (Some(before), Some(at), Some(after)) => {
                inspect::link_rates(before, after, now.duration_since(at))
            }
            _ => PeerRates::new(),
        };
        self.sampled_at = next.map(|_| now);
        if *self.peer_rates == rates {
            return false;
        }
        self.rates = inspect::total_rates(&rates);
        self.peer_rates = Arc::new(rates);
        true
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
            let mut manual = false;
            loop {
                let snapshot = query(&["peer"]).and_then(|data| parse_peers(&data));
                let now = Instant::now();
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
                let mut current = sample.lock().unwrap();
                let changed = current.update(snapshot, punches, now);
                if manual {
                    current.manual =
                        Refresh::Finished { at: Instant::now(), success: !current.failed };
                }
                drop(current);
                drop(sample);
                if (changed || manual)
                    && let Some(wake) = &wake
                {
                    wake();
                }
                manual = match requests.recv_timeout(Duration::from_secs(1)) {
                    Ok(()) => true,
                    Err(mpsc::RecvTimeoutError::Timeout) => false,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };
            }
        })?;
        Ok(Self { refresh, sample })
    }

    pub fn sample(&self) -> Sample {
        self.sample.lock().unwrap().clone()
    }

    pub fn refresh_now(&self) {
        let mut sample = self.sample.lock().unwrap();
        if sample.manual != Refresh::Pending && self.refresh.try_send(()).is_ok() {
            sample.manual = Refresh::Pending;
        }
    }
}

#[cfg(test)]
#[path = "../../tests/peer_monitor.rs"]
mod tests;
