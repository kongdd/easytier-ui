use super::unconfirmed;
use std::{env, io, os::windows::process::CommandExt, path::PathBuf, process::Command};

const APPLY: &str = include_str!("direct_ip_windows.ps1");

pub(super) fn apply(value: &str) -> io::Result<()> {
    let root = env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| io::Error::other("无法定位 Windows 系统目录。"))?;
    let powershell = ["Sysnative", "System32"]
        .map(|dir| root.join(dir).join("WindowsPowerShell/v1.0/powershell.exe"))
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| io::Error::other("无法定位 Windows PowerShell。"))?;
    let script = format!(
        "$script = @'\n$value = '{value}'\n{APPLY}\n'@\n\
         $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($script))\n\
         try {{\n\
             $p = Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') \
                -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ErrorAction Stop \
                -ArgumentList @('-NoProfile','-NonInteractive','-EncodedCommand',$encoded)\n\
             if ($null -eq $p.ExitCode) {{ exit 4 }}\n\
             exit $p.ExitCode\n\
         }} catch {{ exit 5 }}"
    );
    let status = Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .status()?;
    match status.code() {
        Some(0) => Ok(()),
        Some(2) => Err(io::Error::new(io::ErrorKind::NotFound, "请安装官方 RustDesk。")),
        Some(3) => Err(io::Error::other("请先在 RustDesk 中安装并启动服务。")),
        Some(5) => Err(io::Error::other("系统授权已取消或失败。")),
        _ => Err(unconfirmed()),
    }
}
