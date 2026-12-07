//! Socket-activated TUN service. A connection lives only while its GUI lease is open.
use super::{DirectChild, Launch, checked_hostname, install};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Read, Seek, Write},
    net::{Ipv4Addr, SocketAddr},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::net::{UnixListener, UnixStream},
    },
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const DIR: &str = "/Library/PrivilegedHelperTools/org.course-assistant.easytier-ui";
const LIMIT: usize = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
const READY: u8 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    profile: String,
    hostname: String,
    rpc: SocketAddr,
    instance: String,
}

impl Request {
    fn read(stream: &mut UnixStream) -> io::Result<Self> {
        let mut size = [0; 4];
        stream.read_exact(&mut size)?;
        let size = u32::from_be_bytes(size) as usize;
        if size > LIMIT {
            return Err(io::Error::other("特权助手请求过大"));
        }
        let mut body = vec![0; size];
        stream.read_exact(&mut body)?;
        serde_json::from_slice(&body).map_err(io::Error::other)
    }

    fn launch(&self) -> io::Result<Launch> {
        validate_profile(&self.profile)?;
        if self.rpc.ip() != Ipv4Addr::LOCALHOST || self.rpc.port() < 1024 {
            return Err(io::Error::other("特权助手 RPC 地址无效"));
        }
        if !self.instance.strip_prefix("ui-").is_some_and(|id| uuid::Uuid::try_parse(id).is_ok()) {
            return Err(io::Error::other("特权助手实例名无效"));
        }
        Ok(Launch {
            profile: "-".into(),
            hostname: checked_hostname(&self.hostname)?.into(),
            rpc: self.rpc,
            instance: self.instance.clone(),
        })
    }
}

fn validate_profile(profile: &str) -> io::Result<()> {
    let config =
        profile.parse::<toml::Table>().map_err(|_| io::Error::other("无法读取 EasyTier TOML"))?;
    // Only audited options of the bundled core. Never accept file paths or custom interface names.
    const KEYS: &[&str] = &[
        "hostname",
        "instance_name",
        "instance_id",
        "ipv4",
        "ipv6",
        "dhcp",
        "dhcpv6",
        "network_identity",
        "peer",
        "listeners",
        "mapped_listeners",
        "exit_nodes",
        "proxy_network",
        "vpn_portal_config",
        "routes",
        "socks5_proxy",
        "port_forward",
        "secure_mode",
        "flags",
        "acl",
        "tcp_whitelist",
        "udp_whitelist",
        "stun_servers",
        "tcp_stun_servers",
        "stun_servers_v6",
        "dns",
        "ipv6_public_addr_provider",
        "ipv6_public_addr_auto",
        "ipv6_public_addr_prefix",
    ];
    if let Some(key) = config.keys().find(|key| !KEYS.contains(&key.as_str())) {
        return Err(io::Error::other(format!("特权助手不支持配置项 {key}")));
    }
    if config
        .get("flags")
        .and_then(|v| v.get("dev_name"))
        .is_some_and(|name| name.as_str() != Some(""))
    {
        return Err(io::Error::other("特权助手不支持自定义 flags.dev_name"));
    }
    Ok(())
}

pub(super) enum AdminChild {
    Installing(DirectChild, Vec<u8>),
    Leased { stream: UnixStream, deadline: Instant, ready: bool },
}

impl AdminChild {
    pub(super) fn start(launch: &Launch, core: &Path) -> io::Result<Self> {
        let mut profile = String::new();
        fs::File::open(&launch.profile)?.take(LIMIT as u64 + 1).read_to_string(&mut profile)?;
        if profile.len() > LIMIT {
            return Err(io::Error::other("EasyTier 配置过大"));
        }
        let request = Request {
            profile,
            hostname: launch.hostname.clone(),
            rpc: launch.rpc,
            instance: launch.instance.clone(),
        };
        request.launch()?;
        let body = serde_json::to_vec(&request).map_err(io::Error::other)?;
        if body.len() > LIMIT {
            return Err(io::Error::other("EasyTier 配置过大"));
        }
        match UnixStream::connect(Path::new(DIR).join("lease")) {
            Ok(stream) => Self::lease(stream, &body),
            Err(err)
                if err.kind() == io::ErrorKind::NotFound && !Path::new(install::JOB).exists() =>
            {
                Ok(Self::Installing(DirectChild(install::start(core, uid())?), body))
            }
            Err(err) => Err(io::Error::other(format!("无法连接已安装的特权助手：{err}"))),
        }
    }

    fn lease(mut stream: UnixStream, body: &[u8]) -> io::Result<Self> {
        check_peer(&stream, 0)?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        stream.write_all(&(body.len() as u32).to_be_bytes())?;
        stream.write_all(body)?;
        stream.set_nonblocking(true)?;
        Ok(Self::Leased { stream, deadline: Instant::now() + TIMEOUT, ready: false })
    }

    pub(super) fn authorizing(&self) -> bool {
        !matches!(self, Self::Leased { ready: true, .. })
    }

    pub(super) fn poll(&mut self) -> io::Result<()> {
        match self {
            Self::Installing(child, body) => {
                let Some(status) = child.0.try_wait()? else { return Ok(()) };
                if !status.success() {
                    return Err(io::Error::other("已取消或无法安装 EasyTier 特权助手"));
                }
                *self = Self::lease(UnixStream::connect(Path::new(DIR).join("lease"))?, body)?;
                Ok(())
            }
            Self::Leased { stream, deadline, ready } => {
                let mut ack = [0];
                match stream.read(&mut ack) {
                    Ok(1) if !*ready && ack == [READY] => {
                        *ready = true;
                        Ok(())
                    }
                    Err(err)
                        if err.kind() == io::ErrorKind::WouldBlock
                            && (*ready || Instant::now() < *deadline) =>
                    {
                        Ok(())
                    }
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => Ok(()),
                    _ if *ready => Err(io::Error::other("EasyTier 核心已退出")),
                    _ => Err(io::Error::other("特权助手未能启动 EasyTier")),
                }
            }
        }
    }
}

fn run_session(mut stream: UnixStream, core: &Path) -> io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    let request = Request::read(&mut stream)?;
    let mut cmd = request.launch()?.command(core)?;
    let mut config = tempfile::tempfile()?;
    config.write_all(request.profile.as_bytes())?;
    config.rewind()?;
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .arg("--read-only-rpc")
        .stdin(Stdio::from(config));
    serve(stream, cmd)
}

fn serve(mut stream: UnixStream, mut core: Command) -> io::Result<()> {
    stream.set_nonblocking(true)?;
    if !matches!(stream.read(&mut [0]), Err(err) if err.kind() == io::ErrorKind::WouldBlock) {
        return Err(io::Error::other("特权助手租约已关闭"));
    }
    let mut child = DirectChild(core.spawn()?);
    stream.write_all(&[READY])?;
    loop {
        if child.0.try_wait()?.is_some() {
            return Ok(());
        }
        match stream.read(&mut [0]) {
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(100))
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            _ => return stop_core(&mut child),
        }
    }
}

fn stop_core(child: &mut DirectChild) -> io::Result<()> {
    // Let EasyTier remove its routes and DNS settings before the kill-on-drop fallback.
    const SIGTERM: i32 = 15;
    if child.0.try_wait()?.is_none() {
        unsafe { kill(child.0.id() as i32, SIGTERM) };
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline && child.0.try_wait()?.is_none() {
            thread::sleep(Duration::from_millis(20));
        }
    }
    Ok(())
}

pub(super) fn is_admin() -> bool {
    uid() == 0
}

fn uid() -> u32 {
    // POSIX getpeereid and geteuid use Darwin's unsigned 32-bit uid_t.
    unsafe { geteuid() }
}

fn check_peer(stream: &UnixStream, expected: u32) -> io::Result<()> {
    let (mut uid, mut gid) = (0, 0);
    if unsafe { getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if uid != expected {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "特权助手对端身份无效"));
    }
    Ok(())
}

fn listener() -> io::Result<UnixListener> {
    let mut fds = std::ptr::null_mut();
    let mut count = 0;
    let err = unsafe { launch_activate_socket(c"Lease".as_ptr(), &mut fds, &mut count) };
    if err != 0 {
        return Err(io::Error::from_raw_os_error(err));
    }
    // On success launchd transfers the malloc'ed array and all descriptors to us.
    let mut sockets =
        (0..count).map(|i| unsafe { UnixListener::from_raw_fd(*fds.add(i)) }).collect::<Vec<_>>();
    unsafe { free(fds.cast()) };
    match sockets.len() {
        1 => sockets.pop().unwrap().try_clone(), // Don't inherit launchd's FD into the core.
        _ => Err(io::Error::other("特权助手监听套接字无效")),
    }
}

unsafe extern "C" {
    fn geteuid() -> u32;
    fn kill(pid: i32, signal: i32) -> i32;
    fn getpeereid(fd: i32, uid: *mut u32, gid: *mut u32) -> i32;
    fn launch_activate_socket(
        name: *const std::ffi::c_char,
        fd: *mut *mut i32,
        count: *mut usize,
    ) -> i32;
    fn free(ptr: *mut std::ffi::c_void);
}

#[doc(hidden)]
pub fn run_helper() -> io::Result<bool> {
    let mut args = env::args().skip(1);
    if args.next().as_deref() != Some("--tun-service") {
        return Ok(false);
    }
    let owner = args.next().and_then(|uid| uid.parse::<u32>().ok()).filter(|uid| *uid != 0);
    let Some(owner) = owner.filter(|_| is_admin() && args.next().is_none()) else {
        return Err(io::Error::other("特权助手启动参数无效"));
    };
    let core = Path::new(DIR).join("easytier-core");
    for stream in listener()?.incoming() {
        let stream = stream?;
        if check_peer(&stream, owner).is_ok() {
            let _ = run_session(stream, &core);
        }
    }
    Ok(true)
}

#[cfg(test)]
#[path = "../../tests/macos_authorization.rs"]
mod tests;
