//! Масштабирование: сцена рисуется меньше, чем экран, и увеличивается умным фильтром. Интерфейс игры остаётся чётким.
//!
//! Встроен FSR 1 (AMD, MIT): работает на любой видеокарте и в браузере, чужих файлов не требует.
//! DLSS и XeSS закрыты лицензиями NVIDIA и Intel, поэтому в движок не входят: место для них здесь же, `pick` решает, кто работает.
use bevy::camera::MainPassResolutionOverride;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_resource::binding_types::{texture_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{ExtractedView, ViewTarget, prepare_view_targets};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use std::collections::HashMap;

/// Чем увеличивать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum With {
    Fsr,
    Dlss,
}
/// Во сколько раз сцена меньше экрана по каждой стороне. None: масштабирования нет.
pub fn ratio(name: &str) -> Option<f32> {
    match name { "ultra" => Some(1.3), "quality" => Some(1.5), "balanced" => Some(1.7), "performance" => Some(2.0), _ => None }
}
/// Кто будет работать на самом деле и почему не тот, кого просили.
pub fn pick(want: &str, dlss: bool) -> (With, Option<&'static str>) {
    match want {
        "dlss" if dlss => (With::Dlss, None),
        "dlss" if cfg!(feature = "dlss") => (With::Fsr, Some("DLSS на этой видеокарте не работает, включён FSR")),
        "dlss" => (With::Fsr, Some("DLSS в этой сборке нет, включён FSR. Как собрать с DLSS: docs/upscaling.md")),
        "xess" => (With::Fsr, Some("XeSS в движке пока нет, включён FSR. Что для него нужно: docs/upscaling.md")),
        "auto" if dlss => (With::Dlss, None),
        _ => (With::Fsr, None),
    }
}

/// Ставится на камеру. Сглаживать нужно до увеличения, поэтому вместе с ним работает MSAA.
#[derive(Component, Clone, Copy, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct Upscale(pub f32);

#[derive(Resource)]
struct Easu {
    layout: BindGroupLayoutDescriptor,
    vertex: VertexState,
    shader: Handle<Shader>,
    ready: HashMap<TextureFormat, CachedRenderPipelineId>,
}
#[derive(Component)]
struct Prepared {
    pipeline: CachedRenderPipelineId,
    sizes: Buffer,
}

/// Bevy 0.20 делит экран на клетки со светом по полному размеру, а рисует в уменьшенный: часть ламп пропадала бы.
/// Правим одну строку его шейдера. Без масштабирования множитель равен единице и ничего не меняет.
const CLUSTERS: &str = "embedded://bevy_pbr/render/clustered_forward.wesl";
const WAS: &str = "(frag_coord - bindings::view.viewport.xy) * bindings::lights.cluster_factors.xy";
const NOW: &str = "(frag_coord - bindings::view.viewport.xy) * bindings::lights.cluster_factors.xy * bindings::view.viewport.zw / bindings::view.main_pass_viewport.zw";
fn mend(mut done: Local<bool>, mut held: Local<Option<Handle<Shader>>>, server: Res<AssetServer>, mut all: ResMut<Assets<Shader>>) {
    if *done { return }
    let h = held.get_or_insert_with(|| server.load(CLUSTERS)).clone();
    let Some(s) = all.get(&h) else { return };
    *done = true;
    let text = s.source.as_str().to_string();
    if !text.contains(WAS) { return crate::log::push("warn", "графика", "Bevy изменился: проверьте свет при масштабировании (upscale.rs)") }
    let mut s = s.clone();
    s.source = bevy::shader::Source::Wesl(text.replace(WAS, NOW).into());
    let _ = all.insert(h.id(), s);
}

pub fn plugin(app: &mut App) {
    app.add_systems(Update, mend);
    bevy::asset::embedded_asset!(app, "fsr.wgsl");
    app.add_plugins(ExtractComponentPlugin::<Upscale>::default());
    let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
    r.add_systems(RenderStartup, |mut c: Commands, v: Res<FullscreenShader>, a: Res<AssetServer>| {
        let layout = BindGroupLayoutDescriptor::new("forge_fsr", &BindGroupLayoutEntries::sequential(ShaderStages::FRAGMENT, (texture_2d(TextureSampleType::Float { filterable: false }), uniform_buffer::<Vec4>(false))));
        c.insert_resource(Easu { layout, vertex: v.to_vertex_state(), shader: bevy::asset::load_embedded_asset!(a.as_ref(), "fsr.wgsl"), ready: HashMap::new() });
    });
    r.add_systems(Render, prepare.in_set(RenderSystems::PrepareViews).before(prepare_view_targets));
    // Раньше сияния, цветокоррекции и сглаживания по экрану: им нужна уже полная картинка.
    r.add_systems(Core3d, draw.in_set(Core3dSystems::EarlyPostProcess));
}

fn prepare(mut c: Commands, mut easu: ResMut<Easu>, cache: Res<PipelineCache>, device: Res<RenderDevice>, queue: Res<RenderQueue>, views: Query<(Entity, &ExtractedView, Option<&Upscale>, Option<&Prepared>), Or<(bevy::prelude::With<Upscale>, bevy::prelude::With<Prepared>)>>) {
    for (e, v, up, old) in &views {
        let Some(up) = up else { c.entity(e).remove::<(Prepared, MainPassResolutionOverride)>(); continue };
        let full = v.viewport.zw();
        let drawn = (full.as_vec2() / up.0.clamp(1.0, 3.0)).round().as_uvec2().max(UVec2::ONE);
        let data: Vec<u8> = [drawn.x, drawn.y, full.x, full.y].iter().flat_map(|x| (*x as f32).to_le_bytes()).collect();
        let sizes = match old {
            Some(p) => { queue.write_buffer(&p.sizes, 0, &data); p.sizes.clone() }
            None => device.create_buffer_with_data(&BufferInitDescriptor { label: Some("forge_fsr"), contents: &data, usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST }),
        };
        let Easu { layout, vertex, shader, ready } = &mut *easu;
        let pipeline = *ready.entry(v.target_format).or_insert_with(|| cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some("forge_fsr".into()),
            layout: vec![layout.clone()],
            vertex: vertex.clone(),
            fragment: Some(FragmentState { shader: shader.clone(), targets: vec![Some(ColorTargetState { format: v.target_format, blend: None, write_mask: ColorWrites::ALL })], ..default() }),
            ..default()
        }));
        // Пока фильтр не собран, рисуем в полный размер, а не мелкую картинку в углу.
        let ready = cache.get_render_pipeline(pipeline).is_some();
        let mut x = c.entity(e);
        x.insert(Prepared { pipeline, sizes });
        if ready { x.insert(MainPassResolutionOverride(drawn)); } else { x.remove::<MainPassResolutionOverride>(); }
    }
}

fn draw(view: ViewQuery<(&ViewTarget, &Prepared, &MainPassResolutionOverride)>, easu: Res<Easu>, cache: Res<PipelineCache>, mut ctx: RenderContext) {
    let (target, p, _) = view.into_inner();
    let Some(pipeline) = cache.get_render_pipeline(p.pipeline) else { return };
    let post = target.post_process_write();
    let group = ctx.render_device().create_bind_group("forge_fsr", &cache.get_bind_group_layout(&easu.layout), &BindGroupEntries::sequential((post.source, p.sizes.as_entire_binding())));
    let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("forge_fsr"),
        color_attachments: &[Some(RenderPassColorAttachment { view: post.destination, depth_slice: None, resolve_target: None, ops: Operations::default() })],
        ..default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..3, 0..1);
}

/// NVIDIA просит у каждой игры свой постоянный номер: получаем его из названия проекта.
#[cfg(feature = "dlss")]
pub struct DlssName(pub String);
#[cfg(feature = "dlss")]
impl Plugin for DlssName {
    fn build(&self, app: &mut App) {
        let mut b = [0u8; 16];
        for (i, c) in self.0.bytes().enumerate() { b[i % 16] = b[i % 16].wrapping_mul(31).wrapping_add(c) }
        app.insert_resource(bevy::anti_alias::dlss::DlssProjectId(bevy::asset::uuid::Builder::from_custom_bytes(b).into_uuid()));
    }
}
/// Работает ли DLSS на этой видеокарте.
#[cfg(feature = "dlss")]
pub type Dlss = bevy::anti_alias::dlss::DlssSuperResolutionSupported;
#[cfg(feature = "dlss")]
pub fn dlss(name: &str) -> bevy::anti_alias::dlss::Dlss {
    use bevy::anti_alias::dlss::DlssPerfQualityMode as M;
    bevy::anti_alias::dlss::Dlss { perf_quality_mode: match name { "ultra" => M::Dlaa, "quality" => M::Quality, "balanced" => M::Balanced, _ => M::Performance }, ..default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asks_for_dlss_and_still_gets_a_picture() {
        assert_eq!(pick("dlss", false).0, With::Fsr);
        assert!(pick("dlss", false).1.is_some() && pick("xess", true).1.is_some());
        assert_eq!(pick("auto", true), (With::Dlss, None));
        assert_eq!(pick("auto", false), (With::Fsr, None));
        assert!(ratio("off").is_none() && ratio("performance") == Some(2.0));
    }
    #[test]
    fn filter_is_valid_everywhere() {
        let m = naga::front::wgsl::parse_str(include_str!("fsr.wgsl")).unwrap();
        let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&m).unwrap();
        naga::back::msl::write_string(&m, &info, &naga::back::msl::Options { fake_missing_bindings: true, ..Default::default() }, &Default::default()).unwrap();
        naga::back::hlsl::Writer::new(&mut String::new(), &naga::back::hlsl::Options { fake_missing_bindings: true, ..Default::default() }, &Default::default()).write(&m, &info, None).unwrap();
    }
}
