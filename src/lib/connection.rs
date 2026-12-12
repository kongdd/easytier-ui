//! Foreground core lifecycle and read-only peer polling, independent of the UI.
use crate::{Peer, Snapshot, profile::checked_hostname};
use monitor::{Monitor, Sample};
use std::{
    env, fs, io,
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

#[path = "peer_monitor.rs"]
mod monitor;
#[path = "punch.rs"]
mod punch;
pub use monitor::Refresh;
pub use punch::{PunchError, PunchFailure};

type Wake = Arc<dyn Fn() + Send + Sync>;

#[cfg(target_os = "macos")]
#[path = "macos_install.rs"]
mod install;
#[cfg(target_os = "macos")]
#[path = "macos_authorization.rs"]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::run_helper as run_macos_helper;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Stopped,
    Checking,
    Authorizing,
    Running,
    Retrying,
}

pub struct Connection {
    core: PathBuf,
    cli: PathBuf,
    active: Option<Active>,
    retry: Option<Retry>,
    wake: Option<Wake>,
}

struct Active {
    monitor: Option<Monitor>,
    core: Core,
    launch: Launch,
    sample: Sample,
    check_deadline: Option<Instant>,
}

struct Retry {
    launch: Launch,
    deadline: Instant,
}

impl Retry {
    fn waiting_for_exit(&self) -> io::Result<bool> {
        match TcpStream::connect_timeout(&self.launch.rpc, Duration::from_millis(5)) {
            Err(err) if err.kind() == io::ErrorKind::ConnectionRefused => Ok(false),
            _ if Instant::now() >= self.deadline => {
                Err(io::Error::new(io::ErrorKind::TimedOut, "旧 EasyTier 实例未退出"))
            }
            _ => Ok(true),
        }
    }
}

struct Launch {
    profile: PathBuf,
    hostname: String,
    rpc: SocketAddr,
    instance: String,
}

impl Launch {
    fn new(profile: PathBuf, hostname: &str) -> io::Result<Self> {
        let hostname = checked_hostname(hostname)?.to_owned();
        let rpc = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?;
        // The port can be reused after release; the CLI must also match our instance.
        Ok(Self { profile, hostname, rpc, instance: format!("ui-{}", uuid::Uuid::new_v4()) })
    }

    fn command(&self, core: &Path) -> io::Result<Command> {
        let mut cmd = desktop_command(core)?;
        cmd.arg("--config-file")
            .arg(&self.profile)
            .args(["--rpc-portal", &self.rpc.to_string()])
            .args(["--instance-name", &self.instance, "--disable-env-parsing"]);
        if !self.hostname.is_empty() {
            cmd.arg(format!("--hostname={}", self.hostname));
        }
        Ok(cmd)
    }

    fn start(&self, core: &Path) -> io::Result<Core> {
        #[cfg(target_os = "macos")]
        if crate::profile::ProfileInfo::read(&self.profile)?.uses_tun() && !macos::is_admin() {
            return macos::AdminChild::start(self, core).map(Core::Admin);
        }
        self.command(core)?.spawn().map(Core::direct)
    }
}

enum Core {
    Direct(DirectChild),
    #[cfg(target_os = "macos")]
    Admin(macos::AdminChild),
}

impl Core {
    fn direct(child: Child) -> Self {
        Self::Direct(DirectChild(child))
    }

    fn poll(&mut self) -> io::Result<Option<ExitStatus>> {
        match self {
            Self::Direct(child) => child.0.try_wait(),
            #[cfg(target_os = "macos")]
            Self::Admin(child) => child.poll().map(|()| None),
        }
    }

    fn authorizing(&self) -> bool {
        match self {
            Self::Direct(_) => false,
            #[cfg(target_os = "macos")]
            Self::Admin(child) => child.authorizing(),
        }
    }
}

struct DirectChild(Child);

impl Drop for DirectChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

impl Connection {
    pub fn new(core: PathBuf) -> Self {
        let cli = core.with_file_name(format!("easytier-cli{}", env::consts::EXE_SUFFIX));
        Self { core, cli, active: None, retry: None, wake: None }
    }

    pub fn with_wake(mut self, wake: impl Fn() + Send + Sync + 'static) -> Self {
        self.wake = Some(Arc::new(wake));
        self
    }

    pub fn missing_component(&self) -> Option<&'static str> {
        [(&self.core, "easytier-core"), (&self.cli, "easytier-cli")]
            .into_iter()
            .find_map(|(path, name)| (!path.is_file()).then_some(name))
    }

    /// Last successful sample from the current session, even if a refresh failed.
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.active.as_ref()?.sample.snapshot.as_deref()
    }

    /// Wall-clock start and monotonic elapsed time since a remote route became available.
    pub fn connection_time(&self) -> Option<(SystemTime, Duration)> {
        let (start, since) = self.active.as_ref()?.sample.joined_at?;
        Some((start, since.elapsed()))
    }

    /// Estimated upload and download in bytes per second across direct tunnels.
    pub fn transfer_rates(&self) -> crate::inspect::Rates {
        self.active.as_ref().map(|active| active.sample.rates).unwrap_or_default()
    }

    pub fn peer_rates(&self) -> Option<&crate::inspect::PeerRates> {
        Some(&self.active.as_ref()?.sample.peer_rates)
    }

    /// Only report conflicts that persist across fresh samples.
    pub fn persistent_local_ipv4_conflict(&self) -> Option<Ipv4Addr> {
        self.active.as_ref()?.sample.persistent_conflict
    }

    pub fn refresh_failed(&self) -> bool {
        self.active.as_ref().is_some_and(|active| active.sample.failed)
    }

    pub fn manual_refresh(&self) -> Refresh {
        self.active.as_ref().map_or(Refresh::Idle, |active| active.sample.manual)
    }

    /// Wake the poller; coalesce clicks until the requested query completes.
    pub fn refresh_now(&self) {
        if let Some(monitor) = self.active.as_ref().and_then(|active| active.monitor.as_ref()) {
            monitor.refresh_now();
        }
    }

    pub fn punch_failures(&self) -> impl Iterator<Item = (u32, &Peer, &PunchFailure)> {
        self.active.iter().flat_map(|active| active.sample.punch_failures())
    }

    /// This core version has no per-peer retry API; restart only this session.
    pub fn retry_punch(&mut self, peer_id: u32) -> io::Result<()> {
        if self.status() != Status::Running
            || !self.punch_failures().any(|(id, _, _)| id == peer_id)
        {
            return Err(io::Error::other("没有可重试的打洞错误"));
        }
        let Active { launch, .. } = self.active.take().unwrap();
        self.retry = Some(Retry { launch, deadline: Instant::now() + Duration::from_secs(5) });
        Ok(())
    }

    pub fn rpc_target(&self) -> Option<(SocketAddr, &str)> {
        let launch = &self.active.as_ref()?.launch;
        (self.status() == Status::Running).then_some((launch.rpc, &launch.instance))
    }

    pub fn status(&self) -> Status {
        match &self.active {
            None if self.retry.is_some() => Status::Retrying,
            None => Status::Stopped,
            Some(active) if active.check_deadline.is_some() => Status::Checking,
            Some(active) if active.core.authorizing() => Status::Authorizing,
            Some(_) => Status::Running,
        }
    }

    pub fn connect(&mut self, profile: &Path, hostname: &str) -> io::Result<()> {
        if self.status() != Status::Stopped {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "已有连接任务"));
        }
        let profile = fs::canonicalize(profile)?;
        if !profile.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "请选择 TOML 文件"));
        }
        if let Some(name) = self.missing_component() {
            return Err(io::Error::new(io::ErrorKind::NotFound, format!("缺少 {name}")));
        }
        let launch = Launch::new(profile, hostname)?;
        let child = launch.command(&self.core)?.arg("--check-config").spawn()?;
        self.active = Some(Active {
            monitor: None,
            core: Core::direct(child),
            launch,
            sample: Sample::default(),
            check_deadline: Some(Instant::now() + Duration::from_secs(10)),
        });
        Ok(())
    }

    /// Advance validation and observe exit without waiting on a running process.
    pub fn poll(&mut self) -> io::Result<()> {
        if let Some(retry) = self.retry.take() {
            if retry.waiting_for_exit()? {
                self.retry = Some(retry);
                return Ok(());
            }
            return self.connect(&retry.launch.profile, &retry.launch.hostname);
        }
        let Some(mut active) = self.active.take() else {
            return Ok(());
        };
        let exit = active.core.poll()?;
        match (active.check_deadline, exit) {
            (Some(_), Some(status)) if status.success() => {
                active.core = active.launch.start(&self.core)?;
                active.check_deadline = None;
            }
            (Some(_), Some(_)) => return Err(io::Error::other("EasyTier 未通过 TOML 检查")),
            (Some(deadline), None) if Instant::now() >= deadline => {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "检查 TOML 超时"));
            }
            (None, Some(status)) => {
                return Err(io::Error::other(format!("EasyTier 已退出（{status}）")));
            }
            _ => {}
        }
        if active.check_deadline.is_none() && !active.core.authorizing() {
            if active.monitor.is_none() {
                active.monitor =
                    Some(Monitor::start(&self.cli, &active.launch, self.wake.clone())?);
            }
            if let Some(monitor) = &active.monitor {
                active.sample = monitor.sample();
            }
        }
        self.active = Some(active);
        Ok(())
    }

    pub fn disconnect(&mut self) {
        self.active = None;
        self.retry = None;
    }
}

fn desktop_command(path: &Path) -> io::Result<Command> {
    let mut cmd = Command::new(fs::canonicalize(path)?);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    for (key, _) in env::vars_os() {
        if key.to_string_lossy().get(..3).is_some_and(|p| p.eq_ignore_ascii_case("ET_")) {
            cmd.env_remove(key);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(cmd)
}
