//! RustDesk direct-IP handoff. EasyTier never accepts or authorizes sessions.
#[cfg(all(feature = "gui", any(windows, target_os = "macos")))]
mod direct_ip;
#[cfg(all(feature = "gui", windows))]
pub use direct_ip::run_windows_direct_ip_helper;
#[cfg(all(feature = "gui", any(windows, target_os = "macos")))]
pub use direct_ip::{read_direct_ip, saved_direct_ip, set_direct_ip};
#[cfg(any(test, all(feature = "gui", any(windows, target_os = "macos"))))]
pub mod invite;

use crate::{
    Peer, Snapshot,
    connection::{Connection, Status},
    profile::ProfileInfo,
};
use std::net::Ipv4Addr;

#[cfg(all(feature = "gui", any(windows, target_os = "macos")))]
use std::{
    env, io,
    path::PathBuf,
    process::{Command, Stdio},
};

pub fn ready(connection: &Connection, profile: Option<&ProfileInfo>) -> bool {
    connection.status() == Status::Running
        && !connection.refresh_failed()
        && profile.is_some_and(ProfileInfo::uses_tun)
}

/// The VPN address must be usable and must not belong to another node.
pub fn local_ip(view: &Snapshot) -> Option<Ipv4Addr> {
    if view.local_ipv4_conflict().is_some() {
        return None;
    }
    address(view.local()?)
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct Targets {
    local: Ipv4Addr,
    peer: Ipv4Addr,
}

impl Targets {
    /// `peer` is the row from `view` the user selected.
    pub fn for_peer(view: &Snapshot, peer: &Peer) -> Option<Self> {
        let local = local_ip(view)?;
        let peer_ip = address(peer)?;
        (!peer.is_local() && view.has_route_to(peer_ip)).then_some(Self { local, peer: peer_ip })
    }

    pub fn peer_ip(self) -> Ipv4Addr {
        self.peer
    }

    pub fn invitation(self) -> String {
        format!(
            "邀请你通过 RustDesk 控制我的桌面。请先加入同一 EasyTier 网络，再在 RustDesk 输入 {}；我会在本机确认。\nCLI：rustdesk {} --request-approval",
            self.local,
            connect_args(self.local).join(" "),
        )
    }

    #[cfg(all(feature = "gui", any(windows, target_os = "macos")))]
    pub fn connect(self) -> io::Result<()> {
        self.launch(false)
    }

    #[cfg(all(feature = "gui", any(windows, target_os = "macos")))]
    pub fn request_approval(self) -> io::Result<()> {
        self.launch(true)
    }

    #[cfg(all(feature = "gui", any(windows, target_os = "macos")))]
    fn launch(self, approval_only: bool) -> io::Result<()> {
        let mut cmd = Command::new(executable()?);
        cmd.args(connect_args(self.peer));
        if approval_only {
            cmd.arg("--request-approval");
        }
        let mut child =
            cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

fn address(peer: &Peer) -> Option<Ipv4Addr> {
    let ip = peer.ipv4()?;
    (!ip.is_unspecified()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_multicast()
        && !ip.is_broadcast())
    .then_some(ip)
}

fn connect_args(ip: Ipv4Addr) -> [String; 2] {
    ["--connect".into(), ip.to_string()]
}

#[cfg(all(feature = "gui", any(windows, target_os = "macos")))]
fn executable() -> io::Result<PathBuf> {
    if let Some(path) = env::var_os("RUSTDESK_BIN").map(PathBuf::from) {
        if path.is_absolute() && path.is_file() {
            return Ok(path);
        }
        return Err(io::Error::other("RUSTDESK_BIN 必须指向 RustDesk 可执行文件的绝对路径"));
    }
    default_paths().find(|path| path.is_absolute() && path.is_file()).ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "未找到 RustDesk，请安装或设置 RUSTDESK_BIN")
    })
}

#[cfg(all(feature = "gui", target_os = "macos"))]
fn default_paths() -> impl Iterator<Item = PathBuf> {
    [Some(PathBuf::from("/Applications")), env::home_dir().map(|home| home.join("Applications"))]
        .into_iter()
        .flatten()
        .map(|dir| dir.join("RustDesk.app/Contents/MacOS/RustDesk"))
}

#[cfg(all(feature = "gui", windows))]
fn default_paths() -> impl Iterator<Item = PathBuf> {
    ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(env::var_os)
        .map(|dir| PathBuf::from(dir).join("RustDesk").join("RustDesk.exe"))
}

#[cfg(test)]
#[path = "../../tests/remote.rs"]
mod tests;
