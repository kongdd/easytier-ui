//! Invitations carry only a version marker. The source address must be a current EasyTier peer.
use super::{Targets, address};
use crate::{Peer, Snapshot};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream},
    time::{Duration, Instant},
};

pub const PORT: u16 = 40891;
const HELLO: &[u8; 8] = b"ETINV\x01\r\n";
const ACK: [u8; 1] = [0x81];
const TIMEOUT: Duration = Duration::from_secs(6);
const MAX_PENDING: usize = 8;
const COOLDOWN: Duration = Duration::from_secs(15);
const VALID_FOR: Duration = Duration::from_secs(60);

pub fn local_ip(view: &Snapshot) -> Option<Ipv4Addr> {
    if view.lease_conflict() {
        return None;
    }
    address(view.local()?)
}

pub fn send(targets: Targets) -> io::Result<()> {
    send_to(targets.local, SocketAddrV4::new(targets.peer, PORT).into())
}

fn send_to(local: Ipv4Addr, recipient: SocketAddr) -> io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&recipient, TIMEOUT)?;
    if stream.local_addr()?.ip() != local {
        return Err(io::Error::other("邀请未通过 EasyTier 虚拟网卡发送"));
    }
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.write_all(HELLO)?;
    stream.shutdown(Shutdown::Write)?;
    let mut response = [0];
    stream.read_exact(&mut response)?;
    if response != ACK {
        return Err(io::Error::other("对方未确认收到邀请"));
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub struct Invitation {
    source: Ipv4Addr,
    peer_id: u32,
    expires: Instant,
}

impl Invitation {
    fn new(view: &Snapshot, source: Ipv4Addr, now: Instant) -> Option<Self> {
        let (peer, _) = sender(view, source)?;
        Some(Self { source, peer_id: peer.id?, expires: now + VALID_FOR })
    }

    pub fn peer(self, view: &Snapshot) -> Option<(&Peer, Targets)> {
        self.resolve(view, Instant::now())
    }

    fn resolve(self, view: &Snapshot, now: Instant) -> Option<(&Peer, Targets)> {
        let (peer, targets) = sender(view, self.source)?;
        (now < self.expires && peer.id == Some(self.peer_id)).then_some((peer, targets))
    }
}

fn sender(view: &Snapshot, source: Ipv4Addr) -> Option<(&Peer, Targets)> {
    let peer = view.peers.iter().find(|peer| peer.ipv4() == Some(source))?;
    Some((peer, Targets::for_peer(view, peer)?))
}

pub struct Inbox {
    listener: TcpListener,
    local: Ipv4Addr,
    pending: Vec<Pending>,
    next_prompt: Instant,
}

impl Inbox {
    pub fn bind(local: Ipv4Addr) -> io::Result<Self> {
        let listener = TcpListener::bind((local, PORT))?;
        listener.set_nonblocking(true)?;
        Ok(Self { listener, local, pending: Vec::new(), next_prompt: Instant::now() })
    }

    pub fn local_ip(&self) -> Ipv4Addr {
        self.local
    }

    /// Poll without blocking. While a prompt is open or cooling down, discard new requests.
    pub fn poll(&mut self, view: &Snapshot, busy: bool) -> Option<Invitation> {
        let now = Instant::now();
        let ready = !busy && now >= self.next_prompt;
        self.accept(view, now, ready);
        if !ready {
            self.pending.clear();
            return None;
        }
        let mut invitation = None;
        self.pending.retain_mut(|request| {
            if invitation.is_some() || now >= request.deadline {
                return false;
            }
            match read_hello(&mut request.stream) {
                Ok(false) => true,
                Ok(true) => {
                    if request.invitation.resolve(view, now).is_some()
                        && request.stream.write_all(&ACK).is_ok()
                    {
                        invitation = Some(request.invitation);
                    }
                    false
                }
                Err(_) => false,
            }
        });
        if invitation.is_some() {
            self.next_prompt = now + COOLDOWN;
            self.pending.clear();
        }
        invitation
    }

    fn accept(&mut self, view: &Snapshot, now: Instant, ready: bool) {
        for _ in 0..MAX_PENDING {
            let Ok((stream, SocketAddr::V4(source))) = self.listener.accept() else { break };
            if ready
                && self.pending.len() < MAX_PENDING
                && let Some(invitation) = Invitation::new(view, *source.ip(), now)
                && stream.set_nonblocking(true).is_ok()
            {
                self.pending.push(Pending { stream, invitation, deadline: now + TIMEOUT });
            }
        }
    }
}

struct Pending {
    stream: TcpStream,
    invitation: Invitation,
    deadline: Instant,
}

fn read_hello(stream: &mut TcpStream) -> io::Result<bool> {
    let mut message = [0; HELLO.len()];
    let len = match stream.peek(&mut message) {
        Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(false),
        result => result?,
    };
    if len == 0 || message[..len] != HELLO[..len] {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "不是 EasyTier UI 邀请"));
    }
    if len < HELLO.len() {
        return Ok(false);
    }
    stream.read_exact(&mut message)?;
    Ok(true)
}

#[cfg(test)]
#[path = "../../../tests/invite.rs"]
mod tests;
