//! Навигация в игре: карта проходимости строится по столкновениям сцены, агенты по ней ходят.
use crate::host::list3;
use crate::registry::*;
use crate::Step;
use bevy::prelude::*;
use forge_nav::{Grid, avoid};
use serde_json::{Value, json};

#[derive(Resource, Default)]
pub struct Map(pub Option<Grid>);

#[derive(Component)]
struct Area {
    size: Vec3,
    cell: f32,
    climb: f32,
    radius: f32,
    wait: u32,
}
#[derive(Component)]
struct Agent {
    speed: f32,
    radius: f32,
    path: Vec<[f32; 3]>,
    at: usize,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Map>();
    add(app, "navmap", "Карта проходимости", "Навигация", "Прямоугольник, внутри которого агенты ищут путь. Строится сама по столкновениям.", vec![
        axes("size", "Размер области", [60.0, 20.0, 60.0]),
        num("cell", "Ячейка, м", 0.4, 0.05, 50.0),
        num("climb", "Высота ступени, м", 0.5, 0.0, 10.0),
        num("radius", "Толщина идущего, м", 0.4, 0.0, 10.0),
    ], |w, e, p| {
        w.entity_mut(e).insert(Area { size: p.v3("size"), cell: p.f("cell"), climb: p.f("climb"), radius: p.f("radius"), wait: 4 });
    }, |w, e| { w.entity_mut(e).remove::<Area>(); });
    add(app, "agent", "Идущий", "Навигация", "Ходит по карте проходимости и обходит других. Цель даёт скрипт: self.entity:go(точка).", vec![
        num("speed", "Скорость", 3.0, 0.0, 1000.0),
        num("radius", "Толщина", 0.4, 0.01, 10.0),
    ], |w, e, p| {
        let (speed, radius) = (p.f("speed"), p.f("radius"));
        w.entity_mut(e).insert(Agent { speed, radius, path: vec![], at: 0 });
    }, |w, e| { w.entity_mut(e).remove::<Agent>(); });
    let mut c = app.world_mut().resource_mut::<crate::host::Calls>();
    c.add("go", "сущность, точка", "Отправляет идущего к точке. Вернёт, нашёлся ли путь. По приходу скрипт получит arrived.", |w, a| {
        let (e, to) = (a.entity(w, 0)?, a.v3(1));
        let from = w.get::<Transform>(e).map_or(Vec3::ZERO, |t| t.translation);
        let path = w.resource::<Map>().0.as_ref().ok_or("карты проходимости ещё нет: добавьте компонент navmap")?.path(from.into(), to.into());
        let ok = path.is_some();
        if let Some(mut x) = w.get_mut::<Agent>(e) { x.path = path.unwrap_or_default(); x.at = 1; }
        Ok(json!(ok))
    });
    c.add("stop", "сущность", "Останавливает идущего.", |w, a| { let e = a.entity(w, 0)?; if let Some(mut x) = w.get_mut::<Agent>(e) { x.path.clear() } Ok(Value::Null) });
    c.add("path", "откуда, куда", "Путь списком точек или nil.", |w, a| {
        let p = w.resource::<Map>().0.as_ref().ok_or("карты проходимости ещё нет")?.path(a.v3(0).into(), a.v3(1).into());
        Ok(p.map_or(Value::Null, |p| p.into_iter().map(|p| list3(p.into())).collect()))
    });
    app.add_systems(Update, (build, walk).chain().in_set(Step::Systems).run_if(crate::runs));
}

fn build(w: &mut World) {
    let mut todo = None;
    for (mut a, t) in w.query::<(&mut Area, &GlobalTransform)>().iter_mut(w) {
        // Физике нужно несколько кадров, чтобы узнать о стенах.
        if a.wait > 0 {
            a.wait -= 1;
            if a.wait == 0 { todo = Some((t.translation(), a.size, a.cell, a.climb, a.radius)) }
        }
    }
    let Some((at, size, cell, climb, radius)) = todo else { return };
    let (nx, nz) = (((size.x / cell).ceil() as usize).clamp(1, 1024), ((size.z / cell).ceil() as usize).clamp(1, 1024));
    let mut g = Grid::new([at.x - size.x / 2.0, at.z - size.z / 2.0], cell, nx, nz, climb);
    #[cfg(any(feature = "physics2d", feature = "physics3d"))]
    {
        let ray = w.get_resource::<crate::physics::Bodies>().and_then(|b| b.ray.first().copied());
        if let Some(ray) = ray {
            let top = at.y + size.y / 2.0;
            for i in 0..nx * nz {
                let p = g.point(i);
                g.floor[i] = match ray(w, Vec3::new(p[0], top, p[2]), Vec3::NEG_Y, size.y, None) {
                    Some(h) if h.normal.y > 0.6 && !moving(w, h.entity) => h.point.y,
                    Some(h) if moving(w, h.entity) => p[1].max(at.y),
                    _ => f32::NAN,
                };
            }
        }
    }
    // Край обрыва и стены закрываем на толщину идущего.
    let r = (radius / cell).ceil() as i32;
    let old = g.floor.clone();
    for i in 0..old.len() {
        let (x, z) = ((i % nx) as i32, (i / nx) as i32);
        let near_wall = (-r..=r).any(|dz| (-r..=r).any(|dx| {
            let (a, b) = (x + dx, z + dz);
            if a < 0 || b < 0 || a >= nx as i32 || b >= nz as i32 || dx * dx + dz * dz > r * r { return false }
            let h = old[b as usize * nx + a as usize];
            h.is_nan() || h - old[i] > climb * (dx.abs().max(dz.abs()) as f32)
        }));
        if near_wall { g.floor[i] = f32::NAN }
    }
    w.resource_mut::<Map>().0 = Some(g);
}
#[cfg(any(feature = "physics2d", feature = "physics3d"))]
fn moving(w: &World, e: Entity) -> bool {
    w.get::<Agent>(e).is_some() || w.get::<crate::Parts>(e).is_some_and(|p| p.0.contains_key("character") || p.0.get("body").is_some_and(|b| b["kind"].as_str().unwrap_or("dynamic") != "fixed"))
}

fn walk(time: Res<Time>, map: Res<Map>, mut mail: ResMut<crate::host::Mail>, mut q: Query<(Entity, &mut Agent, &mut Transform)>) {
    let dt = time.delta_secs().min(0.05);
    let all: Vec<(Entity, [f32; 3], f32)> = q.iter().map(|(e, a, t)| (e, t.translation.into(), a.radius)).collect();
    // Соседей ищем по клеткам, а не перебором: тысяча идущих не станет миллионом проверок.
    let mut cells: std::collections::HashMap<(i32, i32), Vec<usize>> = Default::default();
    let size = all.iter().map(|a| a.2).fold(0.5f32, f32::max) * 4.0;
    let of = |p: [f32; 3]| ((p[0] / size).floor() as i32, (p[2] / size).floor() as i32);
    for (i, a) in all.iter().enumerate() { cells.entry(of(a.1)).or_default().push(i) }
    for (e, mut a, mut t) in &mut q {
        let Some(goal) = a.path.get(a.at).copied() else { continue };
        let mut d = Vec3::from(goal) - t.translation;
        d.y = 0.0;
        let last = a.at + 1 == a.path.len();
        if d.length() < if last { 0.15 + a.speed * dt } else { a.radius.max(a.speed * dt) } {
            a.at += 1;
            if last {
                a.path.clear();
                mail.0.push((Some(e), "arrived".into(), list3(t.translation)));
            }
            continue;
        }
        let me: [f32; 3] = t.translation.into();
        let c = of(me);
        let near: Vec<_> = (-1..=1).flat_map(|x| (-1..=1).map(move |z| (c.0 + x, c.1 + z))).filter_map(|k| cells.get(&k)).flatten().filter(|i| all[**i].0 != e).map(|i| (all[*i].1, all[*i].2)).collect();
        let v: Vec3 = avoid(me, (d.normalize() * a.speed).into(), a.radius, &near).into();
        t.translation += v * dt;
        if let Some(g) = &map.0 && let Some(h) = g.cell_at(t.translation.into()).map(|i| g.floor[i]).filter(|h| !h.is_nan()) {
            let y = t.translation.y;
            t.translation.y = y + (h - y) * (dt * 12.0).min(1.0);
        }
        if v.length_squared() > 1e-6 {
            let look = Quat::from_rotation_arc(Vec3::NEG_Z, v.normalize());
            let k = (dt * 10.0).min(1.0);
            t.rotation = t.rotation.slerp(look, k);
        }
    }
}
