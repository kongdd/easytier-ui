use std::{
    ffi::{OsStr, OsString},
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_ACCESS_DISABLED_BY_POLICY, ERROR_CANCELLED, WAIT_OBJECT_0},
        Globalization::lstrlenW,
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
            Services::{
                CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_HANDLE,
                SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
            },
            Threading::{
                GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken,
                WaitForSingleObject,
            },
        },
        UI::{
            Shell::{
                KF_FLAG_DEFAULT_PATH, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
                SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::{GUID, w},
};

pub(super) fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    let mut path = null_mut();
    // The shell allocates the string with CoTaskMemAlloc, even on some failures.
    unsafe {
        let status = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT_PATH as u32, null_mut(), &mut path);
        let result = if status >= 0 && !path.is_null() {
            let units = std::slice::from_raw_parts(path, lstrlenW(path) as usize);
            Ok(OsString::from_wide(units).into())
        } else {
            Err(io::Error::other("无法定位 Windows 系统目录。"))
        };
        CoTaskMemFree(path.cast());
        result
    }
}

pub(super) fn is_elevated() -> bool {
    let mut token = null_mut();
    // A successful call returns an owned token handle.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0;
    let ok = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
    };
    ok != 0 && elevation.TokenIsElevated != 0
}

struct Service(SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        unsafe { CloseServiceHandle(self.0) };
    }
}

pub(super) fn rustdesk_running() -> bool {
    let manager = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
    if manager.is_null() {
        return false;
    }
    let manager = Service(manager);
    let service = unsafe { OpenServiceW(manager.0, w!("RustDesk"), SERVICE_QUERY_STATUS) };
    if service.is_null() {
        return false;
    }
    let service = Service(service);
    let mut status = SERVICE_STATUS::default();
    let ok = unsafe { QueryServiceStatus(service.0, &mut status) };
    ok != 0 && status.dwCurrentState == SERVICE_RUNNING
}

pub(super) fn run_elevated(exe: &Path, args: &str, cwd: &Path) -> io::Result<u32> {
    let process = launch_elevated(exe, args, cwd)?;
    let handle = process.as_raw_handle();
    let mut code = 0;
    if unsafe { WaitForSingleObject(handle, INFINITE) } != WAIT_OBJECT_0
        || unsafe { GetExitCodeProcess(handle, &mut code) } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(code)
}

fn launch_elevated(exe: &Path, args: &str, cwd: &Path) -> io::Result<OwnedHandle> {
    let exe = wide(exe.as_os_str());
    let args = wide(OsStr::new(args));
    let cwd = wide(cwd.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: exe.as_ptr(),
        lpParameters: args.as_ptr(),
        lpDirectory: cwd.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // The settings worker owns this thread. Shell extensions may need an STA.
    unsafe {
        if CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) < 0 {
            return Err(io::Error::other("无法初始化 Windows 授权。"));
        }
        let result = if ShellExecuteExW(&mut info) == 0 {
            Err(elevation_error(io::Error::last_os_error()))
        } else if info.hProcess.is_null() {
            Err(io::Error::other("无法获取授权助手的运行状态。"))
        } else {
            Ok(OwnedHandle::from_raw_handle(info.hProcess))
        };
        CoUninitialize();
        result
    }
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

pub(super) fn elevation_error(error: io::Error) -> io::Error {
    match error.raw_os_error().map(|code| code as u32) {
        Some(ERROR_CANCELLED) => {
            io::Error::new(io::ErrorKind::Interrupted, "已取消 Windows 授权。")
        }
        Some(ERROR_ACCESS_DISABLED_BY_POLICY) => io::Error::new(
            io::ErrorKind::PermissionDenied,
            "系统策略禁止启动授权助手，请在 RustDesk → 设置 → 安全中手动设置。",
        ),
        _ => io::Error::other("无法启动 Windows 授权助手，请在 RustDesk → 设置 → 安全中手动设置。"),
    }
}
