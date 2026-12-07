use super::{super::local_ip, *};
use std::thread;

#[test]
fn only_a_current_unique_peer_can_invite() {
    let mut view = crate::parse_peers(
        br#"[
            {"id":"10","ipv4":"10.144.77.1","cost":"Local"},
            {"id":"20","ipv4":"10.144.77.2","cost":"relay(2)"},
            {"id":"30","ipv4":"10.144.77.3","cost":"-"}
        ]"#,
    )
    .unwrap();
    let now = Instant::now();
    let local = Ipv4Addr::new(10, 144, 77, 1);
    let source = Ipv4Addr::new(10, 144, 77, 2);
    assert_eq!(local_ip(&view), Some(local));
    for ip in [local, Ipv4Addr::new(10, 144, 77, 3), Ipv4Addr::new(10, 144, 77, 4)] {
        assert!(Invitation::new(&view, ip, now).is_none());
    }
    let invite = Invitation::new(&view, source, now).unwrap();
    let (_, target) = invite.resolve(&view, now).unwrap();
    assert_eq!((target.local, target.peer), (local, source));
    assert!(invite.resolve(&view, now + VALID_FOR).is_none());
    view.peers[1].id = Some(21);
    assert!(invite.resolve(&view, now).is_none());
    view.peers[2].ip = source.to_string();
    assert!(Invitation::new(&view, source, now).is_none());
    view.peers[2].ip = local.to_string();
    assert_eq!(local_ip(&view), None);
}

#[test]
fn delivery_requires_the_receiver_acknowledgment() {
    for accepted in [false, true] {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(TIMEOUT)).unwrap();
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, HELLO);
            if accepted {
                stream.write_all(&ACK).unwrap();
            }
        });
        assert_eq!(send_to(Ipv4Addr::LOCALHOST, address).is_ok(), accepted);
        server.join().unwrap();
    }
}

#[test]
fn sends_nothing_if_the_source_ip_is_not_the_virtual_ip() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(TIMEOUT)).unwrap();
        assert_eq!(stream.read(&mut [0; 1]).unwrap(), 0);
    });
    assert!(send_to(Ipv4Addr::new(10, 144, 77, 1), address).is_err());
    server.join().unwrap();
}

#[test]
fn partial_frames_wait_and_unrecognized_versions_are_rejected() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (mut server, _) = listener.accept().unwrap();
    server.set_read_timeout(Some(TIMEOUT)).unwrap();
    client.write_all(&HELLO[..5]).unwrap();
    assert!(!read_hello(&mut server).unwrap());
    client.write_all(&HELLO[5..]).unwrap();
    // A fragmented write can arrive in two reads; the prefix was left untouched.
    let deadline = Instant::now() + TIMEOUT;
    while !read_hello(&mut server).unwrap() {
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    client.write_all(b"ETINV\x02\r\n").unwrap();
    loop {
        match read_hello(&mut server) {
            Ok(false) => {
                assert!(Instant::now() < deadline);
                thread::yield_now();
            }
            result => {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
                break;
            }
        }
    }
}
