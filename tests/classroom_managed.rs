//! Live acceptance: exercise the production API, profile, lease and Core lifecycle.
use easytier_ui::{
    classroom::{
        self, Access,
        api::{Client, Lease},
    },
    connection::{Connection, Status},
};
use std::{
    env, fs, io,
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

struct Node {
    connection: Connection,
    lease: Lease,
    _profile: NamedTempFile,
}

impl Node {
    fn start(core: &Path, access: Access, teacher: bool) -> Self {
        assert!(access.p2p);
        let profile = access.profile(teacher).unwrap();
        // This test uses the real loopback gateway without requiring root or TUN.
        // The separate p2p and tun jobs exercise the actual TUN/TCP data plane.
        let mut config: toml::Table = fs::read_to_string(profile.path()).unwrap().parse().unwrap();
        config["flags"].as_table_mut().unwrap().insert("no_tun".into(), true.into());
        fs::write(profile.path(), config.to_string()).unwrap();
        let mut connection = Connection::new(core.to_owned());
        connection.connect(profile.path(), "").unwrap();
        Self { connection, lease: Lease::new(Instant::now()), _profile: profile }
    }

    fn poll(&mut self, api: &Path, code: &str) -> io::Result<()> {
        self.lease.poll(api, code, &mut self.connection, || {})?;
        self.connection.poll()
    }

    fn ready(&self, teacher: bool) -> bool {
        !self.connection.refresh_failed()
            && self.connection.snapshot().is_some_and(|view| {
                classroom::roster(view, teacher).is_some_and(|rows| rows.len() == 1)
            })
    }

    fn rpc(&self) -> SocketAddr {
        let (rpc, _) = self.connection.rpc_target().unwrap();
        assert!(TcpStream::connect_timeout(&rpc, Duration::from_secs(1)).is_ok());
        rpc
    }
}

fn verify_closed(node: &mut Node, api: &Path, code: &str, rpc: SocketAddr) {
    let deadline = Instant::now() + Duration::from_secs(35);
    loop {
        match node.poll(api, code) {
            Ok(()) => assert!(Instant::now() < deadline, "managed Core did not stop"),
            Err(error) => {
                assert_eq!(error.to_string(), "课程已结束");
                break;
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(node.connection.status(), Status::Stopped);
    assert_eq!(
        TcpStream::connect_timeout(&rpc, Duration::from_secs(1)).unwrap_err().kind(),
        io::ErrorKind::ConnectionRefused
    );
}

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    assert_eq!(args.len(), 3, "usage: classroom-managed CORE URL TOKEN_FILE");
    let core = PathBuf::from(&args[0]);
    let url = args[1].to_str().unwrap();
    let token = fs::read_to_string(&args[2]).unwrap();
    let token = token.trim();
    let api = NamedTempFile::new().unwrap();
    fs::write(api.path(), url).unwrap();
    let client = Client::open(api.path()).unwrap();
    let password = "managed-acceptance-password";
    let code = client.create(token, password).unwrap();
    let mut teacher = Node::start(&core, client.teach(&code, token).unwrap(), true);
    let mut student = Node::start(&core, client.join(&code, password).unwrap(), false);
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        teacher.poll(api.path(), &code).unwrap();
        student.poll(api.path(), &code).unwrap();
        if teacher.ready(true) && student.ready(false) {
            break;
        }
        assert!(Instant::now() < deadline, "managed classroom did not become ready");
        thread::sleep(Duration::from_millis(100));
    }
    let teacher_rpc = teacher.rpc();
    let student_rpc = student.rpc();
    assert!(client.active(&code).unwrap());
    client.close(&code, token).unwrap();
    assert!(!client.active(&code).unwrap());
    verify_closed(&mut teacher, api.path(), &code, teacher_rpc);
    verify_closed(&mut student, api.path(), &code, student_rpc);
    println!("Managed teacher and student stopped their real Cores on closed-course status.");
}
