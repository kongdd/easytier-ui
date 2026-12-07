//! One detached login per user; the private Unix socket controls only that login.
use easytier_ui::{
    connection::{Connection, Status},
    profile,
};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt},
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

const TICK: Duration = Duration::from_millis(100);
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const SOCKET: &str = "login.sock";

unsafe extern "C" {
    fn geteuid() -> u32;
    fn setsid() -> i32;
}

pub fn start(dir: &Path, config: &Path, p2p: bool) -> io::Result<()> {
    let mut cmd = Command::new(env::current_exe()?);
    cmd.args(["--login-worker", if p2p { "p2p" } else { "normal" }])
        .arg(dir)
        .arg(config.canonicalize()?)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // No controlling terminal, even when the parent shell exits.
    unsafe { cmd.pre_exec(|| if setsid() < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }) };
    let mut child = cmd.spawn()?;
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line)?;
    if line == "READY\n" {
        return Ok(());
    }
    child.wait()?;
    Err(io::Error::other(if line.is_empty() {
        "后台登录未能启动"
    } else {
        line.trim_end()
    }))
}

pub fn request(dir: &Path, command: u8) -> io::Result<Option<String>> {
    let mut stream = match UnixStream::connect(dir.join(SOCKET)) {
        Ok(stream) => stream,
        Err(err)
            if matches!(err.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) =>
        {
            return Ok(None);
        }
        Err(err) => return Err(err),
    };
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.write_all(&[command])?;
    let mut response = String::new();
    stream.take(8 * 1024 * 1024).read_to_string(&mut response)?;
    if response.is_empty() {
        return Err(io::Error::other("后台登录未响应"));
    }
    Ok(Some(response))
}

struct Server {
    listener: UnixListener,
    socket: PathBuf,
    _lock: File,
}

impl Server {
    fn bind(dir: &Path) -> io::Result<Self> {
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Ok(()) => (),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => (),
            Err(err) => return Err(err),
        }
        let meta = fs::symlink_metadata(dir)?;
        if !meta.is_dir() || meta.uid() != unsafe { geteuid() } || meta.mode() & 0o077 != 0 {
            return Err(io::Error::other("后台目录必须由当前用户独占（权限 700）"));
        }
        let lock =
            OpenOptions::new().write(true).create(true).truncate(false).open(dir.join("lock"))?;
        match lock.try_lock() {
            Ok(()) => (),
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(io::Error::other("已有登录；请先运行 easytier login out"));
            }
            Err(std::fs::TryLockError::Error(err)) => return Err(err),
        }
        let socket = dir.join(SOCKET);
        match fs::remove_file(&socket) {
            Ok(()) => (),
            Err(err) if err.kind() == io::ErrorKind::NotFound => (),
            Err(err) => return Err(err),
        }
        let listener = UnixListener::bind(&socket)?;
        let server = Self { listener, socket, _lock: lock };
        server.listener.set_nonblocking(true)?;
        Ok(server)
    }

    fn serve(&self, connection: &mut Connection, p2p: bool) -> io::Result<UnixStream> {
        loop {
            connection.poll()?;
            let mut stream = match self.listener.accept() {
                Ok((stream, _)) => stream,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(TICK);
                    continue;
                }
                Err(err) => return Err(err),
            };
            if matches!(respond(&mut stream, connection, p2p), Ok(true)) {
                return Ok(stream);
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket);
    }
}

fn respond(stream: &mut UnixStream, connection: &Connection, p2p: bool) -> io::Result<bool> {
    stream.set_read_timeout(Some(TICK))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut command = [0];
    stream.read_exact(&mut command)?;
    match command[0] {
        b's' => stream.write_all(super::report::status(connection, p2p).as_bytes())?,
        b'e' => serde_json::to_writer(stream, &connection.rpc_target())?,
        b'x' => return Ok(true),
        _ => (),
    }
    Ok(false)
}

pub fn worker(dir: &Path, path: &Path, p2p: bool) -> io::Result<()> {
    let setup = || {
        let server = Server::bind(dir)?;
        let copy = p2p.then(|| profile::p2p_profile(path)).transpose()?;
        let mut connection = Connection::new(super::component("easytier-core")?);
        connection.connect(copy.as_ref().map_or(path, |f| f.path()), "")?;
        while connection.status() == Status::Checking {
            connection.poll()?;
            thread::sleep(TICK);
        }
        Ok::<_, io::Error>((server, connection, copy))
    };
    let (server, mut connection, _profile) = match setup() {
        Ok(session) => session,
        Err(err) => {
            println!("{err}");
            return Err(err);
        }
    };
    // If the caller closed the terminal during startup, the login still continues.
    let _ = writeln!(io::stdout(), "READY");
    let mut logout = server.serve(&mut connection, p2p)?;
    connection.disconnect();
    drop(server);
    logout.write_all("已登出\n".as_bytes())
}
