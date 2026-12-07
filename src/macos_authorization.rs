//! Native authorization for a single core run, leased to the GUI over a private socket.
use super::{DirectChild, Launch, checked_hostname, desktop_command};
use std::{
    env, fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus},
    thread,
    time::Duration,
};

const HELPER: &str = "--tun-helper";
const GRANT: [u8; 1] = [1];
const SCRIPT: &str = r#"
on run argv
    set invocation to "exec /usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin"
    repeat with part in argv
        set invocation to invocation & " " & quoted form of (contents of part)
    end repeat
    try
        do shell script invocation with administrator privileges
    on error messageText number errorNumber
        if errorNumber is not -128 then error messageText number errorNumber
    end try
end run
"#;

struct Lease {
    listener: UnixListener,
    stream: Option<UnixStream>,
    dir: tempfile::TempDir,
}

impl Lease {
    fn new() -> io::Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("easytier-ui-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")?;
        let listener = UnixListener::bind(dir.path().join("lease"))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            stream: None,
            dir,
        })
    }

    fn path(&self) -> PathBuf {
        self.dir.path().join("lease")
    }

    fn poll(&mut self) -> io::Result<()> {
        if self.stream.is_none() {
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    stream.write_all(&GRANT)?;
                    self.stream = Some(stream);
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => (),
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

pub(super) struct AdminChild {
    authorizer: Option<Child>,
    lease: Option<Lease>,
}

impl AdminChild {
    pub(super) fn start(launch: &Launch) -> io::Result<Self> {
        let lease = Lease::new()?;
        let exe = env::current_exe()?.canonicalize()?;
        let path = lease.path();
        let rpc = launch.rpc.to_string();
        let args = [
            utf8(&exe)?,
            HELPER,
            utf8(&path)?,
            utf8(&launch.profile)?,
            &launch.hostname,
            &rpc,
            &launch.instance,
        ];
        let authorizer = desktop_command(Path::new("/usr/bin/osascript"))?
            .args(["-e", SCRIPT, "--"])
            .args(args)
            .spawn()?;
        Ok(Self {
            authorizer: Some(authorizer),
            lease: Some(lease),
        })
    }

    pub(super) fn poll(&mut self) -> io::Result<Option<ExitStatus>> {
        if let Some(lease) = &mut self.lease {
            lease.poll()?;
        }
        self.authorizer.as_mut().unwrap().try_wait()
    }

    pub(super) fn authorizing(&self) -> bool {
        self.lease
            .as_ref()
            .is_some_and(|lease| lease.stream.is_none())
    }
}

impl Drop for AdminChild {
    fn drop(&mut self) {
        let waiting = self.authorizing();
        self.lease = None;
        if let Some(mut child) = self.authorizer.take() {
            if waiting {
                let _ = child.kill();
            }
            // Once granted, closing the lease lets the helper stop and reap its core.
            thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

fn utf8(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "授权路径必须使用 UTF-8"))
}

pub(super) fn is_admin() -> io::Result<bool> {
    let user = Command::new("/usr/bin/id").arg("-u").output()?;
    if !user.status.success() {
        return Err(io::Error::other("无法检查管理员权限"));
    }
    Ok(user.stdout == b"0\n")
}

#[doc(hidden)]
pub fn run_helper() -> io::Result<bool> {
    let mut args = env::args_os().skip(1);
    if !args.next().is_some_and(|flag| flag == HELPER) {
        return Ok(false);
    }
    let args: Vec<_> = args.collect();
    let [lease, profile, hostname, rpc, instance] = args.as_slice() else {
        return Err(io::Error::other("特权助手参数无效"));
    };
    let rpc = utf8(Path::new(rpc))?
        .parse::<SocketAddr>()
        .ok()
        .filter(|addr| addr.ip() == Ipv4Addr::LOCALHOST && addr.port() != 0)
        .ok_or_else(|| io::Error::other("特权助手地址无效"))?;
    let launch = Launch {
        profile: profile.into(),
        hostname: checked_hostname(utf8(Path::new(hostname))?)?.into(),
        rpc,
        instance: utf8(Path::new(instance))?.into(),
    };
    let core = env::current_exe()?.with_file_name("easytier-core");
    serve(Path::new(lease), launch.command(&core)?)?;
    Ok(true)
}

fn serve(path: &Path, mut core: Command) -> io::Result<()> {
    let mut lease = UnixStream::connect(path)?;
    lease.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut byte = [0];
    lease.read_exact(&mut byte)?;
    if byte != GRANT {
        return Err(io::Error::other("特权助手未获得连接许可"));
    }
    lease.set_nonblocking(true)?;
    let mut child = DirectChild(core.spawn()?);
    loop {
        if let Some(exit) = child.0.try_wait()? {
            return if exit.success() {
                Ok(())
            } else {
                Err(io::Error::other(format!("{exit}")))
            };
        }
        match lease.read(&mut byte) {
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(100))
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            _ => return Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "../tests/macos_authorization.rs"]
mod tests;
