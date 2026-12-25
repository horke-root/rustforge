//! Окно сцены: камера, выбор мышью, ручки перемещения, показ документа в мире.
use forge_core::{lang::{say, tl}, tf};
use crate::state::{Ed, Pick, Tab, Tool};
use crate::theme;
use bevy::camera::primitives::Aabb;
use bevy::camera::{RenderTarget, visibility::RenderLayers};
use bevy::ecs::system::SystemState;
use bevy::picking::mesh_picking::ray_cast::{MeshRayCast, MeshRayCastSettings, RayCastVisibility};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureUsages};
use bevy_egui::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, pos2, vec2};
use forge_core::{Op, scene};
use forge_runtime::{Game, Level, Mode, SceneId, level, visual};
use serde_json::json;

/// Камера редактора: крутится вокруг точки.
#[derive(Component)]
pub struct Eye;
#[derive(Resource)]
pub struct Orbit {
    pub at: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub far: f32,
    pub flat: bool,
    /// Куда плавно переезжаем.
    pub to: Option<(Vec3, f32)>,
}
impl Default for Orbit {
    fn default() -> Self {
        Orbit { at: Vec3::ZERO, yaw: 0.6, pitch: -0.5, far: 14.0, flat: false, to: None }
    }
}
impl Orbit {
    pub fn place(&self) -> Transform {
        let r = if self.flat { Quat::IDENTITY } else { Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0) };
        Transform { translation: self.at + r * Vec3::Z * if self.flat { 500.0 } else { self.far }, rotation: r, ..default() }
    }
}

struct Grab {
    axis: usize,
    from: Pos2,
    origin: Vec3,
    list: Vec<(String, Transform, Quat, f32)>,
    len: f32,
}
#[derive(Resource, Default)]
pub struct Hand(Option<Grab>, Option<(Pos2, Pos2)>);

pub fn plugin(app: &mut App) {
    app.init_resource::<Orbit>().init_resource::<Hand>().add_systems(Startup, |mut c: Commands, ed: Res<Ed>, mut g: ResMut<GizmoConfigStore>| {
        c.spawn((Eye, level::Keep, Camera3d::default(), Camera { order: -10, ..default() }, RenderTarget::Image(ed.scene_image.clone().into()), visual::editor_layers(), visual::Look::default(), Transform::default()));
        let (conf, _) = g.config_mut::<DefaultGizmoConfigGroup>();
        conf.render_layers = RenderLayers::layer(visual::EDITOR_LAYER);
        conf.line.width = 1.5;
    });
    app.add_systems(PostUpdate, (sizes, eye, lines).chain().before(TransformSystems::Propagate));
}

pub fn blank(images: &mut Assets<Image>) -> Handle<Image> {
    let mut i = Image::new_fill(Extent3d { width: 16, height: 16, depth_or_array_layers: 1 }, bevy::render::render_resource::TextureDimension::D2, &[0, 0, 0, 255], bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb, bevy::asset::RenderAssetUsages::default());
    i.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::COPY_SRC | TextureUsages::RENDER_ATTACHMENT;
    images.add(i)
}
/// Картинки по размеру панелей. Скрытая панель не рисуется совсем.
fn sizes(ed: Res<Ed>, mut images: ResMut<Assets<Image>>, mut cams: Query<(&mut Camera, Has<Eye>), Or<(With<Eye>, With<visual::GameCamera>)>>) {
    for (h, s) in [(&ed.scene_image, ed.scene_size), (&ed.game_image, ed.game_size)] {
        let want = UVec2::from(s);
        if want.min_element() > 8 && images.get(h).is_some_and(|i| i.size() != want) && let Some(mut i) = images.get_mut(h) {
            i.resize(Extent3d { width: want.x, height: want.y, depth_or_array_layers: 1 });
        }
    }
    for (mut c, eye) in &mut cams {
        let on = if eye { ed.scene_size[0] > 0 } else { ed.game_size[0] > 0 };
        if c.is_active != on { c.is_active = on }
    }
}
fn eye(mut o: ResMut<Orbit>, time: Res<Time<Real>>, mut q: Query<(&mut Transform, &mut Projection), With<Eye>>) {
    if let Some((at, far)) = o.to {
        let k = 1.0 - (-time.delta_secs().min(0.1) * 14.0).exp();
        o.at = o.at.lerp(at, k);
        o.far += (far - o.far) * k;
        if o.at.distance(at) < 0.002 * far && (o.far - far).abs() < 0.002 * far { o.to = None }
    }
    for (mut t, mut p) in &mut q {
        *t = o.place();
        *p = if o.flat {
            Projection::Orthographic(OrthographicProjection { scaling_mode: bevy::camera::ScalingMode::FixedVertical { viewport_height: o.far }, near: -1000.0, far: 2000.0, ..OrthographicProjection::default_3d() })
        } else {
            Projection::Perspective(PerspectiveProjection { near: (o.far * 0.002).clamp(0.01, 1.0), far: 60000.0, fov: 55f32.to_radians(), ..default() })
        };
    }
}
fn lines(ed: Res<Ed>, o: Res<Orbit>, mut g: Gizmos, lvl: Res<Level>, kids: Query<&Children>, boxes: Query<(&Aabb, &GlobalTransform)>, sprites: Query<(&Sprite, &GlobalTransform)>, lights: Query<(&GlobalTransform, &PointLight)>) {
    if ed.scene_size[0] == 0 {
        return;
    }
    if ed.prefs.grid && ed.preview.is_none() {
        // Шаг сетки растёт вместе с расстоянием.
        let step = 10f32.powf((o.far * 0.12).max(0.1).log10().floor()).max(0.1);
        let c = Color::srgba(0.5, 0.5, 0.5, 0.22);
        let r = if o.flat { Quat::IDENTITY } else { Quat::from_rotation_x(std::f32::consts::FRAC_PI_2) };
        let snap = |v: f32| (v / (step * 10.0)).round() * step * 10.0;
        let at = if o.flat { Vec3::new(snap(o.at.x), snap(o.at.y), 0.0) } else { Vec3::new(snap(o.at.x), 0.0, snap(o.at.z)) };
        g.grid(Isometry3d::new(at, r), UVec2::splat(60), Vec2::splat(step), c);
        g.line(Vec3::X * -1e4, Vec3::X * 1e4, Color::srgba(0.9, 0.3, 0.3, 0.6));
        let other = if o.flat { Vec3::Y } else { Vec3::Z };
        g.line(other * -1e4, other * 1e4, if o.flat { Color::srgba(0.35, 0.75, 0.35, 0.6) } else { Color::srgba(0.3, 0.5, 0.95, 0.6) });
    }
    for id in ed.chosen() {
        let Some(e) = lvl.map.get(&id).copied() else { continue };
        for c in std::iter::once(e).chain(kids.iter_descendants(e)).take(400) {
            if let Ok((b, t)) = boxes.get(c) {
                let m = *t * Transform { translation: b.center.into(), scale: Vec3::from(b.half_extents) * 2.0, ..default() };
                g.cube(m, Color::srgb(1.0, 0.62, 0.15));
            }
            if let Ok((s, t)) = sprites.get(c) {
                let s = s.custom_size.unwrap_or(Vec2::ONE);
                g.cube(*t * Transform::from_scale(s.extend(0.01)), Color::srgb(1.0, 0.62, 0.15));
            }
            if let Ok((t, l)) = lights.get(c) { g.sphere(Isometry3d::from_translation(t.translation()), l.range, Color::srgba(1.0, 0.9, 0.5, 0.25)); }
        }
    }
}

// --- Документ → мир ---

/// Раскрытая сцена из открытых, ещё не сохранённых документов.
fn unfold(ed: &mut Ed) -> Result<Vec<scene::Entity>, String> {
    let v = ed.ws.doc(&ed.scene.clone())?.to_value();
    let (all, bad) = scene::expand(&v, &mut |f| ed.ws.doc(f).ok().map(|d| d.to_value()));
    bad.into_iter().for_each(|b| forge_runtime::log::push("warn", tl("сцена"), b));
    Ok(all)
}
pub fn sync(w: &mut World, ed: &mut Ed) {
    let now = ed.ws.version();
    if ed.seen == now {
        return;
    }
    ed.seen = now;
    if w.resource::<Game>().project.name != ed.ws.project.name || w.resource::<Game>().project.settings != ed.ws.project.settings || w.resource::<Game>().project.data.len() != ed.ws.project.data.len() {
        w.resource_mut::<Game>().project = ed.ws.project.clone();
    }
    let play = w.resource::<Mode>().play;
    if !play && ed.want_preview && let Pick::Record(t, id) = ed.pick.clone() {
        let made = crate::plugins::preview(ed, &t, &id);
        // Новая запись: камера сама встанет так, чтобы всё было видно, когда модель загрузится.
        if ed.framed != (t.clone(), id.clone()) { ed.framed = (t.clone(), id.clone()); ed.frame = Some(std::time::Instant::now()) }
        ed.preview = made.map(|m| (t, id, m));
    }
    if let (Some((_, _, all)), false) = (&ed.preview, play) {
        level::show(w, all);
        return;
    }
    if ed.scene.is_empty() {
        level::show(w, &[]);
        return;
    }
    let all = match unfold(ed) { Ok(a) => a, Err(_) => return };
    if !play {
        level::show(w, &all);
        w.resource_mut::<Level>().file = ed.scene.clone();
    } else if w.resource::<Level>().file == ed.scene {
        level::change(w, &ed.shown, &all);
    }
    ed.shown = all;
}
pub fn play(w: &mut World, ed: &mut Ed) {
    if ed.scene.is_empty() {
        return ed.fail(tl("нет открытой сцены. Игру целиком запускают кнопкой «Запуск» справа от поиска"));
    }
    // Скрипты и заготовки игра читает с диска.
    let r = ed.ws.save_all();
    if ed.check(r).is_none() { return }
    let Ok(all) = unfold(ed) else { return ed.fail(tl("сцена не открылась")) };
    w.resource_mut::<Game>().project = ed.ws.project.clone();
    (ed.preview, ed.want_preview) = (None, false);
    level::clear(w);
    *w.resource_mut::<Mode>() = Mode { play: true, ..default() };
    w.resource_mut::<Level>().file = ed.scene.clone();
    level::show(w, &all);
    ed.shown = all;
    ed.seen = ed.ws.version();
    ed.open(Tab::Game);
    ed.game_focus = true;
}
pub fn stop(w: &mut World, ed: &mut Ed) {
    forge_runtime::script::debug(w, forge_runtime::script::Debug::Resume);
    *w.resource_mut::<Mode>() = Mode::default();
    w.resource_mut::<Time<Virtual>>().set_relative_speed(1.0);
    let held = &mut *w.resource_mut::<forge_runtime::input::Input>();
    held.fake.clear();
    held.down.clear();
    level::clear(w);
    ed.seen = 0;
    ed.game_focus = false;
    if matches!(ed.pick, Pick::Live(_)) { ed.pick = Pick::None }
    ed.open(Tab::Scene);
}

/// Границы сущности со всем вложенным.
pub fn bounds(w: &mut World, e: Entity) -> (Vec3, f32) {
    let mut st = SystemState::<(Query<&Children>, Query<(&Aabb, &GlobalTransform)>, Query<&GlobalTransform>)>::new(w);
    let Ok((kids, boxes, places)) = st.get(w) else { return (Vec3::ZERO, 1.0) };
    let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for c in std::iter::once(e).chain(kids.iter_descendants(e)) {
        if let Ok((b, t)) = boxes.get(c) {
            let (p, r) = (t.transform_point(b.center.into()), Vec3::from(b.half_extents).length() * t.compute_transform().scale.abs().max_element());
            (min, max) = (min.min(p - r), max.max(p + r));
        }
    }
    if min.x > max.x { return (places.get(e).map_or(Vec3::ZERO, |t| t.translation()), 1.0) }
    ((min + max) * 0.5, (max - min).max_element() * 0.55)
}
pub fn focus(w: &mut World, ed: &Ed) {
    let list: Vec<Entity> = match &ed.pick { Pick::Live(e) => vec![*e], _ => ed.chosen().iter().filter_map(|i| w.resource::<Level>().map.get(i).copied()).collect() };
    let list = if list.is_empty() { w.resource::<Level>().map.values().copied().filter(|e| solid(w, *e)).collect() } else { list };
    let all: Vec<(Vec3, f32)> = list.into_iter().map(|e| bounds(w, e)).filter(|b| b.0.is_finite() && b.1 < 1e5).collect();
    if all.is_empty() { return }
    let mid = all.iter().map(|b| b.0).sum::<Vec3>() / all.len() as f32;
    let r = all.iter().map(|b| b.0.distance(mid) + b.1).fold(0.3f32, f32::max);
    w.resource_mut::<Orbit>().to = Some((mid, r * 2.4));
}

/// Видно ли у сущности что-нибудь твёрдое. Небо не считается: оно всегда вокруг камеры.
fn solid(w: &World, e: Entity) -> bool {
    if w.get::<forge_runtime::Parts>(e).is_some_and(|p| p.0.contains_key("sky")) { return false }
    w.get::<Aabb>(e).is_some() || w.get::<Children>(e).is_some_and(|c| c.iter().any(|c| solid(w, c)))
}

fn owner(w: &World, mut e: Entity) -> Option<String> {
    loop {
        if let Some(s) = w.get::<SceneId>(e) { return Some(s.0.clone()) }
        e = w.get::<ChildOf>(e)?.parent();
    }
}
/// Что под лучом: имя сущности и точка.
fn hit(w: &mut World, ray: Ray3d) -> (Option<String>, Option<Vec3>) {
    let mut st = SystemState::<(MeshRayCast, Query<(Entity, &Sprite, &GlobalTransform)>)>::new(w);
    let Ok((mut cast, sprites)) = st.get_mut(w) else { return (None, None) };
    let found = cast.cast_ray(ray, &MeshRayCastSettings::default().with_visibility(RayCastVisibility::VisibleInView)).first().map(|(e, h)| (*e, h.point));
    let flat = sprites.iter().filter_map(|(e, s, t)| {
        let i = t.affine().inverse();
        let (o, d) = (i.transform_point3(ray.origin), i.transform_vector3(*ray.direction));
        let p = o + d * (-o.z / d.z);
        let half = s.custom_size.unwrap_or(Vec2::ONE) * 0.5;
        (p.x.abs() <= half.x && p.y.abs() <= half.y).then(|| (e, t.transform_point(p)))
    }).max_by(|a, b| a.1.z.total_cmp(&b.1.z));
    let (e, p) = match found.or(flat) { Some(x) => x, None => return (None, None) };
    (owner(w, e), Some(p))
}

const ICONS: [(&str, &str); 6] = [("camera", "🎥"), ("light", "💡"), ("audio", "🔊"), ("particles", "✨"), ("environment", "☁"), ("navmap", "🗺")];

pub fn panel(ui: &mut egui::Ui, w: &mut World, ed: &mut Ed) {
    bar(ui, w, ed);
    let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let k = ui.ctx().pixels_per_point();
    ed.scene_size = [(rect.width() * k) as u32, (rect.height() * k) as u32];
    if let Some(t) = crate::texture(w, &ed.scene_image) {
        ui.painter().image(t, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    let Some((cam, place)) = w.query_filtered::<(&Camera, &GlobalTransform), With<Eye>>().iter(w).next().map(|(c, g)| (c.clone(), *g)) else { return };
    let to_screen = |p: Vec3| cam.world_to_viewport(&place, p).ok().map(|v| rect.min + vec2(v.x, v.y) / k);
    let ray_at = |p: Pos2| { let v = (p - rect.min) * k; cam.viewport_to_world(&place, Vec2::new(v.x, v.y)).ok() };
    fly(ui, w, ed, &r, rect);
    if let Some(t) = ed.frame {
        if t.elapsed().as_millis() > 2500 || r.dragged() { ed.frame = None } else if ed.preview.is_some() { focus(w, ed); ed.awake = std::time::Instant::now() }
    }

    // Предметы без формы видно значками.
    let paint = ui.painter_at(rect);
    let mut icon_hit = None;
    let pointer = r.hover_pos();
    for (id, e) in w.resource::<Level>().map.iter() {
        let Some(p) = w.get::<forge_runtime::Parts>(*e) else { continue };
        if p.0.contains_key("mesh") || p.0.contains_key("model") || p.0.contains_key("sprite") { continue }
        let Some((_, icon)) = ICONS.iter().find(|i| p.0.contains_key(i.0)) else { continue };
        let Some(at) = w.get::<GlobalTransform>(*e).and_then(|t| to_screen(t.translation())) else { continue };
        let on = ed.chosen().contains(id);
        paint.text(at, Align2::CENTER_CENTER, icon, FontId::proportional(if on { 24.0 } else { 18.0 }), if on { Color32::from_rgb(255, 170, 60) } else { Color32::from_white_alpha(200) });
        if pointer.is_some_and(|m| m.distance(at) < 12.0) { icon_hit = Some(id.clone()) }
    }

    let handled = handles(ui, w, ed, &r, &paint, &to_screen, place);
    if !handled {
        if r.clicked() && let Some(p) = r.interact_pointer_pos() {
            let id = icon_hit.or_else(|| ray_at(p).and_then(|ray| hit(w, ray).0));
            pick(ui, ed, id);
        }
        // Рамка выбирает всё, что в неё попало.
        if r.drag_started_by(egui::PointerButton::Primary) && !ui.input(|i| i.modifiers.alt) && let Some(p) = r.interact_pointer_pos() { w.resource_mut::<Hand>().1 = Some((p, p)) }
        if let Some((a, _)) = w.resource::<Hand>().1 {
            let b = r.interact_pointer_pos().unwrap_or(a);
            let area = Rect::from_two_pos(a, b);
            paint.rect(area, 0.0, Color32::from_rgba_unmultiplied(90, 150, 255, 30), Stroke::new(1.0, Color32::from_rgb(90, 150, 255)), egui::StrokeKind::Inside);
            if r.drag_stopped() {
                let list: Vec<String> = w.resource::<Level>().map.iter().filter(|(id, e)| !id.contains('/') && w.get::<GlobalTransform>(**e).and_then(|t| to_screen(t.translation())).is_some_and(|p| area.contains(p))).map(|x| x.0.clone()).collect();
                if area.area() > 30.0 && !list.is_empty() { ed.pick = Pick::Entities(list) }
                w.resource_mut::<Hand>().1 = None;
            }
        }
    }

    // Файл из списка можно бросить прямо в сцену.
    if let Some(f) = r.dnd_release_payload::<String>() {
        let ray = ui.input(|i| i.pointer.latest_pos()).and_then(ray_at);
        let at = ray.map(|ray| hit(w, ray).1.unwrap_or_else(|| { let d = ray.direction; let t = if d.y.abs() > 0.01 { -ray.origin.y / d.y } else { 10.0 }; ray.origin + *d * if t > 0.0 && t < 500.0 { t } else { 10.0 } })).unwrap_or_default();
        drop_file(ed, &f, at);
    }
    if let Some((t, id, _)) = &ed.preview {
        paint.text(rect.left_bottom() + vec2(10.0, -10.0), Align2::LEFT_BOTTOM, tf!("Просмотр записи: {t} / {id}"), FontId::proportional(14.0), Color32::WHITE);
    } else if ed.scene.is_empty() {
        paint.text(rect.center(), Align2::CENTER_CENTER, tl("Сцена не открыта. Файл → Новая сцена, или выберите запись в «Данных» и включите просмотр"), FontId::proportional(14.0), Color32::from_gray(190));
    }
}

fn bar(ui: &mut egui::Ui, w: &mut World, ed: &mut Ed) {
    ui.horizontal(|ui| {
        for (t, name, tip) in [(Tool::Move, "✋", tl("Двигать, W")), (Tool::Turn, "⟳", tl("Вращать, E")), (Tool::Scale, "⛶", tl("Размер, R"))] {
            if ui.selectable_label(ed.tool == t, say(name)).on_hover_text(say(tip)).clicked() { ed.tool = t }
        }
        ui.separator();
        ui.toggle_value(&mut ed.local, tl("свои оси")).on_hover_text(tl("Ручки вдоль осей предмета, а не мира"));
        ui.toggle_value(&mut ed.prefs.grid, tl("сетка"));
        let mut o = w.resource_mut::<Orbit>();
        ui.toggle_value(&mut o.flat, "2D");
        ui.menu_button(tl("шаг"), |ui| {
            ui.label(tl("С зажатым Ctrl предметы встают по шагу"));
            for (i, (n, max)) in [(tl("место, м"), 100.0), (tl("угол, °"), 90.0), (tl("размер"), 10.0)].into_iter().enumerate() {
                ui.horizontal(|ui| { ui.add(egui::DragValue::new(&mut ed.prefs.snap[i]).range(0.001..=max).speed(0.05)); ui.label(say(n)); });
            }
        });
        ui.menu_button(tl("вид"), |ui| for (n, yaw, pitch) in [(tl("спереди"), 0.0, 0.0), (tl("справа"), 90.0f32, 0.0f32), (tl("сверху"), 0.0, -89.9), (tl("под углом"), 35.0, -28.0)] {
            if ui.button(say(n)).clicked() { (o.yaw, o.pitch, o.flat) = (yaw.to_radians(), pitch.to_radians(), false); ui.close() }
        });
        if let Pick::Record(..) = ed.pick {
            ui.separator();
            if ui.toggle_value(&mut ed.want_preview, tl("👁 просмотр записи")).changed() { ed.preview = None; ed.seen = 0 }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.weak(say(ed.scene.clone())));
    });
}

fn fly(ui: &egui::Ui, w: &mut World, ed: &mut Ed, r: &egui::Response, rect: Rect) {
    let i = ui.input(|i| i.clone());
    let over = r.hovered() || r.dragged();
    if !over {
        return;
    }
    let mut o = w.resource_mut::<Orbit>();
    let d = i.pointer.delta();
    let rot = o.place().rotation;
    let per = if o.flat { o.far / rect.height() } else { o.far * 1.04 / rect.height() };
    let (right, orbit) = (r.dragged_by(egui::PointerButton::Secondary), i.modifiers.alt && r.dragged_by(egui::PointerButton::Primary));
    if r.dragged_by(egui::PointerButton::Middle) || (o.flat && right) {
        o.at += rot * Vec3::new(-d.x * per, d.y * per, 0.0);
        o.to = None;
    } else if right || orbit {
        let eye = o.place().translation;
        o.yaw -= d.x * 0.006;
        o.pitch = (o.pitch - d.y * 0.006).clamp(-1.565, 1.565);
        // Правая кнопка поворачивает голову, Alt с левой ходит вокруг точки.
        if right { let r = o.place().rotation; let far = o.far; o.at = eye - r * Vec3::Z * far }
        o.to = None;
    }
    if right && !o.flat {
        let key = |k| i.key_down(k) as i32 as f32;
        use egui::Key::*;
        let go = Vec3::new(key(D) - key(A), key(E) - key(Q), key(S) - key(W));
        let speed = o.far.max(2.0) * if i.modifiers.shift { 3.0 } else { 0.9 };
        let r = o.place().rotation;
        o.at += r * go * speed * i.stable_dt.min(0.05);
        ed.awake = std::time::Instant::now();
    }
    let s = i.smooth_scroll_delta.y;
    if s != 0.0 {
        o.far = (o.far * (-s * 0.0022).exp()).clamp(0.05, 50000.0);
        o.to = None;
    }
}

pub fn pick(ui: &egui::Ui, ed: &mut Ed, id: Option<String>) {
    // Часть заготовки выбирает саму заготовку; второй щелчок по ней же идёт глубже.
    let id = id.map(|id| { let top = id.split('/').next().unwrap().to_string(); if ed.chosen().contains(&top) && id.contains('/') { id } else { top } });
    let more = ui.input(|i| i.modifiers.ctrl || i.modifiers.shift);
    let mut list = if more { ed.chosen() } else { vec![] };
    if let Some(id) = id { if list.contains(&id) { list.retain(|x| *x != id) } else { list.push(id) } }
    ed.pick = if list.is_empty() { Pick::None } else { Pick::Entities(list) };
}

pub fn drop_file(ed: &mut Ed, f: &str, at: Vec3) {
    let r = |x: f32| ((x * 100.0).round() / 100.0) as f64;
    let t = json!({ "position": [r(at.x), r(at.y), r(at.z)] });
    let name = f.rsplit('/').next().unwrap().split('.').next().unwrap().to_string();
    match f.rsplit('.').next().unwrap_or("") {
        "json" if f.ends_with(".prefab.json") => {
            let file = ed.scene.clone();
            ed.add_entity(&name, "", json!({ "transform": t }));
            if let Some(id) = ed.chosen().first().cloned() && let Ok(i) = scene::index(&mut ed.ws, &file, &id) { ed.edit(tl("Поставить заготовку"), vec![Op::set(&file, &format!("/entities/{i}/prefab"), json!(f))]); }
        }
        "glb" | "gltf" => ed.add_entity(&name, "", json!({ "transform": t, "model": { "file": f } })),
        "png" | "jpg" => ed.add_entity(&name, "", json!({ "transform": t, "sprite": { "image": f } })),
        "wav" | "ogg" | "mp3" => ed.add_entity(&name, "", json!({ "transform": t, "audio": { "file": f } })),
        "py" | "lua" | "cs" => ed.add_entity(&name, "", json!({ "transform": t, "script": { "file": f } })),
        _ => ed.say(tl("Такой файл в сцену не поставить")),
    }
}

/// Ручки. Рисуются поверх картинки и всегда одного размера.
fn handles(ui: &egui::Ui, w: &mut World, ed: &mut Ed, r: &egui::Response, paint: &egui::Painter, to_screen: &dyn Fn(Vec3) -> Option<Pos2>, eye: GlobalTransform) -> bool {
    let ids = ed.chosen();
    let file = ed.scene.clone();
    if ids.is_empty() || ed.preview.is_some() {
        return false;
    }
    let places: Vec<(String, Transform, GlobalTransform, Quat, f32)> = ids.iter().filter(|i| !i.contains('/')).filter_map(|id| {
        let e = *w.resource::<Level>().map.get(id)?;
        let up = w.get::<ChildOf>(e).map(|p| level::world(w, p.parent())).unwrap_or_default().compute_transform();
        Some((id.clone(), *w.get::<Transform>(e)?, level::world(w, e), up.rotation, up.scale.x))
    }).collect();
    let Some(first) = places.first() else { return false };
    let mid = places.iter().map(|p| p.2.translation()).sum::<Vec3>() / places.len() as f32;
    let turn = if ed.local || ed.tool == Tool::Scale { first.2.rotation() } else { Quat::IDENTITY };
    let flat = w.resource::<Orbit>().flat;
    let far = if flat { w.resource::<Orbit>().far } else { (mid - eye.translation()).dot(*eye.forward()).max(0.01) };
    let len = far * 0.17;
    let Some(c) = to_screen(mid) else { return false };
    let mouse = ui.input(|i| i.pointer.latest_pos()).unwrap_or(Pos2::ZERO);
    let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| turn * a);
    let ring = |a: usize| -> Vec<Pos2> { let (u, v) = (axes[(a + 1) % 3], axes[(a + 2) % 3]); (0..=48).filter_map(|i| { let t = i as f32 / 48.0 * std::f32::consts::TAU; to_screen(mid + (u * t.cos() + v * t.sin()) * len) }).collect() };
    let near = |line: &[Pos2]| line.windows(2).map(|s| { let (a, b) = (s[0], s[1]); let l = b - a; let t = ((mouse - a).dot(l) / l.length_sq().max(1e-6)).clamp(0.0, 1.0); (a + l * t).distance(mouse) }).fold(f32::MAX, f32::min);

    // Что под мышью: 0–2 оси, 3 середина.
    let mut over = None;
    if r.hovered() || r.dragged() {
        for a in 0..3 {
            let line = if ed.tool == Tool::Turn { ring(a) } else { vec![c, to_screen(mid + axes[a] * len).unwrap_or(c)] };
            let d = near(&line);
            if d < 7.0 && over.is_none_or(|o: (usize, f32)| d < o.1) { over = Some((a, d)) }
        }
        if ed.tool != Tool::Turn && c.distance(mouse) < 9.0 { over = Some((3, 0.0)) }
    }
    let held = w.resource::<Hand>().0.as_ref().map(|g| g.axis);
    for a in 0..3 {
        if flat && ((a == 2) != (ed.tool == Tool::Turn)) { continue }
        let on = held.map_or(over.is_some_and(|o| o.0 == a), |h| h == a);
        let s = Stroke::new(if on { 4.0 } else { 2.5 }, if on { Color32::from_rgb(255, 210, 80) } else { theme::AXES[a] });
        if ed.tool == Tool::Turn {
            paint.add(egui::Shape::line(ring(a), s));
        } else if let Some(p) = to_screen(mid + axes[a] * len) {
            paint.line_segment([c, p], s);
            if ed.tool == Tool::Scale { paint.rect_filled(Rect::from_center_size(p, vec2(9.0, 9.0)), 1.0, s.color); } else {
                let d = (p - c).normalized() * 11.0;
                paint.add(egui::Shape::convex_polygon(vec![p + d, p + d.rot90() * 0.45, p - d.rot90() * 0.45], s.color, Stroke::NONE));
            }
        }
    }
    paint.circle(c, 5.0, if over.is_some_and(|o| o.0 == 3) { Color32::from_rgb(255, 210, 80) } else { Color32::from_white_alpha(210) }, Stroke::new(1.0, Color32::from_black_alpha(140)));

    if r.drag_started_by(egui::PointerButton::Primary) && !ui.input(|i| i.modifiers.alt) {
        let press = ui.input(|i| i.pointer.press_origin()).unwrap_or(mouse);
        if let Some((axis, _)) = over {
            // Shift: тянем копию.
            if ui.input(|i| i.modifiers.shift) { ed.copy_picked(); ed.seen = 0; sync(w, ed); return true }
            w.resource_mut::<Hand>().0 = Some(Grab { axis, from: press, origin: mid, list: places.iter().map(|p| (p.0.clone(), p.1, p.3, p.4)).collect(), len });
        }
    }
    let Some(g) = &w.resource::<Hand>().0 else { return over.is_some() };
    let snap = |v: f32, s: f32| if ui.input(|i| i.modifiers.ctrl) { (v / s).round() * s } else { v };
    let start = to_screen(g.origin).unwrap_or(c);
    let along = |a: usize| { let v = to_screen(g.origin + axes[a] * g.len).unwrap_or(start) - start; (mouse - g.from).dot(v) / v.length_sq().max(1.0) * g.len };
    let steps = ed.prefs.snap;
    let new: Vec<(String, Transform)> = g.list.iter().map(|(id, t, up, size)| {
        let mut t = *t;
        match ed.tool {
            Tool::Move => {
                let d = if g.axis < 3 { axes[g.axis] * snap(along(g.axis), steps[0]) } else {
                    let per = g.len / 0.17 * if flat { 1.0 } else { 1.04 } / r.rect.height();
                    let m = mouse - g.from;
                    let d = eye.rotation() * Vec3::new(m.x * per, -m.y * per, 0.0);
                    Vec3::new(snap(d.x, steps[0]), snap(d.y, steps[0]), snap(d.z, steps[0]))
                };
                t.translation += up.inverse() * d / size.abs().max(1e-6);
            }
            Tool::Turn => {
                let a = (mouse - start).angle() - (g.from - start).angle();
                let face = if axes[g.axis.min(2)].dot(eye.translation() - g.origin) > 0.0 { -1.0 } else { 1.0 };
                let q = Quat::from_axis_angle(axes[g.axis.min(2)], snap((a * face).to_degrees(), steps[1]).to_radians());
                t.rotation = up.inverse() * q * *up * t.rotation;
            }
            Tool::Scale => {
                let f = (1.0 + if g.axis < 3 { along(g.axis) / g.len } else { (mouse - g.from).x * 0.01 }).max(0.01);
                let f = snap(f, steps[2]).max(0.01);
                if g.axis < 3 { t.scale[g.axis] *= f } else { t.scale *= f }
            }
        }
        (id.clone(), t)
    }).collect();
    if r.drag_stopped() { w.resource_mut::<Hand>().0 = None }
    let key = match ed.tool { Tool::Move => "position", Tool::Turn => "rotation", Tool::Scale => "scale" };
    let mut ops = vec![];
    for (id, t) in new {
        if let Ok(i) = scene::index(&mut ed.ws, &file, &id) { ops.push(Op::set(&file, &format!("/entities/{i}/components/transform/{key}"), level::place(&t)[key].clone())) }
    }
    if mouse != w.resource::<Hand>().0.as_ref().map_or(mouse, |g| g.from) {
        ed.edit(match ed.tool { Tool::Move => tl("Сдвинуть"), Tool::Turn => tl("Повернуть"), Tool::Scale => tl("Размер") }, ops);
    }
    true
}

/// Окно игры: картинка из камеры игры или окно запущенной программы.
pub fn game(ui: &mut egui::Ui, w: &mut World, ed: &mut Ed) {
    const SHAPES: [(&str, f32); 5] = [("по окну", 0.0), ("16:9", 16.0 / 9.0), ("21:9", 21.0 / 9.0), ("4:3", 4.0 / 3.0), ("телефон 9:19", 9.0 / 19.0)];
    let mode = *w.resource::<Mode>();
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("aspect").selected_text(say(SHAPES[ed.aspect].0)).show_ui(ui, |ui| for (i, s) in SHAPES.iter().enumerate() { ui.selectable_value(&mut ed.aspect, i, say(s.0)); });
        if mode.play { ui.weak(say(if ed.game_focus { tl("управление в игре, Esc: вернуть") } else { tl("щёлкните, чтобы управлять игрой") })); }
        if let Some(n) = ed.run.embedded() { ui.label(say(format!("▶ {n}"))); }
    });
    let area = ui.available_rect_before_wrap();
    let a = SHAPES[ed.aspect].1;
    let size = if a == 0.0 { area.size() } else if area.width() / area.height() > a { vec2(area.height() * a, area.height()) } else { vec2(area.width(), area.width() / a) };
    let rect = Rect::from_center_size(area.center(), size);
    let r = ui.allocate_rect(area, Sense::click_and_drag());
    let k = ui.ctx().pixels_per_point();
    ui.painter().rect_filled(area, 0.0, Color32::from_gray(12));
    if ed.run.embedded().is_some() {
        ed.game_rect = Some(rect);
        return;
    }
    ed.game_size = [(rect.width() * k) as u32, (rect.height() * k) as u32];
    let any = w.query_filtered::<(), With<visual::GameCamera>>().iter(w).next().is_some();
    if any && let Some(t) = crate::texture(w, &ed.game_image) {
        ui.painter().image(t, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    } else {
        // Игра упала: причина нужна здесь же, а не в списке программ.
        let fell = ed.run.jobs.iter().find(|j| j.end.is_some_and(|c| c != 0)).map(|j| {
            let log = j.log.lock().unwrap();
            // Сама причина часто стоит строкой ниже заголовка, а дальше идёт стек вызовов: он здесь не нужен.
            let from = log.iter().rposition(|l| ["Unhandled", "error", "panicked", tl("шибк")].iter().any(|w| l.contains(w))).unwrap_or(log.len().saturating_sub(1));
            let why = log.iter().skip(from).take_while(|l| !l.trim_start().starts_with("at ") && !l.trim_start().starts_with("--->")).take(6).map(|l| l.chars().take(160).collect::<String>()).collect::<Vec<_>>().join("\n");
            tf!("«{}» остановилась с ошибкой\n{}\nПодробности: вкладка «Запуски»", j.name, why)
        });
        let usual = if ed.scene.is_empty() { tl("Запустите игру кнопкой «Запуск» вверху: её окно появится здесь") } else { tl("В сцене нет камеры. Создать → Камера") };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, say(fell.as_deref().unwrap_or(usual)), FontId::proportional(14.0), Color32::from_gray(170));
    }
    if r.clicked() || r.drag_started() { ed.game_focus = true }
    let mut i = w.resource_mut::<forge_runtime::input::Input>();
    i.focus = ed.game_focus && mode.play;
    if let Some(p) = ui.input(|i| i.pointer.latest_pos()) { let p = (p - rect.min) * k; i.mouse = Vec2::new(p.x, p.y) }
}
