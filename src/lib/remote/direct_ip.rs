use std::io;

#[cfg(target_os = "macos")]
#[path = "direct_ip_macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "direct_ip_windows.rs"]
mod platform;

/// Change only RustDesk's direct IP setting using the installed client's CLI.
pub fn set_direct_ip(enabled: bool) -> io::Result<()> {
    platform::apply(if enabled { "Y" } else { "N" })
}

fn unconfirmed() -> io::Error {
    io::Error::other("无法确认设置已生效，请在 RustDesk → 设置 → 安全中检查。")
}
