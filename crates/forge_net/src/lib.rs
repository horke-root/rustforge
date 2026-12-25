//! Сеть игры. Правда живёт на сервере, клиент её угадывает и сверяет.
//!
//! - Клиент шлёт только ввод и сразу применяет его у себя (предсказание).
//! - Сервер применяет ввод, раз в несколько тиков шлёт снимок и номер последнего принятого ввода.
//! - Клиент ставит правду сервера и повторяет поверх неё ввод, который сервер ещё не видел (сверка).
//! - Чужие предметы клиент показывает чуть в прошлом, между двумя снимками (сглаживание).
//! - Попадания сервер проверяет в том прошлом, которое видел стрелок (компенсация задержки).
//!
//! Чего здесь нет: шифрования. Для игры в интернете ставьте впереди WireGuard или QUIC.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io;
use std::net::{SocketAddr, UdpSocket};

mod wire;
pub use wire::{Net, Sim, Wire};

pub type Id = u32;
pub type Tick = u32;

/// Правила движения. Один и тот же код у сервера и у клиента: иначе предсказание будет дёргаться.
pub trait Rules: Send + Sync {
    type State: Clone + Send + Serialize + DeserializeOwned;
    type Input: Clone + Send + Default + Serialize + DeserializeOwned;
    fn step(&self, state: &mut Self::State, input: &Self::Input, dt: f32);
    /// Положение между двумя снимками; t от 0 до 1.
    fn blend(&self, a: &Self::State, b: &Self::State, t: f32) -> Self::State;
    /// Далеко ли клиент ушёл от правды; больше 1: поправить сразу, меньше: плавно.
    fn error(&self, a: &Self::State, b: &Self::State) -> f32;
    /// Видит ли игрок этот предмет: экономит сеть и не даёт читам смотреть сквозь стены.
    fn sees(&self, _me: &Self::State, _other: &Self::State) -> bool {
        true
    }
}

#[derive(Serialize, Deserialize)]
enum Msg<S, I> {
    /// Просьба войти. pad делает её не короче ответа: сервером нельзя усилить чужую атаку.
    Hello { game: u64, name: String, pad: Vec<u8> },
    /// Доказательство, что адрес отправителя настоящий.
    Prove { game: u64, name: String, key: u64 },
    Challenge { key: u64 },
    Welcome { you: Id, tick: Tick, rate: f32 },
    Refuse { why: String },
    Input { first: u32, seen: Tick, list: Vec<I> },
    Snap { tick: Tick, ack: u32, part: u8, parts: u8, list: Vec<(Id, S)> },
    Event { name: String, data: Vec<u8> },
    Bye,
}

const PACKET: usize = 1200;
const HISTORY: usize = 64;
const TIMEOUT: f32 = 8.0;
const RESEND_INPUTS: usize = 12;

fn pack<T: Serialize>(m: &T) -> Vec<u8> {
    postcard::to_stdvec(m).unwrap_or_default()
}
fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
fn secret() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

pub struct Player {
    pub id: Id,
    pub name: String,
    pub ack: u32,
    /// Какой тик игрок видел, когда нажимал: для компенсации задержки.
    pub seen: Tick,
    inputs: VecDeque<(u32, u32)>,
    quiet: f32,
}

pub enum ServerEvent {
    Joined(Id, String),
    Left(Id),
}

pub struct Server<R: Rules, W: Wire> {
    pub rules: R,
    wire: W,
    game: u64,
    salt: u64,
    pub tick: Tick,
    pub dt: f32,
    pub every: u32,
    pub limit: usize,
    pub entities: BTreeMap<Id, R::State>,
    players: HashMap<SocketAddr, Player>,
    queue: HashMap<Id, VecDeque<(u32, R::Input)>>,
    last: HashMap<Id, R::Input>,
    history: VecDeque<(Tick, BTreeMap<Id, R::State>)>,
    next: Id,
    spawn: Box<dyn FnMut(Id, &str) -> R::State + Send + Sync>,
    pub sent: u64,
}

impl<R: Rules, W: Wire> Server<R, W> {
    pub fn new(rules: R, wire: W, game: u64, rate: f32, spawn: impl FnMut(Id, &str) -> R::State + Send + Sync + 'static) -> Self {
        Server { rules, wire, game, salt: secret(), tick: 0, dt: 1.0 / rate, every: 3, limit: 64, entities: BTreeMap::new(), players: HashMap::new(), queue: HashMap::new(), last: HashMap::new(), history: VecDeque::new(), next: 1, spawn: Box::new(spawn), sent: 0 }
    }
    pub fn add(&mut self, state: R::State) -> Id {
        let id = self.next;
        self.next += 1;
        self.entities.insert(id, state);
        id
    }
    pub fn players(&self) -> impl Iterator<Item = &Player> {
        self.players.values()
    }
    /// Последний ввод игрока: стреляет ли он, на что смотрит.
    pub fn input(&self, id: Id) -> Option<&R::Input> {
        self.last.get(&id)
    }
    /// Мир таким, каким его видел игрок, когда нажал. Глубже запаса истории не заглянуть: завышенная задержка не поможет.
    pub fn as_seen_by(&self, id: Id) -> &BTreeMap<Id, R::State> {
        let seen = self.players.values().find(|p| p.id == id).map_or(self.tick, |p| p.seen);
        self.history.iter().rev().find(|(t, _)| *t <= seen).or(self.history.front()).map_or(&self.entities, |(_, w)| w)
    }
    pub fn event(&mut self, name: &str, data: Vec<u8>) {
        let m = pack(&Msg::<R::State, R::Input>::Event { name: name.into(), data });
        for a in self.players.keys() {
            let _ = self.wire.send(*a, &m);
        }
    }

    /// Один тик: ввод, движение, снимки.
    pub fn step(&mut self) -> Vec<ServerEvent> {
        let mut events = vec![];
        while let Some((from, data)) = self.wire.receive() {
            let Ok(m) = postcard::from_bytes::<Msg<R::State, R::Input>>(&data) else { continue };
            self.receive(from, m, data.len(), &mut events);
        }
        let ids: Vec<Id> = self.entities.keys().copied().collect();
        for id in ids {
            let Some(q) = self.queue.get_mut(&id) else { continue };
            // Очередь длиннее нормы: клиент шлёт быстрее времени. Лишнее пропускаем, ускориться так нельзя.
            while q.len() > 8 {
                q.pop_front();
            }
            let input = match q.pop_front() {
                Some((n, i)) => {
                    if let Some(p) = self.players.values_mut().find(|p| p.id == id) {
                        p.ack = n;
                    }
                    self.last.insert(id, i.clone());
                    i
                }
                None => continue,
            };
            if let Some(s) = self.entities.get_mut(&id) {
                self.rules.step(s, &input, self.dt);
            }
        }
        self.tick += 1;
        self.history.push_back((self.tick, self.entities.clone()));
        if self.history.len() > HISTORY {
            self.history.pop_front();
        }
        let dt = self.dt;
        let gone: Vec<_> = self.players.iter_mut().filter_map(|(a, p)| { p.quiet += dt; (p.quiet > TIMEOUT).then_some(*a) }).collect();
        for a in gone {
            self.drop(a, &mut events);
        }
        if self.tick.is_multiple_of(self.every) {
            self.snapshots();
        }
        events
    }

    fn drop(&mut self, a: SocketAddr, events: &mut Vec<ServerEvent>) {
        if let Some(p) = self.players.remove(&a) {
            self.entities.remove(&p.id);
            self.queue.remove(&p.id);
            self.last.remove(&p.id);
            events.push(ServerEvent::Left(p.id));
        }
    }

    fn receive(&mut self, from: SocketAddr, m: Msg<R::State, R::Input>, size: usize, events: &mut Vec<ServerEvent>) {
        let mut key_hash = 0u64;
        for b in from.to_string().bytes() {
            key_hash = mix(key_hash ^ b as u64 ^ self.salt);
        }
        let reply = |w: &mut W, m: Msg<R::State, R::Input>| { let _ = w.send(from, &pack(&m)); };
        match m {
            Msg::Hello { game, .. } if size >= 64 => {
                if game == self.game { reply(&mut self.wire, Msg::Challenge { key: key_hash }) } else { reply(&mut self.wire, Msg::Refuse { why: "другая игра или версия".into() }) }
            }
            Msg::Prove { game, name, key } if key == key_hash && game == self.game => {
                if !self.players.contains_key(&from) {
                    if self.players.len() >= self.limit {
                        return reply(&mut self.wire, Msg::Refuse { why: "сервер полон".into() });
                    }
                    let name: String = name.chars().filter(|c| !c.is_control()).take(24).collect();
                    let id = self.next;
                    self.next += 1;
                    let state = (self.spawn)(id, &name);
                    self.entities.insert(id, state);
                    self.queue.insert(id, VecDeque::new());
                    self.players.insert(from, Player { id, name: name.clone(), ack: 0, seen: self.tick, inputs: VecDeque::new(), quiet: 0.0 });
                    events.push(ServerEvent::Joined(id, name));
                }
                let you = self.players[&from].id;
                reply(&mut self.wire, Msg::Welcome { you, tick: self.tick, rate: 1.0 / self.dt });
            }
            Msg::Input { first, seen, list } => {
                let Some(p) = self.players.get_mut(&from) else { return };
                p.quiet = 0.0;
                p.seen = seen.min(self.tick);
                p.inputs.clear();
                let q = self.queue.entry(p.id).or_default();
                let newest = q.back().map_or(p.ack, |x| x.0);
                for (i, input) in list.into_iter().take(RESEND_INPUTS).enumerate() {
                    let n = first.wrapping_add(i as u32);
                    if n > newest {
                        q.push_back((n, input));
                    }
                }
            }
            Msg::Bye => self.drop(from, events),
            _ => {}
        }
    }

    fn snapshots(&mut self) {
        for (addr, p) in &self.players {
            let Some(me) = self.entities.get(&p.id) else { continue };
            // Режем на пакеты до 1200 байт: такие проходят везде без дробления.
            let (mut parts, mut now, mut size) = (vec![], vec![], 0);
            for (id, s) in self.entities.iter().filter(|(id, s)| **id == p.id || self.rules.sees(me, s)) {
                let n = pack(&(id, s)).len();
                if size + n > PACKET - 32 && !now.is_empty() {
                    parts.push(std::mem::take(&mut now));
                    size = 0;
                }
                size += n;
                now.push((*id, s.clone()));
            }
            parts.push(now);
            let count = parts.len().min(255) as u8;
            for (i, list) in parts.into_iter().take(255).enumerate() {
                let data = pack(&Msg::<R::State, R::Input>::Snap { tick: self.tick, ack: p.ack, part: i as u8, parts: count, list });
                self.sent += data.len() as u64;
                let _ = self.wire.send(*addr, &data);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Connecting,
    Online(Id),
    Refused(String),
    Lost,
}

pub struct Client<R: Rules, W: Wire> {
    pub rules: R,
    wire: W,
    server: SocketAddr,
    game: u64,
    name: String,
    pub status: Status,
    pub dt: f32,
    seq: u32,
    pending: VecDeque<(u32, R::Input)>,
    /// Свой предмет с учётом ещё не подтверждённого ввода.
    pub me: Option<R::State>,
    snaps: VecDeque<(Tick, BTreeMap<Id, R::State>)>,
    building: Option<(Tick, u8, BTreeMap<Id, R::State>, u32)>,
    clock: f32,
    quiet: f32,
    since: f32,
    pub delay: f32,
    pub corrections: u32,
    pub events: Vec<(String, Vec<u8>)>,
}

impl<R: Rules, W: Wire> Client<R, W> {
    pub fn new(rules: R, wire: W, server: SocketAddr, game: u64, name: &str) -> Self {
        Client { rules, wire, server, game, name: name.into(), status: Status::Connecting, dt: 1.0 / 60.0, seq: 0, pending: VecDeque::new(), me: None, snaps: VecDeque::new(), building: None, clock: 0.0, quiet: 0.0, since: 1.0, delay: 6.0, corrections: 0, events: vec![] }
    }
    fn send(&mut self, m: &Msg<R::State, R::Input>) {
        let _ = self.wire.send(self.server, &pack(m));
    }
    pub fn leave(&mut self) {
        self.send(&Msg::Bye);
        self.status = Status::Lost;
    }

    /// Один тик клиента: принять, предсказать, отправить.
    pub fn step(&mut self, input: R::Input) {
        self.quiet += self.dt;
        self.since += self.dt;
        while let Some((from, data)) = self.wire.receive() {
            if from == self.server && let Ok(m) = postcard::from_bytes(&data) {
                self.quiet = 0.0;
                self.receive(m);
            }
        }
        match self.status {
            Status::Connecting if self.since > 0.25 => {
                self.since = 0.0;
                self.send(&Msg::Hello { game: self.game, name: self.name.clone(), pad: vec![0; 64] });
            }
            Status::Online(_) if self.quiet > TIMEOUT => self.status = Status::Lost,
            Status::Online(_) => {
                self.clock += 1.0;
                self.seq += 1;
                if let Some(me) = &mut self.me {
                    self.rules.step(me, &input, self.dt);
                }
                self.pending.push_back((self.seq, input));
                if self.pending.len() > 240 {
                    self.pending.pop_front();
                }
                // Последние нажатия повторяем в каждом пакете: потеря пакета не теряет нажатие.
                let from = self.pending.len().saturating_sub(RESEND_INPUTS);
                let list: Vec<_> = self.pending.iter().skip(from).map(|x| x.1.clone()).collect();
                let first = self.pending[from].0;
                let seen = self.shown().max(0.0) as Tick;
                self.send(&Msg::Input { first, seen, list });
            }
            _ => {}
        }
    }

    fn shown(&self) -> f32 {
        self.clock - self.delay
    }

    fn receive(&mut self, m: Msg<R::State, R::Input>) {
        match m {
            Msg::Challenge { key } if self.status == Status::Connecting => self.send(&Msg::Prove { game: self.game, name: self.name.clone(), key }),
            Msg::Refuse { why } if self.status == Status::Connecting => self.status = Status::Refused(why),
            Msg::Welcome { you, tick, rate } if self.status == Status::Connecting => {
                self.status = Status::Online(you);
                self.dt = 1.0 / rate.clamp(1.0, 1000.0);
                self.clock = tick as f32;
            }
            Msg::Event { name, data } => self.events.push((name, data)),
            Msg::Snap { tick, ack, part, parts, list } => {
                if self.snaps.back().is_some_and(|s| s.0 >= tick) {
                    return;
                }
                let b = match &mut self.building {
                    Some(b) if b.0 == tick => b,
                    Some(b) if b.0 > tick => return,
                    b => b.insert((tick, 0, BTreeMap::new(), ack)),
                };
                let _ = part;
                b.1 += 1;
                b.2.extend(list);
                if b.1 < parts {
                    return;
                }
                let (_, _, world, ack) = self.building.take().unwrap();
                if let Status::Online(me) = self.status && let Some(truth) = world.get(&me) {
                    self.reconcile(truth.clone(), ack);
                }
                // Часы подтягиваются к серверу понемногу, чтобы движение не дёргалось.
                let gap = tick as f32 - self.clock;
                self.clock += if gap.abs() > 30.0 { gap } else { gap * 0.1 };
                self.snaps.push_back((tick, world));
                if self.snaps.len() > 32 {
                    self.snaps.pop_front();
                }
            }
            _ => {}
        }
    }

    fn reconcile(&mut self, mut truth: R::State, ack: u32) {
        while self.pending.front().is_some_and(|p| p.0 <= ack) {
            self.pending.pop_front();
        }
        for (_, i) in &self.pending {
            self.rules.step(&mut truth, i, self.dt);
        }
        self.me = Some(match &self.me {
            Some(old) => {
                let e = self.rules.error(old, &truth);
                if e > 1.0 {
                    self.corrections += 1;
                    truth
                } else if e > 0.0 {
                    self.rules.blend(old, &truth, 0.2)
                } else {
                    truth
                }
            }
            None => truth,
        });
    }

    /// Мир для показа: свой предмет предсказан, чужие сглажены.
    pub fn view(&self) -> BTreeMap<Id, R::State> {
        let at = self.shown();
        let after = self.snaps.iter().position(|s| s.0 as f32 >= at);
        let mut out = match after {
            Some(0) => self.snaps[0].1.clone(),
            Some(i) => {
                let (a, b) = (&self.snaps[i - 1], &self.snaps[i]);
                let t = (at - a.0 as f32) / (b.0 - a.0).max(1) as f32;
                b.1.iter().map(|(id, s)| (*id, a.1.get(id).map_or_else(|| s.clone(), |x| self.rules.blend(x, s, t)))).collect()
            }
            None => self.snaps.back().map(|s| s.1.clone()).unwrap_or_default(),
        };
        if let (Status::Online(id), Some(me)) = (&self.status, &self.me) {
            out.insert(*id, me.clone());
        }
        out
    }
    pub fn waiting(&self) -> usize {
        self.pending.len()
    }
}

/// Открыть порт сервера.
pub fn listen(addr: &str) -> io::Result<Net> {
    Net::new(UdpSocket::bind(addr)?)
}

#[cfg(test)]
mod tests;
