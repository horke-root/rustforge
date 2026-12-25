//! Частицы на процессоре. Просто, одинаково на всех платформах; десятки тысяч частиц на сцену.
use crate::registry::*;
use crate::visual::Rng;
use crate::{Mode, Step};
use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

#[derive(Clone, Copy)]
struct Dot {
    p: Vec3,
    v: Vec3,
    age: f32,
    life: f32,
    k: f32,
}
#[derive(Component)]
struct Emitter {
    rate: f32,
    burst: u32,
    life: f32,
    speed: f32,
    spread: f32,
    radius: f32,
    gravity: Vec3,
    drag: f32,
    size: (f32, f32),
    color: (LinearRgba, LinearRgba),
    local: bool,
    limit: usize,
    dots: Vec<Dot>,
    owed: f32,
    rng: Rng,
    view: Option<Entity>,
}
#[derive(Component)]
struct View;

pub fn plugin(app: &mut App) {
    add_seen(app, "particles", "Частицы", "Вид", "Огонь, дым, искры, след двигателя.", vec![
        num("rate", "Частиц в секунду", 60.0, 0.0, 20000.0),
        int("burst", "Залп при появлении", 0, 0, 20000),
        num("life", "Живут, секунд", 1.5, 0.01, 600.0),
        num("speed", "Скорость", 2.0, 0.0, 10000.0),
        num("spread", "Разброс, градусов", 25.0, 0.0, 180.0),
        num("radius", "Размер источника", 0.1, 0.0, 10000.0),
        axes("gravity", "Ускорение", [0.0, 0.0, 0.0]),
        num("drag", "Торможение", 0.0, 0.0, 50.0),
        num("size", "Размер в начале", 0.2, 0.0, 1000.0),
        num("endSize", "Размер в конце", 0.0, 0.0, 1000.0),
        color("color", "Цвет в начале", "#FFB45A"),
        color("endColor", "Цвет в конце", "#FF3A0000"),
        num("glow", "Яркость", 4.0, 0.0, 1000.0),
        choice("blend", "Смешивание", &["add", "alpha"]),
        flag("local", "Летят вместе с предметом", false),
        asset("texture", "Картинка", "png"),
        int("limit", "Не больше", 5000, 1, 100000),
    ], |w, e, p| {
        clear(w, e);
        let glow = p.f("glow");
        let c = |k: &str| { let c = p.color(k).to_linear(); LinearRgba { red: c.red * glow, green: c.green * glow, blue: c.blue * glow, alpha: c.alpha } };
        let texture = p.s("texture");
        let image = if texture.is_empty() { soft(w) } else { w.resource::<AssetServer>().load(texture) };
        let mesh = w.resource_mut::<Assets<Mesh>>().add(empty());
        let mat = w.resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial { unlit: true, base_color_texture: Some(image), alpha_mode: if p.s("blend") == "add" { AlphaMode::Add } else { AlphaMode::Blend }, cull_mode: None, double_sided: true, fog_enabled: true, ..default() });
        let view = w.spawn((View, Mesh3d(mesh), MeshMaterial3d(mat), NoFrustumCulling, NotShadowCaster, Transform::default())).id();
        w.entity_mut(e).insert(Emitter {
            rate: p.f("rate"), burst: p.f("burst") as u32, life: p.f("life"), speed: p.f("speed"), spread: p.f("spread").to_radians(), radius: p.f("radius"), gravity: p.v3("gravity"), drag: p.f("drag"),
            size: (p.f("size"), p.f("endSize")), color: (c("color"), c("endColor")), local: p.b("local"), limit: p.f("limit") as usize, dots: vec![], owed: 0.0, rng: Rng(e.to_bits()), view: Some(view),
        });
    }, |w, e| { clear(w, e); w.entity_mut(e).remove::<Emitter>(); });
    if dry(app) { return }
    app.add_systems(Update, (tick, orphan).chain().in_set(Step::Show));
}
fn clear(w: &mut World, e: Entity) {
    if let Some(v) = w.get::<Emitter>(e).and_then(|x| x.view) && let Ok(v) = w.get_entity_mut(v) { v.despawn() }
}
fn orphan(mut commands: Commands, views: Query<Entity, With<View>>, all: Query<&Emitter>) {
    let used: std::collections::HashSet<Entity> = all.iter().filter_map(|e| e.view).collect();
    views.iter().filter(|v| !used.contains(v)).for_each(|v| commands.entity(v).despawn());
}
fn empty() -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3])
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 1.0, 0.0]; 3])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; 3])
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0f32; 4]; 3])
        .with_inserted_indices(Indices::U32(vec![0, 1, 2]))
}
#[derive(Resource)]
struct Soft(Handle<Image>);
/// Мягкое круглое пятно: картинка для частиц без картинки.
fn soft(w: &mut World) -> Handle<Image> {
    if let Some(s) = w.get_resource::<Soft>() {
        return s.0.clone();
    }
    const N: usize = 64;
    let data = (0..N * N).flat_map(|i| {
        let d = Vec2::new((i % N) as f32 + 0.5, (i / N) as f32 + 0.5) / N as f32 * 2.0 - 1.0;
        let a = (1.0 - d.length()).clamp(0.0, 1.0).powi(2);
        [255, 255, 255, (a * 255.0) as u8]
    }).collect();
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let h = w.resource_mut::<Assets<Image>>().add(Image::new(Extent3d { width: N as u32, height: N as u32, depth_or_array_layers: 1 }, TextureDimension::D2, data, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD));
    w.insert_resource(Soft(h.clone()));
    h
}

fn tick(time: Res<Time>, mode: Res<Mode>, mut q: Query<(&mut Emitter, &GlobalTransform, &InheritedVisibility)>, mut views: Query<(&Mesh3d, &mut Transform), With<View>>, mut meshes: ResMut<Assets<Mesh>>, cams: Query<(&GlobalTransform, &Camera), With<Camera3d>>) {
    // В правке частицы тоже живут: иначе их не настроить на глаз.
    let dt = if mode.play && !mode.runs() { 0.0 } else { time.delta_secs().min(0.05) };
    let eye = cams.iter().filter(|c| c.1.is_active).max_by_key(|c| c.1.order).map_or(Quat::IDENTITY, |c| c.0.rotation());
    q.par_iter_mut().for_each(|(mut m, t, see)| {
        let m = &mut *m;
        let (g, drag) = (m.gravity * dt, (-m.drag * dt).exp());
        for d in &mut m.dots {
            d.age += dt;
            d.v = (d.v + g) * drag;
            d.p += d.v * dt;
        }
        m.dots.retain(|d| d.age < d.life);
        if !see.get() { return }
        m.owed += m.rate * dt + std::mem::take(&mut m.burst) as f32;
        let turn = if m.local { Quat::IDENTITY } else { t.rotation() };
        let at = if m.local { Vec3::ZERO } else { t.translation() };
        while m.owed >= 1.0 && m.dots.len() < m.limit {
            m.owed -= 1.0;
            let (a, tilt) = (m.rng.f() * std::f32::consts::TAU, m.rng.f().sqrt() * m.spread);
            // Летят вдоль «вверх» источника.
            let dir = turn * Vec3::new(tilt.sin() * a.cos(), tilt.cos(), tilt.sin() * a.sin());
            let off = Vec3::new(m.rng.range(-1.0, 1.0), m.rng.range(-1.0, 1.0), m.rng.range(-1.0, 1.0)).normalize_or_zero() * m.rng.f() * m.radius;
            let (k, life) = (m.rng.range(0.7, 1.3), m.life * m.rng.range(0.7, 1.0));
            m.dots.push(Dot { p: at + turn * off, v: dir * m.speed * m.rng.range(0.6, 1.0), age: 0.0, life, k });
        }
        m.owed = m.owed.min(1.0);
    });
    for (m, t, _) in &q {
        let Some((h, mut place)) = m.view.and_then(|v| views.get_mut(v).ok()) else { continue };
        *place = if m.local { t.compute_transform() } else { Transform::IDENTITY };
        let Some(mut mesh) = meshes.get_mut(&h.0) else { continue };
        let back = if m.local { t.rotation().inverse() * eye } else { eye };
        let (x, y) = (back * Vec3::X * 0.5, back * Vec3::Y * 0.5);
        let n = m.dots.len();
        let (mut pos, mut uv, mut col, mut idx) = (Vec::with_capacity(n * 4 + 3), Vec::with_capacity(n * 4 + 3), Vec::with_capacity(n * 4 + 3), Vec::with_capacity(n * 6 + 3));
        for d in &m.dots {
            let k = d.age / d.life;
            let s = (m.size.0 + (m.size.1 - m.size.0) * k) * d.k;
            let mut c = m.color.0.mix(&m.color.1, k);
            // Появляется плавно, без хлопка.
            c.alpha *= (d.age * 12.0).min(1.0);
            let i = pos.len() as u32;
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                pos.push((d.p + (x * a + y * b) * s).to_array());
                uv.push([(a + 1.0) * 0.5, (1.0 - b) * 0.5]);
                col.push(c.to_f32_array());
            }
            idx.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
        }
        if n == 0 {
            pos.extend([[0.0; 3]; 3]);
            uv.extend([[0.0; 2]; 3]);
            col.extend([[0.0; 4]; 3]);
            idx.extend([0, 1, 2]);
        }
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 1.0, 0.0]; pos.len()]);
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, col);
        mesh.insert_indices(Indices::U32(idx));
    }
}
