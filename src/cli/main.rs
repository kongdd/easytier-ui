#[cfg(unix)]
mod report;
#[cfg(unix)]
mod session;

#[cfg(unix)]
use std::{
    env,
    ffi::OsString,
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
};

#[cfg(unix)]
const USAGE: &str = "easytier login [p2p] [TOML]\neasytier login status\neasytier login out\neasytier auth list [--rpc IP:PORT [--instance NAME | --instance-id UUID]]";

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    let result = run(&env::args_os().skip(1).collect::<Vec<_>>());
    if let Err(err) = result {
        eprintln!("错误：{err}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(unix))]
fn main() -> std::process::ExitCode {
    eprintln!("easytier CLI 目前仅支持 Unix。");
    std::process::ExitCode::FAILURE
}

#[cfg(unix)]
fn run(args: &[OsString]) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    if easytier_ui::connection::run_macos_helper()? {
        return Ok(());
    }
    match args {
        [worker, mode, dir, path] if worker == "--login-worker" => {
            return session::worker(Path::new(dir), Path::new(path), mode == "p2p");
        }
        [auth, list, flag, flags @ ..] if auth == "auth" && list == "list" => {
            return external_auth(flag, flags);
        }
        _ if args.is_empty() || matches!(args, [help] if help == "--help" || help == "-h") => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => (),
    }
    let home = env::home_dir()
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("无法定位 HOME"))?;
    let dir = home.join(".easytier-login");
    match args {
        [login, cmd] if login == "login" && cmd == "status" => display(&dir, b's'),
        [login, cmd] if login == "login" && cmd == "out" => display(&dir, b'x'),
        [login, rest @ ..] if login == "login" => login_start(&dir, &home, rest),
        [auth, list] if auth == "auth" && list == "list" => {
            let state = session::request(&dir, b'e')?.ok_or_else(|| io::Error::other("未登录"))?;
            let (rpc, name) = serde_json::from_str::<Option<(SocketAddr, String)>>(&state)?
                .ok_or_else(|| io::Error::other("EasyTier 尚未就绪"))?;
            report::auth(rpc, Some(("-n", &name)))
        }
        _ => Err(io::Error::other(USAGE)),
    }
}

#[cfg(unix)]
fn display(dir: &Path, command: u8) -> io::Result<()> {
    print!("{}", session::request(dir, command)?.as_deref().unwrap_or("未登录\n"));
    Ok(())
}

#[cfg(unix)]
fn login_start(dir: &Path, home: &Path, args: &[OsString]) -> io::Result<()> {
    let (p2p, args) = match args {
        [mode, rest @ ..] if mode == "p2p" => (true, rest),
        _ => (false, args),
    };
    let path = match args {
        [] => easytier_ui::profile::default_profile(&home.join(".config/easytier"))?
            .ok_or_else(|| io::Error::other("请指定 TOML 配置"))?,
        [path] if !path.to_string_lossy().starts_with('-') => PathBuf::from(path),
        _ => return Err(io::Error::other(USAGE)),
    };
    session::start(dir, &path, p2p)?;
    println!("已在后台启动；运行 easytier login status 查看状态");
    Ok(())
}

#[cfg(unix)]
fn external_auth(flag: &OsString, args: &[OsString]) -> io::Result<()> {
    let [addr, selector @ ..] = args else {
        return Err(io::Error::other(USAGE));
    };
    let rpc: SocketAddr = addr.to_string_lossy().parse().map_err(io::Error::other)?;
    if flag != "--rpc" || !rpc.ip().is_loopback() {
        return Err(io::Error::other("--rpc 需要本机回环地址"));
    }
    let instance = match selector {
        [] => None,
        [flag, name] if flag == "--instance" => {
            Some(("-n", name.to_str().ok_or_else(|| io::Error::other("实例名必须是 UTF-8"))?))
        }
        [flag, id] if flag == "--instance-id" => {
            let id = id.to_string_lossy();
            uuid::Uuid::try_parse(&id).map_err(io::Error::other)?;
            return report::auth(rpc, Some(("-i", &id)));
        }
        _ => return Err(io::Error::other(USAGE)),
    };
    report::auth(rpc, instance)
}

#[cfg(unix)]
fn component(name: &str) -> io::Result<PathBuf> {
    let exe = env::current_exe()?;
    let path = env::var_os("PATH").unwrap_or_default();
    exe.parent()
        .map(Path::to_owned)
        .into_iter()
        .chain(env::split_paths(&path))
        .map(|dir| dir.join(name))
        .find(|p| {
            p.is_file() && (name != "easytier-core" || p.with_file_name("easytier-cli").is_file())
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("缺少 {name}；请将 core/cli 放在同一目录"),
            )
        })
}
