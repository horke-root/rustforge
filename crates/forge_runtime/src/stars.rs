//! Звёзды настоящего неба: 8912 ярчайших, на своих местах, со своим цветом и мерцанием.
//!
//! Перенос на Rust из O3DE (Gems/Stars), лицензия MIT:
//! Copyright (c) Contributors to the Open 3D Engine Project. Каталог `data/default.stars` оттуда же.
use crate::registry::*;
use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use bevy::render::render_resource::*;
use bevy::shader::ShaderRef;

const CATALOG: &[u8] = include_bytes!("../data/default.stars");

#[derive(Asset, TypePath, AsBindGroup, Clone)]
struct StarMaterial {
    /// Выдержка, мерцание, размер, доля видимости.
    #[uniform(0)]
    p: Vec4,
}
impl Material for StarMaterial {
    fn vertex_shader() -> ShaderRef { "embedded://forge_runtime/stars.wesl".into() }
    fn fragment_shader() -> ShaderRef { "embedded://forge_runtime/stars.wesl".into() }
    fn alpha_mode(&self) -> AlphaMode { AlphaMode::Add }
    // Звёзды дальше всего прозрачного.
    fn depth_bias(&self) -> f32 { -1e9 }
    fn enable_prepass() -> bool { false }
    fn enable_shadows() -> bool { false }
    fn specialize(_: &bevy::pbr::MaterialPipeline, d: &mut RenderPipelineDescriptor, _: &bevy::mesh::MeshVertexBufferLayoutRef, _: bevy::pbr::MaterialPipelineKey<Self>) -> Result<(), SpecializedMeshPipelineError> {
        d.primitive.cull_mode = None;
        Ok(())
    }
}

pub fn plugin(app: &mut App) {
    add(app, "stars", "Звёзды", "Мир", "Настоящее ночное небо: созвездия на своих местах. Поворот предмета крутит небо. Поверх неба из шейдера не видны.", vec![
        num("exposure", "Яркость", 1.0, 0.0, 32.0).help("Каждая единица вдвое ярче."),
        num("twinkle", "Мерцание", 0.5, 0.0, 10.0).help("В космосе звёзды не мерцают: поставьте 0."),
        num("radius", "Размер в точках", 7.0, 0.0, 64.0),
    ], |w, e, p| {
        if !w.contains_resource::<Assets<StarMaterial>>() { return }
        let mesh = w.resource_mut::<Assets<Mesh>>().add(sphere(&read(CATALOG)));
        let material = w.resource_mut::<Assets<StarMaterial>>().add(StarMaterial { p: Vec4::new(p.f("exposure"), p.f("twinkle"), p.f("radius"), 1.0) });
        w.entity_mut(e).insert((Mesh3d(mesh), MeshMaterial3d(material), NoFrustumCulling, NotShadowCaster, NotShadowReceiver));
    }, |w, e| { w.entity_mut(e).remove::<(Mesh3d, MeshMaterial3d<StarMaterial>, NoFrustumCulling)>(); });
    if dry(app) { return }
    embedded_asset!(app, "stars.wesl");
    app.add_plugins(MaterialPlugin::<StarMaterial>::default());
}

/// Направление (Y вверх), цвет и видимая величина, всё от 0 до 1.
fn read(b: &[u8]) -> Vec<(Vec3, [f32; 4])> {
    let word = |i: usize| b.get(i..i + 4).map(|x| [x[0], x[1], x[2], x[3]]);
    if b.get(..4) != Some(b"STAR") || word(4) != Some([1, 0, 1, 0]) { return vec![] }
    let count = word(8).map_or(0, u32::from_le_bytes) as usize;
    b[12..].as_chunks::<12>().0.iter().take(count).map(|s| {
        let f = |i: usize| f32::from_le_bytes([s[i], s[i + 1], s[i + 2], s[i + 3]]);
        // Прямое восхождение в часах, склонение в градусах.
        let (a, d) = ((f(0) * 15.0).to_radians(), f(4).to_radians());
        let c = |i: usize| s[i] as f32 / 255.0;
        (Vec3::new(-d.cos() * a.sin(), d.sin(), -d.cos() * a.cos()), [c(8), c(9), c(10), c(11)])
    }).collect()
}
fn sphere(stars: &[(Vec3, [f32; 4])]) -> Mesh {
    const CORNERS: [[f32; 2]; 6] = [[1.0, 1.0], [0.0, 1.0], [1.0, 0.0], [1.0, 0.0], [0.0, 1.0], [0.0, 0.0]];
    let each = |f: &dyn Fn(usize) -> [f32; 4]| -> Vec<[f32; 4]> { (0..stars.len()).flat_map(|i| [f(i); 6]).collect() };
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, stars.iter().flat_map(|s| [s.0.to_array(); 6]).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, stars.iter().flat_map(|_| CORNERS).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, each(&|i| stars[i].1))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_is_the_real_sky() {
        let all = read(CATALOG);
        assert_eq!(all.len(), 8912);
        assert!(all.iter().all(|s| (s.0.length() - 1.0).abs() < 1e-3));
        // Ярчайшая звезда неба Сириус: восхождение 6 ч 45 мин, склонение -16.7 градуса.
        let top = all.iter().max_by(|a, b| a.1[3].total_cmp(&b.1[3])).unwrap();
        assert!((top.0.y.asin().to_degrees() + 16.7).abs() < 0.2, "{top:?}");
        // Полярная почти над полюсом.
        assert!(all.iter().any(|s| s.0.y > 0.9998 && s.1[3] > 0.5));
        assert!(read(b"STAR").is_empty() && read(b"").is_empty());
    }
}
