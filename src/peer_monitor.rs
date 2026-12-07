//! A session owns one background poller, independent of window redraws.
use super::{Launch, Wake, desktop_command};
use crate::{Snapshot, parse_peers, query_peers};
use std::{
    io,
    path::Path,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

#[derive(Clone, Default)]
pub(super) struct Sample {
    pub snapshot: Option<Arc<Snapshot>>,
    pub failed: bool,
}

impl Sample {
    fn update(&mut self, snapshot: Option<Snapshot>) {
        self.failed = snapshot.is_none();
        if let Some(snapshot) = snapshot {
            self.snapshot = Some(Arc::new(snapshot));
        }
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
        thread::Builder::new()
            .name("easytier-peers".into())
            .spawn(move || {
                loop {
                    let snapshot = desktop_command(&cli).ok().and_then(|mut cmd| {
                        cmd.args(["-n", &instance]);
                        parse_peers(&query_peers(cmd, rpc)?)
                    });
                    let Some(sample) = shared.upgrade() else {
                        break;
                    };
                    sample.lock().unwrap().update(snapshot);
                    drop(sample);
                    if let Some(wake) = &wake {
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
