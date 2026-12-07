//! Install the socket-activated helper once, using only a fixed root script.
use super::desktop_command;
use std::{
    env, io,
    path::Path,
    process::{Child, Command},
};

pub(super) const JOB: &str = "/Library/LaunchDaemons/org.course-assistant.easytier-ui.plist";
const SCRIPT: &str = r#"
on run argv
    set invocation to "exec /usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin"
    repeat with part in argv
        set invocation to invocation & " " & quoted form of (contents of part)
    end repeat
    do shell script invocation with administrator privileges
end run
"#;

pub(super) fn start(core: &Path, uid: u32) -> io::Result<Child> {
    let core = core.canonicalize()?;
    let help = Command::new(&core).env_clear().arg("--help").output()?;
    if !help.status.success() || !String::from_utf8_lossy(&help.stdout).contains("--read-only-rpc")
    {
        return Err(io::Error::other("安装特权助手需要支持 --read-only-rpc 的 EasyTier 核心"));
    }
    let ui = env::current_exe()?.canonicalize()?;
    desktop_command(Path::new("/usr/bin/osascript"))?
        .args(["-e", SCRIPT, "--", "/bin/sh", "-c", include_str!("macos_install.sh"), "install"])
        .arg(uid.to_string())
        .arg(checked_path(&ui)?)
        .arg(checksum(&ui)?)
        .arg(checked_path(&core)?)
        .arg(checksum(&core)?)
        .spawn()
}

fn checked_path(path: &Path) -> io::Result<&str> {
    path.to_str().ok_or_else(|| io::Error::other("安装路径必须使用 UTF-8"))
}

fn checksum(path: &Path) -> io::Result<String> {
    let out =
        Command::new("/usr/bin/openssl").args(["dgst", "-sha256", "-r"]).arg(path).output()?;
    let hash = String::from_utf8_lossy(&out.stdout);
    hash.split_whitespace()
        .next()
        .filter(|s| {
            out.status.success() && s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
        })
        .map(str::to_string)
        .ok_or_else(|| io::Error::other("无法校验特权助手安装文件"))
}

#[cfg(test)]
#[path = "../../tests/macos_install.rs"]
mod tests;
