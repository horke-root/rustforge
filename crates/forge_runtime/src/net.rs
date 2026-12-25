//! Сетевая игра поверх `forge_net`: сервер решает, клиент предсказывает.
//!
//! Правила движения общие для обеих сторон и считаются только из состояния и ввода, поэтому предсказание совпадает с сервером.
//! Стены берутся из неподвижных ящиков сцены.
use crate::host::{list3, number};
use crate::registry::*;
use crate::{Game, Mode, Parts, Step};
use bevy::prelude::*;
use forge_net::{Client, Id, Net, Rules, Server, ServerEvent, Status};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub p: [f32; 3],
    pub v: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub ground: bool,
    pub hp: i16,
    pub score: u16,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Input {
    pub go: [i8; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fire: bool,
}
#[derive(Clone, Debug)]
pub struct Mover {
    pub speed: f32,
    pub jump: f32,
    pub gravity: f32,
    pub radius: f32,
    pub height: f32,
    /// Летает: без притяжения, вверх и вниз по вводу.
    pub fly: bool,
    pub sight: f32,
    pub walls: Vec<(Vec3, Vec3)>,
}
impl Default for Mover {
    fn default() -> Self {
        Mover { speed: 7.0, jump: 7.0, gravity: 20.0, radius: 0.4, height: 1.8, fly: false, sight: 300.0, walls: vec![] }
    }
}
fn sane(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}
impl Rules for Mover {
    type State = State;
    type Input = Input;
    fn step(&self, s: &mut State, i: &Input, dt: f32) {
        s.yaw = sane(i.yaw) % std::f32::consts::TAU;
        s.pitch = sane(i.pitch).clamp(-1.55, 1.55);
        let go = Vec3::new(i.go[0] as f32, i.go[1] as f32, i.go[2] as f32) / 127.0;
        let flat = Quat::from_rotation_y(s.yaw) * Vec3::new(go.x, 0.0, go.z).clamp_length_max(1.0) * self.speed;
        let mut v = Vec3::from(s.v);
        let k = (12.0 * dt).min(1.0);
        v.x += (flat.x - v.x) * k;
        v.z += (flat.z - v.z) * k;
        if self.fly {
            v.y += (go.y * self.speed - v.y) * k;
        } else {
            v.y -= self.gravity * dt;
            if s.ground && go.y > 0.5 { v.y = self.jump }
        }
        let mut p = Vec3::from(s.p);
        s.ground = false;
        // По одной оси: вдоль стены можно скользить.
        for axis in [0, 2, 1] {
            p[axis] += v[axis] * dt;
            for (min, max) in &self.walls {
                let (a, b) = (*min - Vec3::new(self.radius, self.height, self.radius), *max + Vec3::new(self.radius, 0.0, self.radius));
                if p.cmpgt(a).all() && p.cmplt(b).all() {
                    if axis == 1 && v.y <= 0.0 { s.ground = true }
                    p[axis] = if v[axis] > 0.0 { a[axis] } else { b[axis] };
                    v[axis] = 0.0;
                }
            }
        }
        (s.p, s.v) = (p.into(), v.into());
    }
    fn blend(&self, a: &State, b: &State, t: f32) -> State {
        let turn = (b.yaw - a.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        State { p: Vec3::from(a.p).lerp(b.p.into(), t).into(), v: Vec3::from(a.v).lerp(b.v.into(), t).into(), yaw: a.yaw + turn * t, pitch: a.pitch + (b.pitch - a.pitch) * t, ..b.clone() }
    }
    fn error(&self, a: &State, b: &State) -> f32 {
        Vec3::from(a.p).distance(b.p.into()) / 1.0
    }
    fn sees(&self, me: &State, other: &State) -> bool {
        Vec3::from(me.p).distance(other.p.into()) < self.sight
    }
}
/// Попал ли луч из глаз стрелка в столб игрока.
pub fn hits(from: Vec3, dir: Vec3, s: &State, m: &Mover) -> Option<f32> {
    let c = Vec3::from(s.p) + Vec3::Y * m.height * 0.5;
    let (half, inv) = (Vec3::new(m.radius, m.height * 0.5, m.radius), dir.recip());
    slab(from, inv, c - half, c + half)
}
fn slab(from: Vec3, inv: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let (a, b) = ((min - from) * inv, (max - from) * inv);
    let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
    (near <= far && far > 0.0).then_some(near.max(0.0))
}

enum Side {
    Server(Box<Server<Mover, Net>>),
    Client(Box<Client<Mover, Net>>),
}
#[derive(Resource)]
pub struct Session {
    side: Side,
    prefab: String,
    shown: HashMap<Id, Entity>,
    owed: f32,
    dt: f32,
    pub input: Input,
    cool: HashMap<Id, f32>,
    status: Option<Status>,
}

pub fn plugin(app: &mut App) {
    let mut c = app.world_mut().resource_mut::<crate::host::Calls>();
    c.add("host_game", "порт, заготовка_игрока, правила?", "Открывает сервер на этом компьютере. Правила: speed, jump, gravity, fly, sight. Скрипты получают joined и left.", |w, a| {
        let rules = rules(w, a.get(2));
        let port = a.f(0, 7790.0) as u16;
        // Наружу сервер открывается только явно: public = true.
        let ip = if a.get(2)["public"] == json!(true) { "0.0.0.0" } else { "127.0.0.1" };
        // Симуляция играет рядом с живым сервером: его порт ей не нужен.
        let (ip, port) = if w.contains_resource::<crate::economy::Trial>() { ("127.0.0.1", 0) } else { (ip, port) };
        let wire = forge_net::listen(&format!("{ip}:{port}")).map_err(|e| format!("порт {port}: {e}"))?;
        let starts = starts(w);
        let mut n = 0;
        let s = Server::new(rules, wire, game_id(w), 60.0, move |_, _| { n += 1; State { p: starts[n % starts.len()], hp: 100, ..default() } });
        open(w, Side::Server(Box::new(s)), a.get(1), 1.0 / 60.0);
        Ok(Value::Null)
    });
    c.add("join_game", "адрес, заготовка_игрока, имя?, правила?", "Подключается к серверу. Скрипты получают online или refused.", |w, a| {
        if w.contains_resource::<crate::economy::Trial>() { return Err("в симуляции к чужим серверам не подключаются".into()) }
        let to = a.s(0)?;
        use std::net::ToSocketAddrs;
        let addr = to.to_socket_addrs().map_err(|e| format!("{to}: {e}"))?.next().ok_or("адрес не найден")?;
        let wire = forge_net::listen(if addr.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" }).map_err(|e| e.to_string())?;
        let c = Client::new(rules(w, a.get(3)), wire, addr, game_id(w), a.get(2).as_str().unwrap_or("игрок"));
        open(w, Side::Client(Box::new(c)), a.get(1), 1.0 / 60.0);
        Ok(Value::Null)
    });
    c.add("net_input", "движение, поворот, наклон, огонь", "Ввод игрока на этот кадр: движение от -1 до 1, углы в градусах.", |w, a| {
        let g = a.v3(0).clamp(Vec3::NEG_ONE, Vec3::ONE) * 127.0;
        let i = Input { go: [g.x as i8, g.y as i8, g.z as i8], yaw: a.f(1, 0.0).to_radians(), pitch: a.f(2, 0.0).to_radians(), fire: a.get(3) == &json!(true) };
        if let Some(mut s) = w.get_resource_mut::<Session>() { s.input = i }
        Ok(Value::Null)
    });
    c.add("net_me", "", "Моя сущность, место, жизнь и счёт в сетевой игре или nil.", |w, _| {
        let Some(s) = w.get_resource::<Session>() else { return Ok(Value::Null) };
        let Side::Client(c) = &s.side else { return Ok(Value::Null) };
        let (Status::Online(id), Some(me)) = (&c.status, &c.me) else { return Ok(Value::Null) };
        Ok(json!({ "entity": s.shown.get(id).map(|e| number(*e)), "pos": list3(me.p.into()), "hp": me.hp, "score": me.score, "ground": me.ground, "waiting": c.waiting(), "fixes": c.corrections }))
    });
    c.add("net_leave", "", "Выходит из сетевой игры.", |w, _| { close(w); Ok(Value::Null) });
    app.add_systems(Update, tick.in_set(Step::Systems).run_if(crate::runs));
    app.add_systems(Last, |w: &mut World| if w.contains_resource::<Session>() && !w.resource::<Mode>().play { close(w) });
}
fn game_id(w: &World) -> u64 {
    w.resource::<Game>().project.name.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}
fn rules(w: &mut World, v: &Value) -> Mover {
    let by = Mover::default();
    let f = |k: &str, d: f32| v[k].as_f64().map_or(d, |x| x as f32);
    let walls = places(w).into_iter().filter(|(p, _)| p.0.contains_key("collider") && !p.0.contains_key("character") && p.0.get("body").is_none_or(|b| b["kind"] == "fixed")).map(|(p, t)| {
        let m = p.0.get("mesh");
        let s = m.and_then(|m| m.get("size")).map_or(Vec3::ONE, to_vec3) * t.compute_transform().scale;
        let s = if m.is_some_and(|m| m["shape"] == "plane") { Vec3::new(s.x, 0.02, s.z) } else { s };
        // Повёрнутый ящик берём целиком вместе с углами.
        let r = Mat3::from_quat(t.rotation());
        let half = (r.x_axis.abs() * s.x + r.y_axis.abs() * s.y + r.z_axis.abs() * s.z) * 0.5;
        (t.translation() - half, t.translation() + half)
    }).collect();
    Mover { speed: f("speed", by.speed), jump: f("jump", by.jump), gravity: f("gravity", by.gravity), radius: f("radius", by.radius), height: f("height", by.height), fly: v["fly"] == json!(true), sight: f("sight", by.sight), walls }
}
/// Части и места всех сущностей. Считаем сами: скрипт мог открыть игру в том же кадре, когда сцена только появилась.
fn places(w: &mut World) -> Vec<(Parts, GlobalTransform)> {
    let list: Vec<(Entity, Parts)> = w.query::<(Entity, &Parts)>().iter(w).map(|(e, p)| (e, p.clone())).collect();
    list.into_iter().map(|(e, p)| { let g = crate::level::world(w, e); (p, g) }).collect()
}
/// Места появления: сущности с меткой start.
fn starts(w: &mut World) -> Vec<[f32; 3]> {
    let v: Vec<[f32; 3]> = places(w).into_iter().filter(|(p, _)| p.0.get("tag").is_some_and(|t| t["tags"].as_str().is_some_and(|s| s.split_whitespace().any(|x| x == "start")))).map(|(_, t)| t.translation().into()).collect();
    if v.is_empty() { vec![[0.0, 1.0, 0.0]] } else { v }
}
fn open(w: &mut World, side: Side, prefab: &Value, dt: f32) {
    close(w);
    w.insert_resource(Session { side, prefab: prefab.as_str().unwrap_or("").into(), shown: HashMap::new(), owed: 0.0, dt, input: Input::default(), cool: HashMap::new(), status: None });
}
fn close(w: &mut World) {
    let Some(mut s) = w.remove_resource::<Session>() else { return };
    if let Side::Client(c) = &mut s.side { c.leave() }
    for e in s.shown.into_values() { if let Ok(e) = w.get_entity_mut(e) { e.despawn() } }
}

fn tick(w: &mut World) {
    let Some(mut s) = w.remove_resource::<Session>() else { return };
    s.owed = (s.owed + w.resource::<Time>().delta_secs()).min(0.25);
    let mut mail = vec![];
    while s.owed >= s.dt {
        s.owed -= s.dt;
        let dt = s.dt;
        match &mut s.side {
            Side::Server(v) => {
                for e in v.step() {
                    match e { ServerEvent::Joined(id, name) => mail.push(("joined", json!({ "id": id, "name": name }))), ServerEvent::Left(id) => mail.push(("left", json!({ "id": id }))) }
                }
                s.cool.values_mut().for_each(|c| *c -= dt);
                let shots: Vec<Id> = v.players().map(|p| p.id).filter(|id| v.input(*id).is_some_and(|i| i.fire) && s.cool.get(id).is_none_or(|c| *c <= 0.0)).collect();
                for id in shots {
                    s.cool.insert(id, 0.18);
                    let Some(me) = v.entities.get(&id).cloned() else { continue };
                    let from = Vec3::from(me.p) + Vec3::Y * v.rules.height * 0.88;
                    let dir = Quat::from_euler(EulerRot::YXZ, me.yaw, me.pitch, 0.0) * Vec3::NEG_Z;
                    let wall = v.rules.walls.iter().filter_map(|(a, b)| slab(from, dir.recip(), *a, *b)).fold(f32::MAX, f32::min);
                    // Проверяем там, где цель была на экране стрелка.
                    let hit = v.as_seen_by(id).iter().filter(|(k, s)| **k != id && s.hp > 0).filter_map(|(k, s)| Some((*k, hits(from, dir, s, &v.rules)?))).filter(|h| h.1 < wall).min_by(|a, b| a.1.total_cmp(&b.1));
                    v.event("shot", serde_json::to_vec(&json!({ "start": list3(from), "end": list3(from + dir * hit.map_or(wall.min(200.0), |h| h.1)), "who": id })).unwrap_or_default());
                    if let Some((target, _)) = hit && let Some(t) = v.entities.get_mut(&target) {
                        t.hp -= 20;
                        if t.hp <= 0 {
                            (t.hp, t.p, t.v) = (100, [0.0, 3.0, 0.0], [0.0; 3]);
                            if let Some(m) = v.entities.get_mut(&id) { m.score += 1 }
                            mail.push(("killed", json!({ "who": target, "by": id })));
                        }
                    }
                }
            }
            Side::Client(c) => {
                c.step(s.input);
                for (name, data) in c.events.drain(..) { if name == "shot" { mail.push(("shot", serde_json::from_slice(&data).unwrap_or_default())) } }
                if s.status.as_ref() != Some(&c.status) {
                    s.status = Some(c.status.clone());
                    match &c.status { Status::Online(id) => { s.dt = c.dt; mail.push(("online", json!({ "id": id }))) } Status::Refused(why) => mail.push(("refused", json!(why))), Status::Lost => mail.push(("lost", Value::Null)), _ => {} }
                }
            }
        }
    }
    let view = match &s.side { Side::Server(v) => v.entities.clone(), Side::Client(c) => c.view() };
    s.shown.retain(|id, e| { let keep = view.contains_key(id); if !keep && let Ok(x) = w.get_entity_mut(*e) { x.despawn() } keep });
    for (id, st) in &view {
        let e = *s.shown.entry(*id).or_insert_with(|| crate::level::prefab(w, &s.prefab, &Map::new()).unwrap_or_else(|x| { crate::log::push("error", "сеть", x); w.spawn((Transform::default(), Visibility::default())).id() }));
        if let Some(mut t) = w.get_mut::<Transform>(e) { t.translation = st.p.into(); t.rotation = Quat::from_rotation_y(st.yaw); }
    }
    let mut m = w.resource_mut::<crate::host::Mail>();
    for (n, v) in mail { m.0.push((None, n.into(), v)) }
    w.insert_resource(s);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn walls_stop_and_floor_holds() {
        let m = Mover { walls: vec![(Vec3::new(-50.0, -1.0, -50.0), Vec3::new(50.0, 0.0, 50.0)), (Vec3::new(3.0, 0.0, -5.0), Vec3::new(4.0, 5.0, 5.0))], ..default() };
        let mut s = State { p: [0.0, 1.0, 0.0], ..default() };
        for _ in 0..240 { m.step(&mut s, &Input { go: [127, 0, 0], ..default() }, 1.0 / 60.0) }
        assert!((s.p[0] - 2.6).abs() < 0.01 && s.p[1].abs() < 0.01 && s.ground, "{s:?}");
        m.step(&mut s, &Input { go: [0, 127, 0], yaw: f32::NAN, ..default() }, 1.0 / 60.0);
        assert!(s.v[1] > 5.0 && s.yaw == 0.0);
        let target = State { p: [0.0, 0.0, -10.0], ..default() };
        assert!(hits(Vec3::new(0.0, 1.5, 0.0), Vec3::new(0.0, 0.0, -1.0), &target, &m).is_some_and(|d| (d - 9.6).abs() < 0.01));
        assert!(hits(Vec3::new(1.0, 1.5, 0.0), Vec3::new(0.0, 0.0, -1.0), &target, &m).is_none());
    }
}
