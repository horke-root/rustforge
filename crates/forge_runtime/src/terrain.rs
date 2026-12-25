//! Бесконечная земля: считается кусками вокруг камеры в свободных потоках.
use crate::registry::*;
use crate::visual::{GameCamera, fbm};
use crate::Step;
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future::poll_once};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Shape {
    pub seed: u32,
    pub height: f32,
    pub scale: f32,
    pub octaves: u32,
    pub ridge: f32,
    pub flat: f32,
}
impl Shape {
    pub fn height(&self, x: f32, z: f32) -> f32 {
        let p = Vec3::new(x / self.scale, 0.37, z / self.scale);
        let soft = fbm(p, self.seed, self.octaves);
        let sharp = 1.0 - (fbm(p * 1.3 + 17.0, self.seed + 77, self.octaves) * 2.0 - 1.0).abs();
        let h = soft * (1.0 - self.ridge) + sharp * sharp * self.ridge;
        // Ниже уровня flat всё ровно: там строят и ходят.
        ((h - self.flat) / (1.0 - self.flat).max(0.01)).max(0.0) * self.height
    }
}
#[derive(Component)]
struct Land {
    shape: Shape,
    chunk: f32,
    view: i32,
    cells: u32,
    colors: [LinearRgba; 3],
    solid: bool,
    material: Handle<StandardMaterial>,
    /// Кусок, его подробность.
    have: HashMap<(i32, i32), (Entity, u32)>,
}
/// Форма земли отдельно от её кусков: меняется, только когда землю настроили.
#[derive(Component)]
struct Soil(Shape);
/// Россыпь на земле: ставится заново, когда земля появилась или сменилась.
#[derive(Component)]
pub struct Waiting(pub serde_json::Value);
/// Земля глазами россыпи.
pub struct Under {
    shape: Shape,
    base: Vec3,
    /// Где в мире стоит сама россыпь.
    pub shift: Vec3,
}
impl Under {
    /// Место на земле под этой точкой россыпи и куда там смотрит «вверх».
    pub fn point(&self, at: Vec3) -> (Vec3, Vec3) {
        let (x, z) = (at.x + self.shift.x - self.base.x, at.z + self.shift.z - self.base.z);
        let h = |x, z| self.shape.height(x, z);
        const D: f32 = 0.5;
        (Vec3::new(x + self.base.x, h(x, z) + self.base.y, z + self.base.z), Vec3::new(h(x - D, z) - h(x + D, z), D * 2.0, h(x, z - D) - h(x, z + D)).normalize())
    }
}
/// Земля сцены, если она уже есть. Поворот и размер россыпи не учитываются: на земле они не нужны.
pub fn under(w: &mut World, e: Entity) -> Option<Under> {
    let mut shift = Vec3::ZERO;
    let mut at = Some(e);
    while let Some(x) = at { shift += w.get::<Transform>(x).map_or(Vec3::ZERO, |t| t.translation); at = w.get::<ChildOf>(x).map(|c| c.0); }
    w.query::<(&Soil, &Transform)>().iter(w).next().map(|(l, t)| Under { shape: l.0.clone(), base: t.translation, shift })
}
/// Земля или место россыпи сменились: расставляем заново.
fn plant(mut commands: Commands, lands: Query<(), (With<Soil>, Or<(Changed<Soil>, Changed<Transform>)>)>, moved: Query<(), (With<Waiting>, Changed<Transform>)>, all: Query<(Entity, &Waiting)>) {
    for (e, x) in &all {
        if lands.is_empty() && !moved.contains(e) { continue }
        let raw = x.0.clone();
        commands.queue(move |w: &mut World| {
            let Some((apply, fields)) = w.resource::<Registry>().get("scatter").map(|c| (c.apply, c.fields.clone())) else { return };
            if w.get_entity(e).is_ok() { apply(w, e, &P { raw: &raw, fields: &fields }) }
        });
    }
}
#[derive(Component)]
struct Making(Task<(Mesh, Option<Vec<Vec3>>, Vec<[u32; 3]>)>);

pub fn plugin(app: &mut App) {
    // Земля нужна и серверу: по ней ходят.
    if dry(app) { app.init_asset::<StandardMaterial>(); }
    add(app, "terrain", "Ландшафт", "Мир", "Бесконечная земля по номеру варианта. Подгружается вокруг камеры, вдали грубее.", vec![
        int("seed", "Номер варианта", 1, 0, 1_000_000),
        num("height", "Высота гор", 40.0, 0.0, 10000.0),
        num("scale", "Ширина гор", 160.0, 1.0, 100000.0),
        int("octaves", "Мелкие детали", 6, 1, 10),
        num("ridge", "Острые хребты", 0.4, 0.0, 1.0),
        num("flat", "Ровная земля", 0.35, 0.0, 0.95),
        num("chunk", "Размер куска, м", 64.0, 4.0, 4096.0),
        int("view", "Видно кусков", 6, 1, 32),
        int("cells", "Клеток в куске", 48, 4, 128),
        color("low", "Цвет низин", "#5E6B3A"),
        color("steep", "Цвет скал", "#6A625A"),
        color("high", "Цвет вершин", "#E8EAEE"),
        flag("solid", "Можно ходить", true),
    ], |w, e, p| {
        w.entity_mut(e).despawn_related::<Children>();
        let material = w.resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial { perceptual_roughness: 0.95, reflectance: 0.2, ..default() });
        let shape = Shape { seed: p.f("seed") as u32, height: p.f("height"), scale: p.f("scale").max(1.0), octaves: p.f("octaves") as u32, ridge: p.f("ridge"), flat: p.f("flat") };
        w.entity_mut(e).insert((Soil(shape.clone()), Land {
            shape,
            chunk: p.f("chunk"), view: p.f("view") as i32, cells: p.f("cells") as u32, colors: [p.color("low").to_linear(), p.color("steep").to_linear(), p.color("high").to_linear()], solid: p.b("solid"), material, have: HashMap::new(),
        }));
    }, |w, e| { w.entity_mut(e).remove::<(Land, Soil)>().despawn_related::<Children>(); });
    app.world_mut().resource_mut::<crate::host::Calls>().add("ground", "x, z", "Высота ландшафта в этой точке.", |w, a| {
        let (x, z) = (a.f(0, 0.0), a.f(1, 0.0));
        Ok(w.query::<(&Land, &GlobalTransform)>().iter(w).next().map_or(serde_json::Value::Null, |(l, t)| serde_json::json!(l.shape.height(x - t.translation().x, z - t.translation().z) + t.translation().y)))
    });
    app.add_systems(Update, (plan, finish, plant).chain().in_set(Step::Show));
}

fn plan(mut commands: Commands, mut lands: Query<(Entity, &mut Land, &GlobalTransform)>, cams: Query<(&GlobalTransform, &Camera), With<Camera3d>>, game: Query<&GlobalTransform, With<GameCamera>>, mode: Res<crate::Mode>, dry: Option<Res<Dry>>, walkers: Query<(&GlobalTransform, &crate::Parts)>) {
    let eye = if mode.play { game.iter().next() } else { None }.or_else(|| cams.iter().filter(|c| c.1.is_active).max_by_key(|c| c.1.order).map(|c| c.0)).map_or(Vec3::ZERO, |t| t.translation());
    // Без окна смотреть некому: земля нужна только под персонажами, зато под всеми.
    let eyes: Vec<Vec3> = if dry.is_some() { walkers.iter().filter(|w| w.1.0.contains_key("character")).map(|w| w.0.translation()).chain([eye]).collect() } else { vec![eye] };
    for (e, mut l, t) in &mut lands {
        let at: Vec<(i32, i32)> = eyes.iter().map(|x| { let p = (x - t.translation()) / l.chunk; (p.x.floor() as i32, p.z.floor() as i32) }).collect();
        let r = if dry.is_some() { 1 } else { l.view };
        l.have.retain(|(x, z), (c, _)| { let keep = at.iter().any(|(cx, cz)| (x - cx).abs() <= r + 1 && (z - cz).abs() <= r + 1); if !keep { commands.entity(*c).try_despawn(); } keep });
        let mut todo: Vec<(i32, i32, i32)> = at.iter().flat_map(|&(cx, cz)| (-r..=r).flat_map(|z| (-r..=r).map(move |x| (x, z))).filter(|(x, z)| x * x + z * z <= r * r + 1).map(move |(x, z)| (x.abs().max(z.abs()), cx + x, cz + z))).collect();
        // Сначала то, что под ногами.
        todo.sort();
        let mut budget = if dry.is_some() { usize::MAX } else { 4 };
        for (d, x, z) in todo {
            let cells = (l.cells >> (d / 2).min(3)).max(4);
            let old = l.have.get(&(x, z)).copied();
            if old.is_some_and(|o| o.1 == cells) {
                continue;
            }
            if budget == 0 { break }
            budget -= 1;
            let (shape, size, colors, solid) = (l.shape.clone(), l.chunk, l.colors, l.solid && d <= 1);
            let task = AsyncComputeTaskPool::get().spawn(async move { chunk(&shape, x, z, size, cells, colors, solid) });
            let c = match old { Some((c, _)) => c, None => commands.spawn((Transform::from_xyz(x as f32 * size, 0.0, z as f32 * size), Visibility::default(), ChildOf(e))).id() };
            commands.entity(c).try_insert((Making(task), MeshMaterial3d(l.material.clone())));
            l.have.insert((x, z), (c, cells));
        }
    }
}
fn finish(mut commands: Commands, mut q: Query<(Entity, &mut Making)>, mut meshes: ResMut<Assets<Mesh>>, dry: Option<Res<Dry>>) {
    for (e, mut m) in &mut q {
        // Симуляция идёт быстрее настоящего времени, поэтому землю она ждёт.
        let Some((mesh, points, tris)) = (if dry.is_some() { Some(block_on(&mut m.0)) } else { block_on(poll_once(&mut m.0)) }) else { continue };
        let mut x = commands.entity(e);
        x.try_insert(Mesh3d(meshes.add(mesh))).try_remove::<Making>();
        #[cfg(feature = "physics3d")]
        if let Some(p) = points && let Ok(c) = bevy_rapier3d::prelude::Collider::trimesh(p, tris) { x.try_insert(c); }
        #[cfg(not(feature = "physics3d"))]
        let _ = (points, tris);
    }
}

fn chunk(s: &Shape, cx: i32, cz: i32, size: f32, n: u32, colors: [LinearRgba; 3], solid: bool) -> (Mesh, Option<Vec<Vec3>>, Vec<[u32; 3]>) {
    let step = size / n as f32;
    let w = n + 3;
    // Ряд с каждой стороны про запас: нормали на стыке совпадают, а край уходит юбкой вниз и закрывает щели.
    let h: Vec<f32> = (0..w * w).map(|i| s.height(cx as f32 * size + (i % w) as f32 * step - step, cz as f32 * size + (i / w) as f32 * step - step)).collect();
    let (mut pos, mut nor, mut col, mut uv) = (vec![], vec![], vec![], vec![]);
    for z in 0..w {
        for x in 0..w {
            let at = |x: u32, z: u32| h[(z.min(w - 1) * w + x.min(w - 1)) as usize];
            let skirt = x == 0 || z == 0 || x == w - 1 || z == w - 1;
            let (ix, iz) = (x.clamp(1, w - 2), z.clamp(1, w - 2));
            let y = at(ix, iz);
            let normal = Vec3::new(at(ix - 1, iz) - at(ix + 1, iz), 2.0 * step, at(ix, iz - 1) - at(ix, iz + 1)).normalize();
            let p = Vec3::new((ix - 1) as f32 * step, if skirt { y - step * 2.0 } else { y }, (iz - 1) as f32 * step);
            let rock = ((0.86 - normal.y) * 6.0).clamp(0.0, 1.0);
            let snow = ((y / s.height.max(0.01) - 0.62) * 6.0).clamp(0.0, 1.0) * (1.0 - rock * 0.8);
            let tint = 0.85 + 0.3 * fbm(Vec3::new(cx as f32 * size + p.x, y, cz as f32 * size + p.z) * 0.15, s.seed + 5, 3);
            let c = colors[0].mix(&colors[1], rock).mix(&colors[2], snow) * tint;
            pos.push(p.to_array());
            nor.push(normal.to_array());
            col.push([c.red, c.green, c.blue, 1.0]);
            uv.push([p.x / size, p.z / size]);
        }
    }
    let mut tris = vec![];
    for z in 0..w - 1 {
        for x in 0..w - 1 {
            let i = z * w + x;
            tris.push([i, i + w, i + 1]);
            tris.push([i + 1, i + w, i + w + 1]);
        }
    }
    let points = solid.then(|| pos.iter().map(|p| Vec3::from(*p)).collect());
    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(tris.iter().flatten().copied().collect()));
    (mesh, points, if solid { tris } else { vec![] })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neighbours_meet_without_cracks() {
        let s = Shape { seed: 3, height: 40.0, scale: 100.0, octaves: 5, ridge: 0.4, flat: 0.3 };
        let edge = |cx, x: usize| { let (_, p, _) = chunk(&s, cx, 0, 32.0, 16, [LinearRgba::WHITE; 3], true); let p = p.unwrap(); (1..18).map(|z| p[z * 19 + x].y).collect::<Vec<_>>() };
        assert_eq!(edge(0, 17), edge(1, 1));
        assert!(s.height(1.5, 9.0).is_finite());
    }
}
