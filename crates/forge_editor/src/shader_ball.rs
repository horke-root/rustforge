//! Шар, на котором редактор показывает шейдер из блоков. Живёт в своём слое: в сцену и в игру не попадает.
use crate::state::Ed;
use bevy::camera::{RenderTarget, visibility::RenderLayers};
use bevy::prelude::*;
use bevy_egui::{EguiTextureHandle, EguiUserTextures, egui};
use forge_runtime::{level::Keep, visual::ShaderMaterial, visual_shader};
use serde_json::Value;

const LAYER: usize = 30;
const SIDE: u32 = 256;

#[derive(Component)]
pub struct Ball;
#[derive(Resource)]
struct Stage {
    image: Handle<Image>,
    shader: Handle<Shader>,
    material: Handle<ShaderMaterial>,
    last: String,
    /// До какого кадра ещё снимаем после последнего показа: закрытая вкладка ничего не стоит.
    until: f32,
}

pub fn plugin(app: &mut App) {
    app.add_systems(PreUpdate, |stage: Option<Res<Stage>>, t: Res<Time<Real>>, mut q: Query<&mut Camera, With<Ball>>| {
        let on = stage.is_some_and(|s| s.until > t.elapsed_secs());
        for mut c in &mut q { if c.is_active != on { c.is_active = on } }
    });
}

fn build(w: &mut World) {
    let image = crate::view::blank(&mut w.resource_mut::<Assets<Image>>());
    if let Some(mut i) = w.resource_mut::<Assets<Image>>().get_mut(&image) { i.resize(bevy::render::render_resource::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 }) }
    w.resource_mut::<EguiUserTextures>().add_image(EguiTextureHandle::Strong(image.clone()));
    let shader = w.resource_mut::<Assets<Shader>>().add(Shader::from_wesl(visual_shader::BROKEN, "forge/preview.wesl"));
    let material = w.resource_mut::<Assets<ShaderMaterial>>().add(ShaderMaterial { p: Default::default(), texture: None, alpha: AlphaMode::Blend, shader: shader.clone() });
    let mesh = w.resource_mut::<Assets<Mesh>>().add(Sphere::new(1.0).mesh().uv(64, 32));
    let layer = RenderLayers::layer(LAYER);
    w.spawn((Keep, Ball, layer.clone(), Camera3d::default(), Camera { order: -20, clear_color: ClearColorConfig::Custom(Color::srgb(0.09, 0.1, 0.12)), ..default() }, RenderTarget::Image(image.clone().into()), Projection::from(PerspectiveProjection { fov: 0.6, ..default() }), Transform::from_xyz(0.0, 0.6, 3.9).looking_at(Vec3::ZERO, Vec3::Y)));
    w.spawn((Keep, layer.clone(), DirectionalLight { illuminance: 9000.0, ..default() }, Transform::from_xyz(2.0, 3.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y)));
    w.spawn((Keep, layer, Mesh3d(mesh), MeshMaterial3d(material.clone())));
    w.insert_resource(Stage { image, shader, material, last: String::new(), until: 0.0 });
}

/// Готовит шар к показу и отдаёт картинку.
pub fn show(w: &mut World, ed: &mut Ed, file: &str, g: &Value) -> Option<egui::TextureId> {
    if !w.contains_resource::<Stage>() { build(w) }
    let now = w.resource::<Time<Real>>().elapsed_secs();
    let mut s = w.remove_resource::<Stage>()?;
    s.until = now + 0.5;
    // Место узлов на поле вида не меняет.
    let mut bare = g.clone();
    if let Some(l) = bare["nodes"].as_array_mut() { for n in l { if let Some(o) = n.as_object_mut() { o.remove("at"); } } }
    let key = format!("{file}{bare}");
    if key != s.last && let Ok(text) = visual_shader::to_wesl(g) {
        let _ = w.resource_mut::<Assets<Shader>>().insert(s.shader.id(), Shader::from_wesl(text, "forge/preview.wesl"));
        if let Some(mut m) = w.resource_mut::<Assets<ShaderMaterial>>().get_mut(&s.material) { m.p = forge_runtime::visual::pack(&visual_shader::fill(g, &Value::Null)) }
        visual_shader::load::show(w, file, g);
        s.last = key;
    }
    let id = w.resource::<EguiUserTextures>().image_id(&s.image);
    w.insert_resource(s);
    // Шейдер может зависеть от времени: пока он на виду, кадры идут.
    ed.awake = std::time::Instant::now();
    id
}
