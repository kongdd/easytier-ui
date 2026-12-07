use super::{option_value, read_config, unconfirmed};
use std::{
    env,
    ffi::OsString,
    fs, io,
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use windows_sys::Win32::{
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    System::Threading::CREATE_NO_WINDOW,
    UI::Shell::{
        FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86, FOLDERID_System,
        FOLDERID_Windows,
    },
};

#[path = "direct_ip_win32.rs"]
mod win32;

const HELPER: &str = "--rustdesk-direct-ip";
const ENABLED: i32 = 10;
const DISABLED: i32 = 11;
const NOT_INSTALLED: i32 = 2;
const NOT_RUNNING: i32 = 3;
const UNCONFIRMED: i32 = 4;
const NOT_ELEVATED: i32 = 5;
const INVALID_ARGUMENTS: i32 = 6;

fn helper_parameters(desired: Option<bool>) -> String {
    match desired {
        None => HELPER.into(),
        Some(enabled) => format!("{HELPER} {}", option_value(enabled)),
    }
}

fn helper_value(mut args: impl Iterator<Item = OsString>) -> Result<Option<bool>, i32> {
    match (args.next(), args.next()) {
        (None, None) => Ok(None),
        (Some(value), None) if value == "Y" => Ok(Some(true)),
        (Some(value), None) if value == "N" => Ok(Some(false)),
        _ => Err(INVALID_ARGUMENTS),
    }
}

/// Handles only the internal Windows UAC invocation, before initializing the GUI.
#[doc(hidden)]
pub fn run_windows_direct_ip_helper() -> Option<i32> {
    let mut args = env::args_os().skip(1);
    if args.next()? != HELPER {
        return None;
    }
    Some(match helper_value(args) {
        Ok(desired) if win32::is_elevated() => apply(desired),
        Ok(_) => NOT_ELEVATED,
        Err(code) => code,
    })
}

pub(super) fn config_path() -> io::Result<PathBuf> {
    installed_executable()?;
    Ok(service_config_path(&win32::known_folder(&FOLDERID_Windows)?))
}

fn service_config_path(windows: &Path) -> PathBuf {
    windows.join("ServiceProfiles/LocalService/AppData/Roaming/RustDesk/config/RustDesk2.toml")
}

fn installed_executable() -> io::Result<PathBuf> {
    // Never elevate an executable discovered through PATH or RUSTDESK_BIN.
    [FOLDERID_ProgramFilesX64, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86]
        .iter()
        .filter_map(|id| win32::known_folder(id).ok())
        .filter(|root| root.is_absolute())
        .find_map(standard_install)
        .ok_or_else(missing_installation)
}

fn standard_install(root: PathBuf) -> Option<PathBuf> {
    let dir = root.join("RustDesk");
    let exe = dir.join("RustDesk.exe");
    let trusted = [(&dir, true), (&exe, false)].into_iter().all(|(path, directory)| {
        fs::symlink_metadata(path).is_ok_and(|stat| {
            stat.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
                && if directory { stat.is_dir() } else { stat.is_file() }
        })
    });
    trusted.then_some(exe)
}

fn missing_installation() -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        "请将官方 RustDesk 安装到默认目录，或在 RustDesk 中手动设置。",
    )
}

pub(super) fn access(desired: Option<bool>) -> io::Result<bool> {
    installed_executable()?;
    let system = win32::known_folder(&FOLDERID_System)?;
    let code = win32::run_elevated(&env::current_exe()?, &helper_parameters(desired), &system)?;
    match code as i32 {
        ENABLED => Ok(true),
        DISABLED => Ok(false),
        NOT_INSTALLED => Err(missing_installation()),
        NOT_RUNNING => Err(io::Error::other("请先在 RustDesk 中安装并启动服务。")),
        NOT_ELEVATED => {
            Err(io::Error::other("未获得 Windows 管理员授权，请在 RustDesk 中手动设置。"))
        }
        _ => Err(unconfirmed()),
    }
}

fn apply(desired: Option<bool>) -> i32 {
    let Ok(bin) = installed_executable() else { return NOT_INSTALLED };
    if !win32::rustdesk_running() {
        return NOT_RUNNING;
    }
    match apply_installed(&bin, desired) {
        Ok(true) => ENABLED,
        Ok(false) => DISABLED,
        Err(_) => UNCONFIRMED,
    }
}

fn apply_installed(bin: &Path, desired: Option<bool>) -> io::Result<bool> {
    let system = win32::known_folder(&FOLDERID_System)?;
    let windows = win32::known_folder(&FOLDERID_Windows)?;
    apply_option(
        desired,
        |value| invoke(bin, &system, &windows, value),
        || read_config(&service_config_path(&windows)),
    )
}

fn apply_option(
    desired: Option<bool>,
    mut invoke: impl FnMut(Option<bool>) -> io::Result<Vec<u8>>,
    saved: impl FnOnce() -> io::Result<bool>,
) -> io::Result<bool> {
    let output = invoke(None)?;
    let initial = match output.as_slice() {
        // RustDesk prints an empty line both for an unset option and for some IPC failures.
        b"\r\n" | b"\n" => match saved() {
            Ok(false) => false,
            _ => return Err(unconfirmed()),
        },
        _ => parse_state(&output)?,
    };
    let Some(target) = desired.filter(|&target| target != initial) else {
        return Ok(initial);
    };
    invoke(Some(target))?;
    let confirmed = parse_state(&invoke(None)?)?;
    if confirmed != target {
        return Err(unconfirmed());
    }
    Ok(confirmed)
}

fn parse_state(output: &[u8]) -> io::Result<bool> {
    match output {
        b"Y" | b"Y\n" | b"Y\r\n" => Ok(true),
        b"N" | b"N\n" | b"N\r\n" => Ok(false),
        _ => Err(unconfirmed()),
    }
}

fn invoke(bin: &Path, system: &Path, windows: &Path, value: Option<bool>) -> io::Result<Vec<u8>> {
    let output = Command::new(bin)
        .args(["--option", "direct-server"])
        .args(value.map(option_value))
        .current_dir(system)
        .env_clear()
        .env("SystemRoot", windows)
        .env("WINDIR", windows)
        .env("PATH", system)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if !output.status.success() {
        return Err(unconfirmed());
    }
    Ok(output.stdout)
}

#[cfg(test)]
#[path = "../../../tests/rustdesk_direct_ip_windows.rs"]
mod tests;
