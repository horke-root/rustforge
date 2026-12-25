//! Провод: настоящий UDP или придуманный, с задержкой и потерями, чтобы проверять игру без интернета.
use std::collections::BinaryHeap;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};

pub trait Wire: Send + Sync {
    fn send(&mut self, to: SocketAddr, data: &[u8]) -> io::Result<()>;
    fn receive(&mut self) -> Option<(SocketAddr, Vec<u8>)>;
}

pub struct Net {
    socket: UdpSocket,
    buffer: Vec<u8>,
}
impl Net {
    pub fn new(socket: UdpSocket) -> io::Result<Net> {
        socket.set_nonblocking(true)?;
        Ok(Net { socket, buffer: vec![0; 2048] })
    }
    pub fn addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }
}
impl Wire for Net {
    fn send(&mut self, to: SocketAddr, data: &[u8]) -> io::Result<()> {
        self.socket.send_to(data, to).map(|_| ())
    }
    fn receive(&mut self) -> Option<(SocketAddr, Vec<u8>)> {
        // Windows сообщает об ушедшем собеседнике ошибкой на приёме: это не конец очереди.
        for _ in 0..64 {
            match self.socket.recv_from(&mut self.buffer) {
                Ok((n, from)) => return Some((from, self.buffer[..n].to_vec())),
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => continue,
                Err(_) => return None,
            }
        }
        None
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Letter(std::cmp::Reverse<u64>, u64, SocketAddr, SocketAddr, Vec<u8>);

struct Post {
    now: u64,
    count: u64,
    seed: u64,
    mail: BinaryHeap<Letter>,
}

/// Придуманная сеть. delay в тиках, loss от 0 до 1.
#[derive(Clone)]
pub struct Sim {
    post: Arc<Mutex<Post>>,
    me: SocketAddr,
    pub delay: u64,
    pub jitter: u64,
    pub loss: f64,
}
impl Sim {
    pub fn new(delay: u64, jitter: u64, loss: f64) -> Sim {
        Sim { post: Arc::new(Mutex::new(Post { now: 0, count: 0, seed: 1, mail: BinaryHeap::new() })), me: ([10, 0, 0, 1], 1).into(), delay, jitter, loss }
    }
    pub fn peer(&self, port: u16) -> Sim {
        Sim { me: ([10, 0, 0, 1], port).into(), ..self.clone() }
    }
    pub fn addr(&self) -> SocketAddr {
        self.me
    }
    pub fn tick(&self) {
        self.post.lock().unwrap().now += 1;
    }
}
impl Wire for Sim {
    fn send(&mut self, to: SocketAddr, data: &[u8]) -> io::Result<()> {
        let mut p = self.post.lock().unwrap();
        p.seed = super::mix(p.seed.wrapping_add(0x9e3779b97f4a7c15));
        if (p.seed % 10_000) as f64 / 10_000.0 < self.loss {
            return Ok(());
        }
        let at = p.now + self.delay + if self.jitter > 0 { (p.seed >> 20) % (self.jitter + 1) } else { 0 };
        p.count += 1;
        let n = p.count;
        p.mail.push(Letter(std::cmp::Reverse(at), n, self.me, to, data.to_vec()));
        Ok(())
    }
    fn receive(&mut self) -> Option<(SocketAddr, Vec<u8>)> {
        let mut p = self.post.lock().unwrap();
        let (now, mut back, mut found) = (p.now, vec![], None);
        while let Some(l) = p.mail.pop() {
            if l.0.0 > now {
                p.mail.push(l);
                break;
            }
            if l.3 == self.me {
                found = Some((l.2, l.4));
                break;
            }
            back.push(l);
        }
        p.mail.extend(back);
        found
    }
}
