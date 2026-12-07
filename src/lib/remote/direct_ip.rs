use std::{fs, io, path::Path};

#[cfg(target_os = "macos")]
#[path = "direct_ip_macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "direct_ip_windows.rs"]
mod platform;
#[cfg(windows)]
pub use platform::run_windows_direct_ip_helper;

/// Read the saved setting without prompting for administrator access.
pub fn saved_direct_ip() -> io::Result<bool> {
    read_config(&platform::config_path()?)
}

fn read_config(path: &Path) -> io::Result<bool> {
    let config = fs::read_to_string(path)
        .map_err(|err| io::Error::new(err.kind(), "无法读取 RustDesk 配置。"))?;
    parse_config(&config)
}

/// Read the setting through RustDesk's CLI with administrator authorization.
pub fn read_direct_ip() -> io::Result<bool> {
    platform::access(None)
}

/// Change only RustDesk's direct IP setting and verify the result.
pub fn set_direct_ip(enabled: bool) -> io::Result<bool> {
    let current = platform::access(Some(enabled))?;
    if current != enabled {
        return Err(unconfirmed());
    }
    Ok(current)
}

fn option_value(enabled: bool) -> &'static str {
    if enabled { "Y" } else { "N" }
}

fn parse_config(config: &str) -> io::Result<bool> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "无法识别 RustDesk 直连设置。");
    if config.trim().is_empty() {
        return Err(invalid());
    }
    let config = config.parse::<toml::Table>().map_err(|_| invalid())?;
    let Some(options) = config.get("options") else { return Ok(false) };
    let options = options.as_table().ok_or_else(invalid)?;
    match options.get("direct-server") {
        None => Ok(false),
        Some(value) => match value.as_str() {
            Some("Y") => Ok(true),
            Some("N" | "") => Ok(false),
            _ => Err(invalid()),
        },
    }
}

fn unconfirmed() -> io::Error {
    io::Error::other("无法确认直连状态，请在 RustDesk → 设置 → 安全中检查。")
}

#[cfg(test)]
#[path = "../../../tests/rustdesk_direct_ip_config.rs"]
mod tests;
