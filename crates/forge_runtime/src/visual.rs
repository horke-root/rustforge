//! Всё, что видно: формы, модели, материалы, свет, камеры, небо, спрайты, уровни детализации.
use crate::registry::*;
use crate::{Game, Mode, Parts, Step};
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers, VisibilityRange};
use bevy::camera::{Hdr, RenderTarget};
use bevy::image::{ImageAddressMode, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::*;
use bevy::shader::ShaderRef;
use bevy::world_serialization::{WorldAssetRoot, WorldInstanceReady};
use forge_core::{Field, Type};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

/// Камера игры. Камера редактора её не носит.
#[derive(Component)]
pub struct GameCamera;
#[derive(Component)]
pub struct Flat;

/// Готовые формы и материалы: одинаковые не создаются дважды, и видеокарта рисует их одной пачкой.
#[derive(Resource, Default)]
pub struct Cache {
    meshes: HashMap<String, Handle<Mesh>>,
    materials: HashMap<String, Handle<StandardMaterial>>,
    shaders: HashMap<String, Handle<ShaderMaterial>>,
}

/// Небо и воздух сцены. Камеры читают его каждый кадр.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Air {
    pub sky: String,
    pub fog: f32,
    pub fog_color: Color,
}
impl Default for Air {
    fn default() -> Self {
        Air { sky: "color".into(), fog: 0.0, fog_color: Color::WHITE }
    }
}

/// Графика под силу устройства. auto решает по видеокарте.
#[derive(Resource, Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Quality {
    Low,
    Medium,
    High,
    Ultra,
}

pub fn plugin(app: &mut App) {
    describe(app);
    let name = app.world().resource::<Game>().project.settings.get("graphics").and_then(|g| g.get("quality")).and_then(Value::as_str).unwrap_or("auto").to_string();
    let quality = match name.as_str() { "low" => Some(Quality::Low), "medium" => Some(Quality::Medium), "high" => Some(Quality::High), "ultra" => Some(Quality::Ultra), _ => None };
    app.init_resource::<Cache>().init_resource::<Air>().insert_resource(quality.unwrap_or(Quality::High));
    if quality.is_none() {
        app.add_systems(Startup, guess);
    }
    app.add_plugins(MaterialPlugin::<ShaderMaterial>::default());
    crate::upscale::plugin(app);
    app.init_asset_loader::<crate::visual_shader::load::Loader>();
    #[cfg(feature = "raytracing")]
    if extra(app, "raytracing") {
        app.add_plugins(bevy::solari::SolariPlugins);
        app.add_systems(Update, traced.in_set(Step::Show));
    }
    #[cfg(feature = "virtual_geometry")]
    if extra(app, "virtualGeometry") {
        app.add_plugins(bevy::pbr::experimental::meshlet::MeshletPlugin { cluster_buffer_slots: 1 << 15 });
        app.add_systems(Update, dense.in_set(Step::Show));
    }
    app.add_systems(Update, (cameras, air, sprites, auto_lod, lod_ready, sky_follow).in_set(Step::Show)).add_observer(ready);
}
#[cfg(any(feature = "raytracing", feature = "virtual_geometry"))]
fn extra(app: &App, key: &str) -> bool {
    app.world().resource::<Game>().project.settings.get("graphics").and_then(|g| g.get(key)) == Some(&Value::Bool(true))
}

fn guess(info: Option<Res<bevy::render::renderer::RenderAdapterInfo>>, mut q: ResMut<Quality>) {
    use bevy::render::render_resource::*;
    let Some(i) = info else { return };
    *q = match format!("{:?}", i.device_type).as_str() { "DiscreteGpu" => Quality::High, "IntegratedGpu" => Quality::Medium,
        // Браузер видеокарту не называет: берём середину.
        _ if cfg!(target_arch = "wasm32") => Quality::Medium, _ => Quality::Low };
    let _ = std::marker::PhantomData::<Buffer>;
    crate::log::push("info", "графика", format!("{}, {:?}. Качество: {:?}", i.name, i.backend, *q));
}

/// Описания компонентов нужны и серверу без окна, и нейросети.
pub fn describe(app: &mut App) {
    let material = |app: &mut App| {
        add(app, "material", "Материал", "Вид", "Физически точный материал. Цвет, металл и шероховатость хватает почти для всего.", vec![
            color("color", "Цвет", "#CCCCCC"),
            num("metallic", "Металл", 0.0, 0.0, 1.0),
            num("roughness", "Шероховатость", 0.6, 0.03, 1.0),
            color("emissive", "Свечение", "#000000"),
            num("glow", "Сила свечения", 1.0, 0.0, 1000.0),
            num("alpha", "Непрозрачность", 1.0, 0.0, 1.0),
            choice("blend", "Смешивание", &["auto", "add", "mask"]),
            asset("texture", "Картинка", "png,jpg"),
            asset("normal", "Карта нормалей", "png,jpg"),
            asset("surface", "Карта металла и шероховатости", "png,jpg"),
            num("tiling", "Повтор картинки", 1.0, 0.01, 1000.0),
            num("clearcoat", "Лак", 0.0, 0.0, 1.0),
            num("transmission", "Стекло", 0.0, 0.0, 1.0),
            flag("unlit", "Без света", false),
            flag("twoSided", "Видна с двух сторон", false),
            asset("shader", "Свой шейдер", "shader.json,wgsl,wesl").help("Файл заменяет обычный материал. Числа из «Параметры шейдера» приходят по порядку как p[0], p[1]…"),
            Field { fields: vec![Field::new("", Type::Any)], ..Field::new("params", Type::Map).title("Параметры шейдера").by(json!({})) },
        ], set_material, |w, e| { w.entity_mut(e).remove::<(MeshMaterial3d<StandardMaterial>, MeshMaterial3d<ShaderMaterial>)>(); if w.get::<Mesh3d>(e).is_some() { set_material(w, e, &P { raw: &json!({}), fields: &[] }) } });
    };
    add(app, "mesh", "Форма", "Вид", "Простая фигура: ящик, шар, плоскость.", vec![
        choice("shape", "Фигура", &["box", "sphere", "plane", "cylinder", "capsule", "cone", "torus", "quad", "rock"]),
        axes("size", "Размеры", [1.0; 3]),
        int("detail", "Подробность", 32, 3, 256),
        int("seed", "Номер варианта", 1, 0, 1_000_000).help("Для камня: другое число, другой камень."),
        flag("shadows", "Отбрасывает тень", true),
    ], set_mesh, |w, e| { w.entity_mut(e).remove::<(Mesh3d, MeshMaterial3d<StandardMaterial>, MeshMaterial3d<ShaderMaterial>)>(); });
    material(app);
    add(app, "model", "3D-модель", "Вид", "Файл glTF: модель вместе с материалами и анимацией.", vec![
        asset("file", "Файл", "glb,gltf"),
        flag("shadows", "Отбрасывает тень", true),
        flag("dense", "Виртуальная геометрия", false).help("Для очень подробных моделей: видеокарта сама выбирает детали. Нужна сборка с virtual_geometry."),
    ], set_model, |w, e| { w.entity_mut(e).remove::<(WorldAssetRoot, ModelFile)>().despawn_related::<Children>(); });
    add(app, "lod", "Детализация вдали", "Вид", "Вдали показывает упрощённую форму. Упрощает сам.", vec![
        num("near", "Полная форма до", 60.0, 1.0, 100000.0),
        num("far", "Упрощённая до", 0.0, 0.0, 1000000.0).help("0: видна всегда."),
        num("keep", "Оставить деталей", 0.25, 0.02, 0.9),
    ], |w, e, p| { w.entity_mut(e).insert(Lod { near: p.f("near"), far: p.f("far"), keep: p.f("keep") }).remove::<LodDone>(); }, |w, e| { w.entity_mut(e).remove::<(Lod, LodDone, VisibilityRange)>(); });
    add(app, "scatter", "Россыпь", "Мир", "Много копий в объёме: пояс астероидов, лес, обломки. Одинаковое число варианта даёт одинаковую россыпь.", vec![
        int("count", "Сколько", 50, 0, 20000),
        choice("area", "Объём", &["ball", "box", "ring", "disc"]),
        axes("size", "Размер области", [50.0, 10.0, 50.0]),
        num("small", "Самый маленький", 0.5, 0.01, 10000.0),
        num("big", "Самый большой", 2.0, 0.01, 10000.0),
        asset("file", "Модель", "glb,gltf").help("Пусто: камни."),
        color("color", "Цвет камней", "#6B625A"),
        int("seed", "Номер варианта", 1, 0, 1_000_000),
        flag("ground", "Ставить на ландшафт", false).help("Лес, трава, камни: стоят на земле и слушаются правил ниже."),
        num("slope", "Склон не круче, градусов", 90.0, 0.0, 90.0),
        num("low", "Не ниже", -100000.0, -100000.0, 100000.0),
        num("high", "Не выше", 100000.0, -100000.0, 100000.0),
        num("gap", "Расстояние между", 0.0, 0.0, 10000.0),
        num("patches", "Рощами", 0.0, 0.0, 1.0).help("0: ровно везде. Больше: растут пятнами с пустотами."),
        num("patch", "Ширина рощи, м", 40.0, 0.1, 100000.0),
        num("lean", "Наклон по склону", 0.0, 0.0, 1.0).help("0: деревья растут вверх. 1: камни лежат по земле."),
    ], set_scatter, |w, e| { w.entity_mut(e).remove::<(Scatter, crate::terrain::Waiting)>().despawn_related::<Children>(); });
    add(app, "light", "Свет", "Вид", "Солнце, лампа, прожектор или светящаяся панель.", vec![
        choice("kind", "Вид", &["point", "sun", "spot", "panel"]),
        color("color", "Цвет", "#FFFFFF"),
        num("power", "Яркость", 1.0, 0.0, 10000.0).help("1: обычная для этого вида света."),
        num("range", "Дальность", 30.0, 0.1, 100000.0),
        num("angle", "Угол прожектора", 35.0, 1.0, 85.0),
        axes("size", "Размер панели", [2.0, 1.0, 0.0]),
        flag("shadows", "Тени", true),
    ], set_light, |w, e| { w.entity_mut(e).remove::<(PointLight, SpotLight, DirectionalLight, RectLight)>(); });
    add(app, "camera", "Камера", "Вид", "Глаза игры. Для 2D выберите вид 2d.", vec![
        choice("kind", "Вид", &["3d", "2d", "ortho"]),
        num("fov", "Угол обзора", 60.0, 5.0, 150.0),
        num("height", "Высота кадра в метрах", 10.0, 0.01, 1_000_000.0).help("Для видов 2d и ortho."),
        num("near", "Ближняя граница", 0.1, 0.001, 100.0),
        num("far", "Дальняя граница", 5000.0, 1.0, 10_000_000.0),
        int("order", "Порядок", 0, -100, 100).help("Камера с большим числом рисует поверх."),
        num("exposure", "Экспозиция", 9.7, -10.0, 20.0),
        num("bloom", "Сияние ярких мест", 0.15, 0.0, 1.0),
        choice("tone", "Цветопередача", &["agx", "aces", "tony", "none"]),
        choice("smooth", "Сглаживание", &["auto", "taa", "smaa", "fxaa", "msaa", "off"]),
        flag("ao", "Затенение в углах", true),
        flag("reflections", "Отражения на экране", false),
        flag("contact", "Мелкие тени касания", false),
        num("focus", "Фокус", 0.0, 0.0, 100000.0).help("Расстояние резкости. 0: резко всё."),
        num("blur", "Размытие движения", 0.0, 0.0, 1.0),
    ], set_camera, |w, e| { w.entity_mut(e).remove::<(Camera3d, Camera2d, Camera, GameCamera, Look)>(); });
    add(app, "environment", "Окружение", "Мир", "Фон, общий свет и туман. Достаточно одного на сцену.", vec![
        choice("sky", "Небо", &["color", "air"]).help("air: настоящая атмосфера, цвет неба зависит от солнца."),
        color("background", "Цвет фона", "#1B1E24"),
        color("ambient", "Общий свет", "#FFFFFF"),
        num("power", "Сила общего света", 1.0, 0.0, 100.0),
        num("fog", "Туман", 0.0, 0.0, 1.0).help("Густота на метр."),
        color("fogColor", "Цвет тумана", "#8A93A0"),
    ], |w, _, p| {
        w.insert_resource(ClearColor(p.color("background")));
        w.insert_resource(GlobalAmbientLight { color: p.color("ambient"), brightness: p.f("power") * 200.0, ..default() });
        w.insert_resource(Air { sky: p.s("sky"), fog: p.f("fog"), fog_color: p.color("fogColor") });
    }, |w, _| { w.insert_resource(Air::default()); });
    add(app, "sky", "Небо из шейдера", "Мир", "Сфера вокруг камеры со своим шейдером: космос, закат, туманность.", vec![
        asset("shader", "Шейдер", "shader.json,wgsl,wesl"),
        Field { fields: vec![Field::new("", Type::Any)], ..Field::new("params", Type::Map).title("Параметры").by(json!({})) },
    ], set_sky, |w, e| { w.entity_mut(e).remove::<(Mesh3d, MeshMaterial3d<ShaderMaterial>, Sky)>(); });
    add(app, "sprite", "Спрайт", "2D", "Картинка для 2D-игр. Кадры анимации лежат в одном файле сеткой.", vec![
        asset("image", "Картинка", "png,jpg"),
        axes("size", "Размер в метрах", [1.0, 1.0, 0.0]),
        color("color", "Окраска", "#FFFFFF"),
        int("columns", "Кадров в ряду", 1, 1, 256),
        int("rows", "Рядов", 1, 1, 256),
        int("first", "Первый кадр", 0, 0, 65535),
        int("last", "Последний кадр", 0, 0, 65535),
        num("fps", "Кадров в секунду", 8.0, 0.0, 120.0),
        flag("flip", "Отразить", false),
        flag("pixel", "Чёткие пиксели", false),
        num("tile", "Повторять каждые, м", 0.0, 0.0, 1000.0).help("Для земли и стен: картинка повторяется, а не тянется. 0: тянуть."),
    ], set_sprite, |w, e| { w.entity_mut(e).remove::<(Sprite, Frames)>(); });
    add(app, "label", "Надпись в мире", "2D", "Текст рядом с предметом, для 2D.", vec![
        Field::new("text", Type::Long).title("Текст").by("Текст".into()),
        num("size", "Высота букв в метрах", 0.5, 0.01, 1000.0),
        color("color", "Цвет", "#FFFFFF"),
    ], |w, e, p| {
        w.entity_mut(e).insert((Text2d::new(p.s("text")), TextFont { font_size: bevy::text::FontSize::Px(64.0), ..default() }, TextColor(p.color("color")), bevy::sprite::Anchor::CENTER));
        // Буквы рисуем крупно и уменьшаем: вблизи они остаются чёткими.
        if let Some(mut t) = w.get_mut::<Transform>(e) { t.scale = Vec3::splat(p.f("size") / 64.0) }
    }, |w, e| { w.entity_mut(e).remove::<(Text2d, TextFont, TextColor)>(); });
}

// --- Формы ---

pub fn shape(kind: &str, s: Vec3, detail: u32, seed: u32) -> Mesh {
    let r = s.x * 0.5;
    let d = detail.clamp(3, 256);
    let m = match kind {
        "sphere" => Sphere::new(0.5).mesh().uv(d, (d / 2).max(2)).scaled_by(s),
        "plane" => Plane3d::default().mesh().size(s.x, s.z).build(),
        "cylinder" => Cylinder::new(r, s.y).mesh().resolution(d).build(),
        "capsule" => Capsule3d::new(r, (s.y - s.x).max(0.0)).mesh().longitudes(d).latitudes((d / 2).max(4)).build(),
        "cone" => Cone { radius: r, height: s.y }.mesh().resolution(d).build(),
        "torus" => Torus { minor_radius: s.y * 0.5, major_radius: r }.mesh().major_resolution(d as usize).build(),
        "quad" => Rectangle::new(s.x, s.y).mesh().build(),
        "rock" => rock(seed, d.min(40)).scaled_by(s),
        _ => Cuboid::from_size(s).mesh().build(),
    };
    // Касательные нужны картам нормалей.
    m.clone().with_generated_tangents().unwrap_or(m)
}

pub fn noise(p: Vec3, seed: u32) -> f32 {
    let hash = |x: i32, y: i32, z: i32| {
        let mut h = seed.wrapping_mul(0x9E3779B1) ^ (x as u32).wrapping_mul(0x85EBCA77) ^ (y as u32).wrapping_mul(0xC2B2AE3D) ^ (z as u32).wrapping_mul(0x27D4EB2F);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A2D39);
        ((h ^ (h >> 15)) & 0xFFFFFF) as f32 / 16777215.0
    };
    let (i, f) = (p.floor(), p - p.floor());
    let u = f * f * (3.0 - 2.0 * f);
    let (x, y, z) = (i.x as i32, i.y as i32, i.z as i32);
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let layer = |z: i32| l(l(hash(x, y, z), hash(x + 1, y, z), u.x), l(hash(x, y + 1, z), hash(x + 1, y + 1, z), u.x), u.y);
    l(layer(z), layer(z + 1), u.z)
}
pub fn fbm(p: Vec3, seed: u32, octaves: u32) -> f32 {
    let (mut v, mut a, mut q, mut sum) = (0.0, 0.5, p, 0.0);
    for i in 0..octaves {
        v += a * noise(q, seed + i);
        sum += a;
        a *= 0.5;
        q *= 2.03;
    }
    if sum > 0.0 { v / sum } else { 0.0 }
}

fn rock(seed: u32, detail: u32) -> Mesh {
    let mut m = Sphere::new(0.5).mesh().ico((detail / 3).clamp(2, 12)).unwrap();
    let stretch = Vec3::new(0.75 + 0.5 * noise(Vec3::splat(0.5), seed), 0.65 + 0.4 * noise(Vec3::splat(3.5), seed), 0.75 + 0.5 * noise(Vec3::splat(7.5), seed));
    if let Some(VertexAttributeValues::Float32x3(v)) = m.attribute_mut(Mesh::ATTRIBUTE_POSITION) {
        for p in v {
            let d = Vec3::from(*p).normalize();
            let big = fbm(d * 1.7 + 11.0, seed, 3);
            let pits = (fbm(d * 5.0 + 3.0, seed + 9, 3) - 0.5).abs() * 0.35;
            *p = (d * stretch * (0.28 + 0.38 * big + pits)).into();
        }
    }
    m.compute_smooth_normals();
    m
}

fn key<K: std::fmt::Display>(id: K, p: &P) -> String {
    format!("{id}{}", p.raw)
}

fn set_mesh(w: &mut World, e: Entity, p: &P) {
    let Some(mut cache) = w.remove_resource::<Cache>() else { return };
    let h = cache.meshes.entry(key("m", p)).or_insert_with(|| w.resource_mut::<Assets<Mesh>>().add(shape(&p.s("shape"), p.v3("size"), p.f("detail") as u32, p.f("seed") as u32))).clone();
    w.insert_resource(cache);
    w.entity_mut(e).insert(Mesh3d(h)).remove::<bevy::camera::primitives::Aabb>();
    if p.b("shadows") { w.entity_mut(e).remove::<NotShadowCaster>(); } else { w.entity_mut(e).insert(NotShadowCaster); }
    if w.get::<Parts>(e).is_none_or(|p| !p.0.contains_key("material")) {
        set_material(w, e, &P { raw: &json!({}), fields: &[] });
    }
}

fn picture(w: &World, file: &str, srgb: bool, pixel: bool) -> Option<Handle<Image>> {
    (!file.is_empty()).then(|| {
        w.resource::<AssetServer>().load_builder().with_settings(move |s: &mut ImageLoaderSettings| {
            s.is_srgb = srgb;
            let base = if pixel { ImageSamplerDescriptor::nearest() } else { ImageSamplerDescriptor { anisotropy_clamp: 8, ..ImageSamplerDescriptor::linear() } };
            s.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor { address_mode_u: ImageAddressMode::Repeat, address_mode_v: ImageAddressMode::Repeat, ..base });
        }).load(file.to_string())
    })
}

fn set_material(w: &mut World, e: Entity, p: &P) {
    let shader = p.s("shader");
    if !shader.is_empty() {
        return shade(w, e, &shader, &p.get("params"), &p.s("texture"), if p.f("alpha") < 1.0 { AlphaMode::Blend } else if p.s("blend") == "add" { AlphaMode::Add } else { AlphaMode::Opaque });
    }
    let Some(mut cache) = w.remove_resource::<Cache>() else { return };
    let h = match cache.materials.get(&key("m", p)) {
        Some(h) => h.clone(),
        None => {
            let blank = p.fields.is_empty();
            let color = if blank { Color::srgb(0.8, 0.8, 0.8) } else { p.color("color") };
            let alpha = if blank { 1.0 } else { p.f("alpha") };
            let deferred = w.resource::<Quality>() >= &Quality::High;
            let m = StandardMaterial {
                base_color: color.with_alpha(color.alpha() * alpha),
                metallic: p.f("metallic"),
                perceptual_roughness: if blank { 0.6 } else { p.f("roughness") },
                emissive: if blank { LinearRgba::BLACK } else { p.color("emissive").to_linear() * p.f("glow") * 100.0 },
                base_color_texture: picture(w, &p.s("texture"), true, false),
                normal_map_texture: picture(w, &p.s("normal"), false, false),
                metallic_roughness_texture: picture(w, &p.s("surface"), false, false),
                uv_transform: bevy::math::Affine2::from_scale(Vec2::splat(if blank { 1.0 } else { p.f("tiling") })),
                clearcoat: p.f("clearcoat"),
                specular_transmission: p.f("transmission"),
                unlit: p.b("unlit"),
                double_sided: p.b("twoSided"),
                cull_mode: if p.b("twoSided") { None } else { Some(Face::Back) },
                alpha_mode: match p.s("blend").as_str() { "add" => AlphaMode::Add, "mask" => AlphaMode::Mask(0.5), _ if alpha < 1.0 => AlphaMode::Blend, _ => AlphaMode::Opaque },
                opaque_render_method: if deferred { bevy::material::OpaqueRendererMethod::Auto } else { bevy::material::OpaqueRendererMethod::Forward },
                ..default()
            };
            let h = w.resource_mut::<Assets<StandardMaterial>>().add(m);
            cache.materials.insert(key("m", p), h.clone());
            h
        }
    };
    w.insert_resource(cache);
    w.entity_mut(e).remove::<MeshMaterial3d<ShaderMaterial>>().insert(MeshMaterial3d(h));
}

// --- Свой шейдер ---

/// Материал, чей фрагментный шейдер: файл проекта. Меняешь файл, вид меняется сразу.
#[derive(Asset, TypePath, AsBindGroup, Clone)]
#[bind_group_data(ShaderKey)]
pub struct ShaderMaterial {
    #[uniform(0)]
    pub p: [Vec4; 16],
    #[texture(1)]
    #[sampler(2)]
    pub texture: Option<Handle<Image>>,
    pub alpha: AlphaMode,
    pub shader: Handle<Shader>,
}
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ShaderKey(AssetId<Shader>);
impl From<&ShaderMaterial> for ShaderKey {
    fn from(m: &ShaderMaterial) -> Self {
        SHADERS.lock().unwrap().get_or_insert_default().insert(m.shader.id(), m.shader.clone());
        ShaderKey(m.shader.id())
    }
}
static SHADERS: Mutex<Option<HashMap<AssetId<Shader>, Handle<Shader>>>> = Mutex::new(None);

impl Material for ShaderMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Default
    }
    fn alpha_mode(&self) -> AlphaMode {
        self.alpha
    }
    fn enable_prepass() -> bool {
        false
    }
    fn specialize(_: &bevy::pbr::MaterialPipeline, d: &mut RenderPipelineDescriptor, _: &bevy::mesh::MeshVertexBufferLayoutRef, key: bevy::pbr::MaterialPipelineKey<Self>) -> Result<(), SpecializedMeshPipelineError> {
        if let (Some(f), Some(h)) = (&mut d.fragment, SHADERS.lock().unwrap().as_ref().and_then(|m| m.get(&key.bind_group_data.0))) {
            f.shader = h.clone();
        }
        d.primitive.cull_mode = None;
        Ok(())
    }
}

/// Числа, цвета и векторы по порядку, каждый в своём vec4.
pub fn pack(params: &Value) -> [Vec4; 16] {
    let mut out = [Vec4::ZERO; 16];
    for (o, v) in out.iter_mut().zip(params.as_object().into_iter().flat_map(|m| m.values())) {
        *o = match v {
            Value::Number(n) => Vec4::splat(n.as_f64().unwrap_or(0.0) as f32),
            Value::Bool(b) => Vec4::splat(*b as u8 as f32),
            Value::String(_) => { let c = to_color(v).to_linear(); Vec4::new(c.red, c.green, c.blue, c.alpha) }
            Value::Array(a) => { let v = to_vec3(v); v.extend(a.get(3).and_then(Value::as_f64).unwrap_or(0.0) as f32) }
            _ => Vec4::ZERO,
        };
    }
    out
}
fn shade(w: &mut World, e: Entity, file: &str, params: &Value, texture: &str, alpha: AlphaMode) {
    // У графа имена настроек стоят на своих местах, а чего в материале нет, берётся из самого графа.
    let full = if crate::visual_shader::is(file) { crate::visual_shader::load::graph(w, file).map(|g| crate::visual_shader::fill(&g, params)) } else { None };
    let params = full.as_ref().unwrap_or(params);
    let Some(mut cache) = w.remove_resource::<Cache>() else { return };
    let k = format!("{file}|{params}|{texture}|{alpha:?}");
    let h = match cache.shaders.get(&k) {
        Some(h) => h.clone(),
        None => {
            let shader = w.resource::<AssetServer>().load(file.to_string());
            let texture = picture(w, texture, true, false);
            let h = w.resource_mut::<Assets<ShaderMaterial>>().add(ShaderMaterial { p: pack(params), texture, alpha, shader });
            cache.shaders.insert(k, h.clone());
            h
        }
    };
    w.insert_resource(cache);
    w.entity_mut(e).remove::<MeshMaterial3d<StandardMaterial>>().insert(MeshMaterial3d(h));
}

#[derive(Component)]
struct Sky;
fn set_sky(w: &mut World, e: Entity, p: &P) {
    if p.s("shader").is_empty() || !w.contains_resource::<Assets<Mesh>>() {
        return;
    }
    let ball = w.resource_mut::<Assets<Mesh>>().add(Sphere::new(1.0).mesh().uv(48, 24));
    w.entity_mut(e).insert((Mesh3d(ball), Sky, NoFrustumCulling, NotShadowCaster, NotShadowReceiver));
    shade(w, e, &p.s("shader"), &p.get("params"), "", AlphaMode::Opaque);
}
/// Небо всегда вокруг камеры и у самой дальней границы, поэтому никогда не закрывает предметы.
fn sky_follow(mut sky: Query<&mut Transform, (With<Sky>, Without<Camera3d>)>, cams: Query<(&GlobalTransform, &Projection, &Camera), With<Camera3d>>) {
    let Some((t, p, _)) = cams.iter().filter(|c| c.2.is_active).max_by_key(|c| c.2.order) else { return };
    for mut s in &mut sky {
        s.translation = t.translation();
        s.scale = Vec3::splat(p.far() * 0.95);
    }
}

// --- Модели ---

#[derive(Component, Clone)]
pub struct ModelFile {
    pub file: String,
    pub shadows: bool,
    pub dense: bool,
    pub ready: bool,
}
fn set_model(w: &mut World, e: Entity, p: &P) {
    let name = p.s("file");
    if name.is_empty() || !w.contains_resource::<AssetServer>() {
        return;
    }
    let file = w.resource::<Game>().model(&name);
    let scene = w.resource::<AssetServer>().load(GltfAssetLabel::Scene(0).from_asset(file.clone()));
    w.entity_mut(e).insert((WorldAssetRoot(scene), ModelFile { file, shadows: p.b("shadows"), dense: p.b("dense"), ready: false }));
}
fn ready(on: On<WorldInstanceReady>, mut models: Query<&mut ModelFile>, children: Query<&Children>, meshes: Query<(), With<Mesh3d>>, mut commands: Commands) {
    let Ok(mut m) = models.get_mut(on.entity) else { return };
    m.ready = true;
    for c in children.iter_descendants(on.entity).filter(|c| !m.shadows && meshes.contains(*c)) {
        commands.entity(c).insert(NotShadowCaster);
    }
    commands.entity(on.entity).remove::<LodDone>();
}

/// Лучи видят отдельную копию формы: ей нужны касательные, развёртка и длинные номера вершин.
#[cfg(feature = "raytracing")]
fn traced(mut commands: Commands, todo: Query<(Entity, Ref<Mesh3d>, Has<bevy::solari::prelude::RaytracingMesh3d>), (With<MeshMaterial3d<StandardMaterial>>, Without<LodMesh>)>, mut all: ResMut<Assets<Mesh>>, mut done: Local<HashMap<AssetId<Mesh>, Option<Handle<Mesh>>>>) {
    for (e, h, has) in todo.iter().filter(|x| !x.2 || x.1.is_changed()) {
        if !done.contains_key(&h.id()) {
            let Some(m) = all.get(&h.0) else { continue };
            let copy = trace_mesh(m);
            let made = copy.map(|m| all.add(m));
            done.insert(h.id(), made);
        }
        match &done[&h.id()] {
            Some(x) => { commands.entity(e).insert(bevy::solari::prelude::RaytracingMesh3d(x.clone())); }
            None if has => { commands.entity(e).remove::<bevy::solari::prelude::RaytracingMesh3d>(); }
            None => {}
        }
    }
}
#[cfg(feature = "raytracing")]
fn trace_mesh(m: &Mesh) -> Option<Mesh> {
    use bevy::mesh::{Indices, PrimitiveTopology};
    if m.primitive_topology() != PrimitiveTopology::TriangleList { return None }
    let place = m.attribute(Mesh::ATTRIBUTE_POSITION)?.clone();
    let count = place.len();
    let mut x = Mesh::new(PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::default());
    x.insert_indices(Indices::U32(match m.indices() { Some(i) => i.iter().map(|n| n as u32).collect(), None => (0..count as u32).collect() }));
    x.insert_attribute(Mesh::ATTRIBUTE_POSITION, place);
    match m.attribute(Mesh::ATTRIBUTE_NORMAL) { Some(n) => x.insert_attribute(Mesh::ATTRIBUTE_NORMAL, n.clone()), None => x.compute_smooth_normals() }
    x.insert_attribute(Mesh::ATTRIBUTE_UV_0, m.attribute(Mesh::ATTRIBUTE_UV_0).cloned().unwrap_or(vec![[0.0f32; 2]; count].into()));
    match m.attribute(Mesh::ATTRIBUTE_TANGENT) {
        Some(t) => x.insert_attribute(Mesh::ATTRIBUTE_TANGENT, t.clone()),
        None => if x.generate_tangents().is_err() { x.insert_attribute(Mesh::ATTRIBUTE_TANGENT, vec![[1.0f32, 0.0, 0.0, 1.0]; count]) },
    }
    Some(x)
}

#[cfg(feature = "virtual_geometry")]
fn dense(mut commands: Commands, looks: Query<&MeshMaterial3d<StandardMaterial>>, models: Query<(Entity, &ModelFile), Changed<ModelFile>>, children: Query<&Children>, meshes: Query<&Mesh3d>, all: Res<Assets<Mesh>>, mut out: ResMut<Assets<bevy::pbr::experimental::meshlet::MeshletMesh>>, mut done: Local<HashMap<AssetId<Mesh>, Handle<bevy::pbr::experimental::meshlet::MeshletMesh>>>) {
    use bevy::pbr::experimental::meshlet::{MeshletMesh, MeshletMesh3d};
    for (e, m) in models.iter().filter(|m| m.1.dense && m.1.ready) {
        for c in children.iter_descendants(e) {
            let Some((h, mesh)) = meshes.get(c).ok().and_then(|h| Some((h, all.get(&h.0)?))) else { continue };
            let ready = done.get(&h.id()).cloned().or_else(|| match MeshletMesh::from_mesh(mesh, bevy::pbr::experimental::meshlet::MESHLET_DEFAULT_VERTEX_POSITION_QUANTIZATION_FACTOR) {
                Ok(x) => { let h2 = out.add(x); done.insert(h.id(), h2.clone()); Some(h2) }
                Err(x) => { crate::log::push("warn", "графика", format!("{}: виртуальная геометрия не вышла: {x}", m.file)); None }
            });
            if let Some(h) = ready {
                // Новый предмет, а не замена на месте: вместе с Mesh3d Bevy забывает и материал.
                let Ok(look) = looks.get(c) else { continue };
                let new = commands.spawn((MeshletMesh3d(h), look.clone(), ChildOf(c))).id();
                if !m.shadows { commands.entity(new).insert(NotShadowCaster); }
                commands.entity(c).remove::<Mesh3d>();
            }
        }
    }
}

// --- Детализация ---

#[derive(Component, Clone)]
struct Lod {
    near: f32,
    far: f32,
    keep: f32,
}
#[derive(Component)]
struct LodDone;
#[derive(Component)]
struct LodMesh;
#[derive(Component)]
struct LodTask(bevy::tasks::Task<Option<Mesh>>, Lod);

fn auto_lod(mut commands: Commands, todo: Query<(Entity, &Lod, Option<&ModelFile>), Without<LodDone>>, children: Query<&Children>, meshes: Query<&Mesh3d, Without<LodMesh>>, old: Query<(), With<LodMesh>>, all: Res<Assets<Mesh>>) {
    for (e, lod, model) in &todo {
        if model.is_some_and(|m| !m.ready) {
            continue;
        }
        commands.entity(e).insert(LodDone);
        let list: Vec<Entity> = std::iter::once(e).chain(children.iter_descendants(e)).collect();
        for c in list {
            if old.contains(c) {
                commands.entity(c).despawn();
                continue;
            }
            let Some(m) = meshes.get(c).ok().and_then(|h| all.get(&h.0)) else { continue };
            let end = if lod.far > 0.0 { lod.far.max(lod.near) } else { 1e9 };
            if m.count_vertices() < 200 {
                commands.entity(c).insert(VisibilityRange::abrupt(0.0, end));
                continue;
            }
            let (m, keep) = (m.clone(), lod.keep);
            let task = bevy::tasks::AsyncComputeTaskPool::get().spawn(async move { simplify(&m, keep) });
            commands.entity(c).insert(LodTask(task, lod.clone()));
        }
    }
}
fn lod_ready(mut commands: Commands, mut tasks: Query<(Entity, &mut LodTask, Option<&MeshMaterial3d<StandardMaterial>>)>, mut meshes: ResMut<Assets<Mesh>>) {
    for (e, mut t, material) in &mut tasks {
        let Some(m) = bevy::tasks::block_on(bevy::tasks::futures_lite::future::poll_once(&mut t.0)) else { continue };
        let l = t.1.clone();
        commands.entity(e).remove::<LodTask>();
        let (Some(m), Some(mat)) = (m, material) else { continue };
        // Плавная смена на десятой части пути: без щелчка.
        let mix = l.near..l.near * 1.1;
        let far = if l.far > 0.0 { l.far.max(mix.end)..l.far.max(mix.end) * 1.1 } else { 1e9..1e9 };
        commands.entity(e).insert(VisibilityRange { start_margin: 0.0..0.0, end_margin: mix.clone(), use_aabb: false }).with_child((LodMesh, Mesh3d(meshes.add(m)), mat.clone(), VisibilityRange { start_margin: mix, end_margin: far, use_aabb: false }));
    }
}

/// Упрощение склейкой вершин по сетке. Не так точно, как лучшие методы, зато быстро, без рисков с лицензией и всегда получается.
pub fn simplify(m: &Mesh, keep: f32) -> Option<Mesh> {
    let Some(VertexAttributeValues::Float32x3(pos)) = m.attribute(Mesh::ATTRIBUTE_POSITION) else { return None };
    let uv = match m.attribute(Mesh::ATTRIBUTE_UV_0) { Some(VertexAttributeValues::Float32x2(v)) => Some(v), _ => None };
    let nor = match m.attribute(Mesh::ATTRIBUTE_NORMAL) { Some(VertexAttributeValues::Float32x3(v)) => Some(v), _ => None };
    let index: Vec<usize> = match m.indices() { Some(i) => i.iter().collect(), None => (0..pos.len()).collect() };
    let b = bevy::camera::primitives::Aabb::enclosing(pos.iter().map(|p| Vec3::from(*p)))?;
    let size = Vec3::from(b.half_extents) * 2.0;
    let min = Vec3::from(b.center) - Vec3::from(b.half_extents);
    // Поверхность делится на ячейки: их число примерно равно числу вершин.
    let want = (pos.len() as f32 * keep.clamp(0.01, 1.0)).max(24.0);
    let area = 2.0 * (size.x * size.y + size.y * size.z + size.x * size.z);
    let cell = (area / want).sqrt().max(1e-6);
    let mut cells: HashMap<(i32, i32, i32, u8), (Vec3, Vec3, Vec2, f32, u32)> = HashMap::new();
    let mut of = Vec::with_capacity(pos.len());
    for (i, p) in pos.iter().enumerate() {
        let p = Vec3::from(*p);
        let q = ((p - min) / cell).floor();
        let n = nor.map_or(Vec3::Y, |n| Vec3::from(n[i]));
        // Сторона нормали в ключе: тонкая стенка не слипнется в одну.
        let a = n.abs();
        let side = if a.x > a.y && a.x > a.z { (n.x > 0.0) as u8 } else if a.y > a.z { 2 + (n.y > 0.0) as u8 } else { 4 + (n.z > 0.0) as u8 };
        let next = cells.len() as u32;
        let c = cells.entry((q.x as i32, q.y as i32, q.z as i32, side)).or_insert((Vec3::ZERO, Vec3::ZERO, Vec2::ZERO, 0.0, next));
        c.0 += p;
        c.1 += n;
        c.2 += uv.map_or(Vec2::ZERO, |u| Vec2::from(u[i]));
        c.3 += 1.0;
        of.push(c.4);
    }
    let mut out = vec![([0.0f32; 3], [0.0f32; 3], [0.0f32; 2]); cells.len()];
    for c in cells.values() {
        out[c.4 as usize] = ((c.0 / c.3).into(), c.1.normalize_or(Vec3::Y).into(), (c.2 / c.3).into());
    }
    let mut tri = vec![];
    for t in index.chunks_exact(3) {
        let (a, b, c) = (of[t[0]], of[t[1]], of[t[2]]);
        if a != b && b != c && a != c { tri.extend([a, b, c]) }
    }
    if tri.is_empty() || tri.len() as f32 > index.len() as f32 * 0.9 {
        return None;
    }
    Some(Mesh::new(PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, out.iter().map(|v| v.0).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, out.iter().map(|v| v.1).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, out.iter().map(|v| v.2).collect::<Vec<_>>())
        .with_inserted_indices(Indices::U32(tri)))
}

// --- Россыпь ---

#[derive(Component)]
struct Scatter;
/// Условия для того, что растёт на земле. Правила отбора из O3DE (Gems/Vegetation), лицензия MIT:
/// Copyright (c) Contributors to the Open 3D Engine Project.
pub struct Rules {
    slope: f32,
    low: f32,
    high: f32,
    gap: f32,
    patches: f32,
    patch: f32,
    lean: f32,
    seed: u32,
    /// Уже занятые места: клетка размером с расстояние, чтобы не сравнивать всех со всеми.
    taken: HashMap<(i32, i32), Vec<Vec2>>,
}
impl Rules {
    fn of(p: &P) -> Rules {
        Rules { slope: p.f("slope").to_radians().cos(), low: p.f("low"), high: p.f("high"), gap: p.f("gap"), patches: p.f("patches"), patch: p.f("patch").max(0.1), lean: p.f("lean"), seed: p.f("seed") as u32, taken: HashMap::new() }
    }
    /// Наклон предмета, если место подходит.
    fn admit(&mut self, at: Vec3, normal: Vec3) -> Option<Quat> {
        if normal.y < self.slope - 1e-6 || at.y < self.low || at.y > self.high { return None }
        // Шум лежит около половины, поэтому порог растягиваем на его настоящий размах.
        if self.patches > 0.0 && fbm(Vec3::new(at.x, 0.0, at.z) / self.patch, self.seed ^ 0x51ED, 3) < 0.25 + self.patches * 0.45 { return None }
        if self.gap > 0.0 {
            let (p, c) = (Vec2::new(at.x, at.z), ((at.x / self.gap).floor() as i32, (at.z / self.gap).floor() as i32));
            for x in -1..=1 { for z in -1..=1 { if self.taken.get(&(c.0 + x, c.1 + z)).is_some_and(|l| l.iter().any(|o| o.distance_squared(p) < self.gap * self.gap)) { return None } } }
            self.taken.entry(c).or_default().push(p);
        }
        Some(Quat::from_rotation_arc(Vec3::Y, Vec3::Y.lerp(normal, self.lean).normalize_or(Vec3::Y)))
    }
}
pub struct Rng(pub u64);
impl Rng {
    pub fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}
fn set_scatter(w: &mut World, e: Entity, p: &P) {
    w.entity_mut(e).despawn_related::<Children>().insert(Scatter).remove::<crate::terrain::Waiting>();
    if !w.contains_resource::<Cache>() {
        return;
    }
    let (size, seed, area) = (p.v3("size"), p.f("seed") as u64, p.s("area"));
    let land = if p.b("ground") {
        let Some(l) = crate::terrain::under(w, e) else { w.entity_mut(e).insert(crate::terrain::Waiting(p.raw.clone())); return };
        w.entity_mut(e).insert(crate::terrain::Waiting(p.raw.clone()));
        Some(l)
    } else { None };
    let mut rules = Rules::of(p);
    let mut r = Rng(seed);
    let file = p.s("file");
    let scene = (!file.is_empty()).then(|| { let f = w.resource::<Game>().model(&file); w.resource::<AssetServer>().load(GltfAssetLabel::Scene(0).from_asset(f)) });
    // Восьми камней хватает: повёрнутые и растянутые, они кажутся разными.
    let rocks: Vec<Handle<Mesh>> = if scene.is_none() { (0..8).map(|i| w.resource_mut::<Assets<Mesh>>().add(rock(seed as u32 * 8 + i, 24))).collect() } else { vec![] };
    let stone = w.resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial { base_color: p.color("color"), perceptual_roughness: 0.92, ..default() });
    let count = p.f("count") as usize;
    let (mut i, mut tries) = (0, 0);
    // Подходящего места может не быть вовсе, поэтому попыток конечное число.
    while i < count && tries < count * 12 {
        tries += 1;
        let dir = Vec3::new(r.range(-1.0, 1.0), r.range(-1.0, 1.0), r.range(-1.0, 1.0));
        let at = match area.as_str() {
            "box" => dir * size * 0.5,
            "ring" => { let (a, d) = (r.f() * std::f32::consts::TAU, r.range(0.8, 1.0)); Vec3::new(a.cos() * d * size.x * 0.5, dir.y * size.y * 0.5, a.sin() * d * size.z * 0.5) }
            "disc" => { let (a, d) = (r.f() * std::f32::consts::TAU, r.f().sqrt()); Vec3::new(a.cos() * d * size.x * 0.5, dir.y * size.y * 0.5, a.sin() * d * size.z * 0.5) }
            _ => dir.normalize_or_zero() * r.f().cbrt() * size * 0.5,
        };
        let k = r.f();
        let (at, turn) = match &land {
            Some(l) => { let (at, up) = l.point(at); let Some(q) = rules.admit(at, up) else { continue }; (at - l.shift, q * Quat::from_rotation_y(r.f() * 6.28)) }
            None => (at, Quat::from_euler(EulerRot::XYZ, r.f() * 6.28, r.f() * 6.28, r.f() * 6.28)),
        };
        let t = Transform { translation: at, rotation: turn, scale: Vec3::splat(p.f("small") + (p.f("big") - p.f("small")) * k * k) };
        let c = match &scene {
            Some(s) => w.spawn((WorldAssetRoot(s.clone()), t, Visibility::default())).id(),
            None => w.spawn((Mesh3d(rocks[i % 8].clone()), MeshMaterial3d(stone.clone()), t)).id(),
        };
        w.entity_mut(c).insert(ChildOf(e));
        i += 1;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plants_choose_their_places() {
        let fields = vec![num("gap", "", 2.0, 0.0, 9.0), num("slope", "", 30.0, 0.0, 90.0), num("low", "", 0.0, 0.0, 9.0), num("high", "", 10.0, 0.0, 9.0), num("lean", "", 1.0, 0.0, 1.0)];
        let v = json!({});
        let mut r = Rules::of(&P { raw: &v, fields: &fields });
        let tilt = |d: f32| Quat::from_rotation_z(d.to_radians()) * Vec3::Y;
        assert!(r.admit(Vec3::Y, tilt(35.0)).is_none() && r.admit(Vec3::Y * 11.0, Vec3::Y).is_none() && r.admit(-Vec3::Y, Vec3::Y).is_none());
        let q = r.admit(Vec3::Y, tilt(20.0)).unwrap();
        assert!((q * Vec3::Y).distance(tilt(20.0)) < 1e-5);
        assert!(r.admit(Vec3::new(1.9, 1.0, 0.0), Vec3::Y).is_none() && r.admit(Vec3::new(-2.1, 1.0, 0.0), Vec3::Y).is_some());
        // Рощи: чем больше число, тем больше пустых мест.
        let share = |patches: f32| { let mut r = Rules { gap: 0.0, patches, patch: 10.0, ..Rules::of(&P { raw: &v, fields: &fields }) }; (0..2000).filter(|i| r.admit(Vec3::new((i % 50) as f32 * 3.0, 1.0, (i / 50) as f32 * 3.0), Vec3::Y).is_some()).count() };
        let (a, b, c) = (share(0.0), share(0.4), share(0.9));
        assert!(a == 2000 && b < 1700 && b > 300 && c < b / 2, "{a} {b} {c}");
    }
}

// --- Свет и камеры ---

fn set_light(w: &mut World, e: Entity, p: &P) {
    let (color, power, range) = (p.color("color"), p.f("power"), p.f("range"));
    let shadows = p.b("shadows") && w.get_resource::<Quality>().is_none_or(|q| *q > Quality::Low);
    let mut x = w.entity_mut(e);
    x.remove::<(PointLight, SpotLight, DirectionalLight, RectLight)>();
    // Единица яркости подобрана так, чтобы сцена с экспозицией по умолчанию выглядела освещённой.
    match p.s("kind").as_str() {
        "sun" => {
            x.insert((DirectionalLight { color, illuminance: 10_000.0 * power, shadow_maps_enabled: shadows, ..default() }, bevy::light::CascadeShadowConfigBuilder { maximum_distance: range.max(150.0), first_cascade_far_bound: 12.0, ..default() }.build()));
        }
        "spot" => { x.insert(SpotLight { color, intensity: 1_000_000.0 * power, range, outer_angle: p.f("angle").to_radians(), inner_angle: p.f("angle").to_radians() * 0.7, shadow_maps_enabled: shadows, ..default() }); }
        "panel" => { let s = p.v3("size"); x.insert(RectLight { color, intensity: 1_000_000.0 * power, range, width: s.x, height: s.y }); }
        _ => { x.insert(PointLight { color, intensity: 500_000.0 * power, range, shadow_maps_enabled: shadows, ..default() }); }
    }
}

/// Настройки картинки камеры. Накладываются отдельно: зависят от качества и от неба.
#[derive(Component, Clone, Debug)]
pub struct Look {
    pub exposure: f32,
    pub bloom: f32,
    pub tone: String,
    pub smooth: String,
    pub ao: bool,
    pub reflections: bool,
    pub contact: bool,
    pub focus: f32,
    pub blur: f32,
}
impl Default for Look {
    fn default() -> Self {
        Look { exposure: 9.7, bloom: 0.15, tone: "agx".into(), smooth: "auto".into(), ao: true, reflections: false, contact: false, focus: 0.0, blur: 0.0 }
    }
}

fn set_camera(w: &mut World, e: Entity, p: &P) {
    let Some(game) = w.get_resource::<Game>().cloned() else { return };
    if game.headless {
        return;
    }
    let mut x = w.entity_mut(e);
    x.remove::<(Camera3d, Camera2d)>();
    let ortho = |far: f32| Projection::Orthographic(OrthographicProjection { scaling_mode: bevy::camera::ScalingMode::FixedVertical { viewport_height: p.f("height").max(0.01) }, near: -far, far, ..OrthographicProjection::default_3d() });
    let camera = Camera { order: p.f("order") as isize, ..default() };
    if p.s("kind") == "2d" {
        x.insert((Camera2d, camera, ortho(1000.0), GameCamera, Flat));
    } else {
        let lens = if p.s("kind") == "ortho" { ortho(p.f("far")) } else { Projection::Perspective(PerspectiveProjection { fov: p.f("fov").to_radians(), near: p.f("near"), far: p.f("far"), ..default() }) };
        let look = Look { exposure: p.f("exposure"), bloom: p.f("bloom"), tone: p.s("tone"), smooth: p.s("smooth"), ao: p.b("ao"), reflections: p.b("reflections"), contact: p.b("contact"), focus: p.f("focus"), blur: p.f("blur") };
        x.insert((Camera3d::default(), camera, lens, GameCamera, look)).remove::<Flat>();
    }
    if let Some(h) = game.target {
        x.insert((RenderTarget::Image(h.into()), IsDefaultUiCamera));
    }
}

fn cameras(mut commands: Commands, cams: Query<(Entity, &Look, Has<GameCamera>), With<Camera3d>>, changed: Query<(), Changed<Look>>, air: Res<Air>, quality: Res<Quality>, game: Res<Game>, #[cfg(feature = "dlss")] able: Option<Res<crate::upscale::Dlss>>) {
    use crate::upscale::{self, Upscale};
    #[cfg(not(feature = "dlss"))]
    let able: Option<()> = None;
    use bevy::anti_alias::{contrast_adaptive_sharpening::ContrastAdaptiveSharpening, fxaa::Fxaa, smaa::Smaa, taa::TemporalAntiAliasing};
    use bevy::core_pipeline::tonemapping::Tonemapping;
    use bevy::pbr::{AtmosphereSettings, ContactShadows, DistanceFog, FogFalloff, ScreenSpaceAmbientOcclusion, ScreenSpaceReflections};
    use bevy::post_process::{bloom::Bloom, dof::{DepthOfField, DepthOfFieldMode}, motion_blur::MotionBlur};
    let all = air.is_changed() || quality.is_changed();
    // Что включено: лучи, виртуальная геометрия.
    let on = |key: &str| game.project.settings.get("graphics").and_then(|g| g.get(key)) == Some(&Value::Bool(true));
    let heavy = (cfg!(feature = "raytracing") && on("raytracing") && *quality >= Quality::Ultra, cfg!(feature = "virtual_geometry") && on("virtualGeometry"));
    let word = |key: &str, by: &str| game.project.settings.get("graphics").and_then(|g| g.get(key)).and_then(Value::as_str).unwrap_or(by).to_string();
    let (size, by) = (word("upscale", "off"), word("upscaler", "auto"));
    let ratio = upscale::ratio(&size).filter(|_| !heavy.0 && !heavy.1);
    let (with, note) = upscale::pick(&by, able.is_some());
    if all && ratio.is_some() && let Some(n) = note { crate::log::push("warn", "графика", n) }
    for (e, l, game_eye) in cams.iter().filter(|c| all || changed.contains(c.0)) {
        let mut x = commands.entity(e);
        x.remove::<(Fxaa, Smaa, TemporalAntiAliasing, ContrastAdaptiveSharpening, ScreenSpaceAmbientOcclusion, ScreenSpaceReflections, ContactShadows)>().remove::<Upscale>().remove::<(Bloom, DepthOfField, MotionBlur, DistanceFog, AtmosphereSettings, bevy::light::AtmosphereEnvironmentMapLight)>();
        let good = *quality >= Quality::Medium;
        x.insert((Hdr, bevy::camera::Exposure { ev100: l.exposure }, match l.tone.as_str() { "aces" => Tonemapping::AcesFitted, "tony" => Tonemapping::TonyMcMapface, "none" => Tonemapping::None, _ => Tonemapping::AgX }));
        // Лучи сами считают затенение и отражения. Виртуальная геометрия в Bevy 0.20 не ладит с проходом нормалей, который нужен обоим.
        let plain = heavy.0 || heavy.1;
        // Эффекты по экрану читают соседние точки полной картинки, поэтому с масштабированием не работают. Окно редактора всегда в полный размер.
        let ratio = ratio.filter(|_| game_eye);
        let plain = plain || ratio.is_some();
        let ao = l.ao && *quality >= Quality::High && !plain;
        let ssr = l.reflections && *quality >= Quality::High && !plain;
        // Затенение и отражения считаются без MSAA, поэтому «auto» выбирает для них TAA.
        let smooth = match l.smooth.as_str() { "auto" => if heavy.1 { "smaa" } else if ao || ssr || heavy.0 { "taa" } else if good { "msaa" } else { "fxaa" }, s => s };
        let smooth = match (ratio, with) { (None, _) => smooth, (_, upscale::With::Fsr) => "msaa", _ => "off" };
        x.insert(if smooth == "msaa" && !ao && !ssr && (!plain || ratio.is_some()) { Msaa::Sample4 } else { Msaa::Off });
        match smooth {
            "taa" => { x.insert((TemporalAntiAliasing::default(), ContrastAdaptiveSharpening { sharpening_strength: 0.35, ..default() })); }
            "smaa" => { x.insert(Smaa::default()); }
            "fxaa" => { x.insert(Fxaa::default()); }
            _ => {}
        }
        match (ratio, with) {
            (Some(r), upscale::With::Fsr) => { x.insert((Upscale(r), ContrastAdaptiveSharpening { sharpening_strength: 0.5, ..default() })); }
            #[cfg(feature = "dlss")]
            (Some(_), upscale::With::Dlss) => { x.insert(upscale::dlss(&size)); }
            _ => {}
        }
        if ao { x.insert(ScreenSpaceAmbientOcclusion::default()); }
        if ssr { x.insert(ScreenSpaceReflections::default()); }
        if l.contact && good && ratio.is_none() { x.insert(ContactShadows::default()); }
        if l.bloom > 0.0 && good { x.insert(Bloom { intensity: l.bloom, ..Bloom::NATURAL }); }
        if l.focus > 0.0 && ratio.is_none() { x.insert(DepthOfField { mode: if *quality >= Quality::High { DepthOfFieldMode::Bokeh } else { DepthOfFieldMode::Gaussian }, focal_distance: l.focus, aperture_f_stops: 0.05, ..default() }); }
        if l.blur > 0.0 && good && ratio.is_none() { x.insert(MotionBlur { shutter_angle: l.blur, samples: 2 }); }
        if air.fog > 0.0 { x.insert(DistanceFog { color: air.fog_color, falloff: FogFalloff::ExponentialSquared { density: air.fog }, ..default() }); }
        if air.sky == "air" { x.insert((AtmosphereSettings::default(), bevy::light::AtmosphereEnvironmentMapLight::default())); }
        #[cfg(feature = "raytracing")]
        if heavy.0 {
            x.insert((bevy::solari::prelude::SolariLighting::default(), Msaa::Off, bevy::camera::CameraMainTextureUsages::default().with(TextureUsages::STORAGE_BINDING)));
        }
    }
}

/// Атмосфера появляется вместе с небом «air».
fn air(mut commands: Commands, air: Res<Air>, old: Query<Entity, With<bevy::light::Atmosphere>>, mut mediums: ResMut<Assets<bevy::light::atmosphere::ScatteringMedium>>) {
    if !air.is_changed() {
        return;
    }
    let want = air.sky == "air";
    if want && old.is_empty() {
        commands.spawn(bevy::light::Atmosphere::earth(mediums.add(bevy::light::atmosphere::ScatteringMedium::earth(256, 256))));
    } else if !want {
        old.iter().for_each(|e| commands.entity(e).despawn());
    }
}

// --- Спрайты ---

#[derive(Component)]
struct Frames {
    first: usize,
    last: usize,
    fps: f32,
    time: f32,
}
fn set_sprite(w: &mut World, e: Entity, p: &P) {
    if !w.contains_resource::<AssetServer>() {
        return;
    }
    let s = p.v3("size");
    let mut sprite = Sprite { color: p.color("color"), custom_size: Some(s.truncate()), flip_x: p.b("flip"), ..default() };
    if let Some(h) = picture(w, &p.s("image"), true, p.b("pixel")) {
        sprite.image = h;
    }
    if p.f("tile") > 0.0 {
        // Спрайт повторяет картинку по её точкам, поэтому переводим метры через размер картинки 64.
        sprite.image_mode = SpriteImageMode::Tiled { tile_x: true, tile_y: true, stretch_value: p.f("tile") / 64.0 };
    }
    let (cols, rows) = (p.f("columns") as u32, p.f("rows") as u32);
    w.entity_mut(e).remove::<Frames>();
    if cols * rows > 1 {
        // Доли картинки вместо точек: размер файла знать не нужно.
        let layout = TextureAtlasLayout::from_grid(UVec2::splat(64), cols, rows, None, None);
        let layout = w.resource_mut::<Assets<TextureAtlasLayout>>().add(layout);
        let first = p.f("first") as usize;
        sprite.texture_atlas = Some(TextureAtlas { layout, index: first });
        w.entity_mut(e).insert(Frames { first, last: (p.f("last") as usize).max(first).min((cols * rows) as usize - 1), fps: p.f("fps"), time: 0.0 });
    }
    w.entity_mut(e).insert(sprite);
}
fn sprites(time: Res<Time>, mode: Res<Mode>, mut q: Query<(&mut Sprite, &mut Frames)>, images: Res<Assets<Image>>, mut layouts: ResMut<Assets<TextureAtlasLayout>>) {
    for (mut s, mut f) in &mut q {
        // Настоящий размер кадра узнаём, когда картинка загрузилась.
        let image = images.get(&s.image).map(|i| i.size());
        let Some(atlas) = &mut s.texture_atlas else { continue };
        if let Some(size) = image && let Some(l) = layouts.get(&atlas.layout) && l.size != size && l.size.x > 0 {
            let grid = l.size / l.textures[0].size();
            let new = TextureAtlasLayout::from_grid(size / grid, grid.x, grid.y, None, None);
            if let Some(mut l) = layouts.get_mut(&atlas.layout) { *l = new }
        }
        if !mode.runs() || f.last <= f.first {
            continue;
        }
        f.time += time.delta_secs() * f.fps;
        atlas.index = f.first + f.time as usize % (f.last - f.first + 1);
    }
}

/// Слой, который видит только камера редактора.
pub const EDITOR_LAYER: usize = 31;
pub fn editor_layers() -> RenderLayers {
    RenderLayers::layer(0).with(EDITOR_LAYER)
}
