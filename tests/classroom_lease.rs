use super::*;

#[test]
fn lease_closes_on_explicit_status_and_expires_without_confirmation() {
    let start = Instant::now();
    let mut lease = Lease::new(start);
    assert!(lease.due(start).unwrap());
    let (send, receive) = mpsc::channel();
    lease.pending = Some((start, receive));
    lease.next = start + LEASE_CHECK;
    assert!(!lease.due(start).unwrap());
    send.send(Ok(false)).unwrap();
    assert!(lease.due(start + Duration::from_secs(1)).is_err());

    let mut lease = Lease::new(start);
    let (send, receive) = mpsc::channel();
    lease.pending = Some((start, receive));
    lease.next = start + LEASE_CHECK;
    send.send(Err(io::Error::other("offline"))).unwrap();
    assert!(lease.due(start + LEASE_CHECK).unwrap());
    assert!(lease.due(start + LEASE_TTL).is_err());
}

#[test]
fn lease_uses_request_start_and_does_not_accept_late_replies() {
    let start = Instant::now();
    let sent = start + LEASE_CHECK;
    let mut lease = Lease::new(start);
    let (send, receive) = mpsc::channel();
    lease.pending = Some((sent, receive));
    lease.next = sent + LEASE_CHECK;
    send.send(Ok(true)).unwrap();
    assert!(!lease.due(sent + Duration::from_secs(1)).unwrap());
    assert_eq!(lease.expires, sent + LEASE_TTL);
    assert!(lease.due(sent + LEASE_TTL).is_err());
}

const CODE: &str = "0123456789ab4def8123456789abcdef";

fn status_server(status: &'static str, body: &'static str) -> (String, thread::JoinHandle<()>) {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, "POST /status HTTP/1.1\r\n");
        let mut length = 0;
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            assert!(!name.eq_ignore_ascii_case("authorization"));
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap();
            }
        }
        let mut bytes = vec![0; length];
        reader.read_exact(&mut bytes).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), json!({"code": CODE}));
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    (address, worker)
}

#[test]
fn status_requests_renew_or_revoke_the_managed_lease() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(CONFIG_FILE);
    let mut connection = crate::connection::Connection::new(dir.path().join("unused-core"));
    for (status, body, expected) in [
        ("200 OK", r#"{"active":true}"#, Some(true)),
        ("200 OK", r#"{"active":false}"#, Some(false)),
        ("200 OK", r#"{"active":"true"}"#, None),
        ("503 Service Unavailable", "{}", None),
    ] {
        let (address, worker) = status_server(status, body);
        fs::write(&path, address).unwrap();
        let start = Instant::now() - Duration::from_secs(1);
        let mut lease = Lease::new(start);
        let (send, receive) = mpsc::channel();
        lease.poll(&path, CODE, &mut connection, move || send.send(()).unwrap()).unwrap();
        receive.recv_timeout(Duration::from_secs(10)).unwrap();
        worker.join().unwrap();
        let result = lease.poll(&path, CODE, &mut connection, || panic!("unexpected request"));
        match expected {
            Some(true) => {
                result.unwrap();
                assert!(lease.expires > start + LEASE_TTL);
            }
            Some(false) => assert_eq!(result.unwrap_err().to_string(), "课程已结束"),
            None => {
                result.unwrap();
                assert_eq!(lease.expires, start + LEASE_TTL);
            }
        }
        assert!(lease.pending.is_none());
    }
}

#[test]
fn expired_lease_stops_without_sending_another_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(CONFIG_FILE);
    let mut connection = crate::connection::Connection::new(dir.path().join("unused-core"));
    let mut lease = Lease::new(Instant::now() - LEASE_TTL);
    let error = lease
        .poll(&path, CODE, &mut connection, || panic!("expired lease requested status"))
        .unwrap_err();
    assert_eq!(error.to_string(), "课堂状态验证超时，已断开课程");
    assert_eq!(connection.status(), crate::connection::Status::Stopped);
    assert!(lease.pending.is_none());
    assert!(Client::open(&path).is_err());
    assert!(Client::new("http://127.0.0.1:1").unwrap().active("invalid").is_err());
}
