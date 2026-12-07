//! EasyTier profile I/O, independent of the desktop.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Preselect a configuration only when the directory has one TOML file.
pub fn default_profile(dir: &Path) -> io::Result<Option<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let mut selected = None;
    for entry in entries {
        let path = entry?.path();
        let is_toml = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"));
        if is_toml && path.is_file() {
            if selected.is_some() {
                return Ok(None);
            }
            selected = Some(path);
        }
    }
    Ok(selected)
}

/// Copy a profile with proactive P2P while leaving relay available.
pub fn p2p_profile(path: &Path) -> io::Result<tempfile::NamedTempFile> {
    let mut config: toml::Table = fs::read_to_string(path)?
        .parse()
        .map_err(|_| io::Error::other("无法读取 EasyTier TOML"))?;
    let flags = config
        .entry("flags")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()))
        .as_table_mut()
        .ok_or_else(|| io::Error::other("flags 不是 TOML 表"))?;
    for flag in [
        "disable_p2p",
        "lazy_p2p",
        "p2p_only",
        "disable_udp_hole_punching",
        "disable_tcp_hole_punching",
    ] {
        flags.insert(flag.into(), false.into());
    }
    flags.insert("need_p2p".into(), true.into());
    let mut copy = tempfile::NamedTempFile::new()?;
    copy.write_all(config.to_string().as_bytes())?;
    Ok(copy)
}

#[derive(Default)]
pub struct Draft {
    pub hostname: String,
    pub network: String,
    pub password: String,
    pub peer: String,
}

impl Draft {
    pub fn complete(&self) -> bool {
        !self.network.trim().is_empty() && !self.password.is_empty() && !self.peer.trim().is_empty()
    }

    /// Create a new DHCP profile without replacing an existing file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if !self.complete() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "必填项不能为空",
            ));
        }
        let hostname = checked_hostname(&self.hostname)?;
        let config = toml::to_string(&Config {
            hostname,
            dhcp: true,
            network_identity: Identity {
                network_name: self.network.trim(),
                network_secret: &self.password,
            },
            peer: [Peer {
                uri: self.peer.trim(),
            }],
        })
        .map_err(|_| io::Error::other("无法生成 TOML"))?;
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(config.as_bytes())?;
        file.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(())
    }
}

#[derive(Serialize)]
struct Config<'a> {
    #[serde(skip_serializing_if = "str::is_empty")]
    hostname: &'a str,
    dhcp: bool,
    network_identity: Identity<'a>,
    peer: [Peer<'a>; 1],
}

#[derive(Serialize)]
struct Identity<'a> {
    network_name: &'a str,
    network_secret: &'a str,
}

#[derive(Serialize)]
struct Peer<'a> {
    uri: &'a str,
}

#[derive(Deserialize)]
struct Network {
    network_name: Option<String>,
}

#[derive(Deserialize)]
struct Flags {
    #[serde(default)]
    no_tun: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Dhcp {
    Enabled(bool),
    Pool(String),
}

#[derive(Deserialize)]
pub struct ProfileInfo {
    pub hostname: Option<String>,
    network_identity: Option<Network>,
    flags: Option<Flags>,
    ipv4: Option<String>,
    ipv6: Option<String>,
    dhcp: Option<Dhcp>,
}

impl ProfileInfo {
    pub fn read(path: &Path) -> io::Result<Self> {
        if !path.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "请选择 TOML 文件",
            ));
        }
        toml::from_str(&fs::read_to_string(path)?)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "无法读取 EasyTier TOML"))
    }

    pub fn uses_tun(&self) -> bool {
        if self.flags.as_ref().is_some_and(|flags| flags.no_tun) {
            return false;
        }
        self.ipv4.iter().chain(&self.ipv6).any(|ip| !ip.is_empty())
            || match &self.dhcp {
                Some(Dhcp::Enabled(enabled)) => *enabled,
                Some(Dhcp::Pool(cidr)) => !cidr.is_empty(),
                None => false,
            }
    }

    pub fn network(&self) -> &str {
        self.network_identity
            .as_ref()
            .and_then(|identity| identity.network_name.as_deref())
            .unwrap_or("default")
    }
}

pub(crate) fn checked_hostname(hostname: &str) -> io::Result<&str> {
    let hostname = hostname.trim();
    if hostname.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "主机名不能包含控制字符",
        ));
    }
    Ok(hostname)
}

pub fn system_hostname() -> String {
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(unix)]
    let name = std::process::Command::new("/bin/hostname")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok());
    #[cfg(not(any(unix, windows)))]
    let name: Option<String> = None;
    name.and_then(|name| checked_hostname(&name).ok().map(str::to_owned))
        .unwrap_or_default()
}
