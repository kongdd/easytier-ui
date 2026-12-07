use super::{option_value, unconfirmed};
use std::{
    env, io,
    path::{Path, PathBuf},
    process::Command,
};

const APP: &str = "/Applications/RustDesk.app";
const AUTHORIZATION: &str = r#"
on run argv
    set commandLine to "/usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/sh -c"
    repeat with part in argv
        set commandLine to commandLine & " " & quoted form of (contents of part)
    end repeat
    do shell script commandLine with administrator privileges
end run
"#;
const APPLY: &str = r#"
set -eu
cd /
app=$1
value=$2
uid=$(/usr/bin/stat -f %u /dev/console)
if ! /bin/launchctl print "gui/$uid/com.carriez.RustDesk_server" |
    /usr/bin/grep -q 'state = running'; then
    printf 'not-running'
    exit
fi
if ! /usr/bin/codesign --verify --deep --strict \
    -R='identifier "com.carriez.rustdesk" and anchor apple generic and certificate leaf[subject.OU] = "HZF9JMC8YN"' "$app"; then
    printf 'untrusted'
    exit
fi
bin="$app/Contents/MacOS/RustDesk"
current=$("$bin" --option direct-server)
case "$current" in
    ""|N) current=N ;;
    Y) ;;
    *) printf 'unknown'; exit ;;
esac
if [ -n "$value" ] && [ "$value" != "$current" ]; then
    "$bin" --option direct-server "$value" >/dev/null
    current=$("$bin" --option direct-server)
fi
printf '%s' "$current"
"#;

pub(super) fn config_path() -> io::Result<PathBuf> {
    check_installation()?;
    env::home_dir()
        .map(|home| home.join("Library/Preferences/com.carriez.RustDesk/RustDesk2.toml"))
        .ok_or_else(|| io::Error::other("无法定位用户目录。"))
}

fn check_installation() -> io::Result<()> {
    if Path::new(APP).join("Contents/MacOS/RustDesk").is_file() {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::NotFound, "请将官方 RustDesk 安装到「应用程序」。"))
    }
}

pub(super) fn access(desired: Option<bool>) -> io::Result<bool> {
    check_installation()?;
    let value = desired.map_or("", option_value);
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", AUTHORIZATION, "--", APPLY, "rustdesk-direct-ip", APP, value])
        .output()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return if stderr.contains("(-128)") {
            Err(io::Error::other("已取消系统授权。"))
        } else {
            Err(io::Error::other("无法完成系统授权，请在 RustDesk 中手动设置。"))
        };
    }
    read_state(&String::from_utf8_lossy(&output.stdout))
}

fn read_state(output: &str) -> io::Result<bool> {
    match output.trim() {
        "Y" => Ok(true),
        "N" => Ok(false),
        "not-running" => Err(io::Error::other("请先在 RustDesk 中安装并启动服务。")),
        "untrusted" => Err(io::Error::other("RustDesk 签名未通过验证，请安装官方版本。")),
        _ => Err(unconfirmed()),
    }
}

#[cfg(test)]
#[path = "../../../tests/rustdesk_direct_ip.rs"]
mod tests;
