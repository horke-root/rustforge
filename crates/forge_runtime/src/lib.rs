//! Рантайм Forge. Тот же код работает в готовой игре и в окне редактора.
//!
//! Каждая система: отдельный модуль. Он сам описывает свои компоненты (поля, подсказки, пределы),
//! и по этому описанию строятся инспектор, проверка и подсказки для нейросети.
//! Модуль выключается в проекте строкой `"modules": { "physics3d": false }`, остальное работает дальше.

use bevy::asset::{AssetMetaCheck, AssetPlugin};
use bevy::prelude::*;
use forge_core::Project;
use serde_json::Value;
use std::path::PathBuf;

pub mod ai;
pub mod anim;
pub mod audio;
#[cfg(all(feature = "dotnet", not(target_arch = "wasm32")))]
pub mod dotnet;
pub mod economy;
pub mod host;
pub mod input;
pub mod jobs;
pub mod level;
pub mod log;
#[cfg(feature = "lua")]
pub mod lua;
#[cfg(feature = "python")]
pub mod python;
#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
pub mod native;
pub mod nav;
pub mod net;
pub mod particles;
#[cfg(any(feature = "physics2d", feature = "physics3d"))]
pub mod physics;
pub mod registry;
pub mod script;
pub mod stars;
pub mod terrain;
pub mod ui;
pub mod upscale;
pub mod visual;
pub mod visual_graph;
pub mod visual_shader;

pub use level::{Level, Parts, SceneId};
pub use registry::{Component as ComponentDef, P, Registry};

/// Играем или правим. В правке скрипты, звук и физика стоят.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Mode {
    pub play: bool,
    pub paused: bool,
    /// Один кадр и снова пауза.
    pub step: bool,
}
impl Mode {
    pub fn runs(&self) -> bool {
        self.play && (!self.paused || self.step)
    }
}
pub fn runs(m: Res<Mode>) -> bool {
    m.runs()
}

#[derive(Resource, Clone)]
pub struct Game {
    pub root: PathBuf,
    pub project: Project,
    /// Куда рисуют камеры игры: None это окно, в редакторе картинка панели.
    pub target: Option<Handle<Image>>,
    /// Сервер без окна: графику и звук не заводим.
    pub headless: bool,
}
impl Game {
    /// «scout» → «content/models/scout.glb»: правило задаёт проект.
    pub fn model(&self, name: &str) -> String {
        if name.contains('.') { name.into() } else { format!("{}/{name}.glb", self.project.text("models", "models")) }
    }
}

/// Порядок внутри кадра.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum Step {
    Input,
    Script,
    Systems,
    Show,
}

pub struct ForgePlugin {
    pub root: PathBuf,
    pub project: Project,
    pub mode: Mode,
    pub headless: bool,
}

impl Plugin for ForgePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.mode)
            .insert_resource(Game { root: self.root.clone(), project: self.project.clone(), target: None, headless: self.headless })
            .init_resource::<Registry>()
            .init_resource::<Level>()
            .configure_sets(Update, (Step::Input, Step::Script, Step::Systems, Step::Show).chain())
            .add_systems(Last, |mut m: ResMut<Mode>| if m.step { m.step = false });
        app.add_plugins((level::plugin, input::plugin, host::plugin));
        let on = |id: &str| self.project.module(id);
        if !self.headless {
            app.add_plugins(visual::plugin);
        } else {
            visual::describe(app);
        }
        #[cfg(any(feature = "physics2d", feature = "physics3d"))]
        app.add_plugins(physics::Physics { d3: on("physics3d"), d2: on("physics2d") });
        app.add_plugins(script::plugin);
        #[cfg(feature = "python")]
        if on("python") {
            app.add_plugins(python::plugin);
        }
        #[cfg(feature = "lua")]
        if on("lua") {
            app.add_plugins(lua::plugin);
        }
        #[cfg(all(feature = "native", not(target_arch = "wasm32")))]
        if on("native") {
            app.add_plugins(native::plugin);
        }
        #[cfg(all(feature = "dotnet", not(target_arch = "wasm32")))]
        if on("csharp") {
            app.add_plugins(dotnet::plugin);
        }
        if on("economy") {
            app.add_plugins(economy::plugin);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if on("live") && self.headless {
            app.add_plugins(economy::live::plugin);
        }
        if on("jobs") {
            app.add_plugins(jobs::plugin);
        }
        if on("nav") {
            app.add_plugins(nav::plugin);
        }
        if on("net") {
            app.add_plugins(net::plugin);
        }
        if on("ai") {
            app.add_plugins(ai::plugin);
        }
        if on("animation") {
            app.add_plugins(anim::plugin);
        }
        if self.headless { app.insert_resource(registry::Dry); }
        if on("terrain") {
            app.add_plugins(terrain::plugin);
        }
        if on("stars") {
            app.add_plugins(stars::plugin);
        }
        if on("particles") {
            app.add_plugins(particles::plugin);
        }
        if on("audio") {
            app.add_plugins(audio::plugin);
        }
        if on("ui") {
            app.add_plugins(ui::plugin);
        }
    }
}

/// Готовые модули Bevy с настройками проекта.
pub fn base(root: &std::path::Path, project: &Project, title: &str) -> bevy::app::PluginGroupBuilder {
    use bevy::render::{RenderPlugin, settings::{Backends, RenderCreation, WgpuSettings}};
    let graphics = project.settings.get("graphics").cloned().unwrap_or_default();
    let api = std::env::var("FORGE_GRAPHICS").ok().or_else(|| graphics.get("api").and_then(Value::as_str).map(String::from)).unwrap_or_default();
    let backends = match api.as_str() {
        "vulkan" => Some(Backends::VULKAN),
        "dx12" => Some(Backends::DX12),
        "metal" => Some(Backends::METAL),
        _ => WgpuSettings::default().backends,
    };
    #[allow(unused_mut)]
    let mut settings = WgpuSettings { backends, ..default() };
    #[cfg(feature = "raytracing")]
    if graphics.get("raytracing") == Some(&Value::Bool(true)) {
        settings.features |= bevy::solari::SolariPlugins::required_wgpu_features();
    }
    #[cfg(feature = "virtual_geometry")]
    if graphics.get("virtualGeometry") == Some(&Value::Bool(true)) {
        settings.features |= bevy::pbr::experimental::meshlet::MeshletPlugin::required_wgpu_features();
    }
    let vsync = graphics.get("vsync") != Some(&Value::Bool(false));
    #[allow(unused_mut)]
    let mut all = DefaultPlugins
        .set(AssetPlugin { file_path: root.to_string_lossy().into_owned(), meta_check: AssetMetaCheck::Never, watch_for_changes_override: Some(forge_core::disk::packed().is_none()), ..default() })
        .set(RenderPlugin { render_creation: RenderCreation::Automatic(Box::new(settings)), ..default() })
        .set(bevy::window::WindowPlugin {
            primary_window: Some(Window { title: title.into(), present_mode: if vsync { bevy::window::PresentMode::AutoVsync } else { bevy::window::PresentMode::AutoNoVsync }, ..default() }),
            ..default()
        })
        .set(log::settings());
    #[cfg(feature = "dlss")]
    {
        all = all.add_before::<bevy::anti_alias::dlss::DlssInitPlugin>(upscale::DlssName(project.name.clone()));
    }
    all
}

/// Игра без окна: сервер, проверки, симуляции.
pub fn headless(root: &std::path::Path, project: &Project) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins.set(bevy::app::ScheduleRunnerPlugin::run_loop(std::time::Duration::from_secs_f64(1.0 / 60.0))), TransformPlugin, AssetPlugin { file_path: root.to_string_lossy().into(), ..default() }, bevy::mesh::MeshPlugin, bevy::diagnostic::DiagnosticsPlugin));
    app.init_asset::<Image>();
    app.add_plugins(ForgePlugin { root: root.into(), project: project.clone(), mode: Mode { play: true, ..default() }, headless: true });
    app
}

/// Проигрывает сцену быстрее настоящего времени и рассказывает, что вышло. Нажатия: (кадр, клавиша, сколько кадров).
pub fn simulate(root: &std::path::Path, project: &Project, scene: &str, seconds: f32, press: &[(u32, String, u32)]) -> Value {
    let t = bevy::platform::time::Instant::now();
    let mut app = headless(root, project);
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(std::time::Duration::from_secs_f64(1.0 / 60.0)));
    app.finish();
    app.cleanup();
    let from = log::last();
    app.world_mut().resource_mut::<Level>().next = Some(scene.into());
    let frames = (seconds.clamp(0.0, 3600.0) * 60.0) as u32;
    let mut done = 0;
    for n in 0..frames {
        for (_, k, len) in press.iter().filter(|p| p.0 == n) { app.world_mut().resource_mut::<input::Input>().fake.insert(k.clone(), *len); }
        app.update();
        done = n + 1;
        if app.should_exit().is_some() || t.elapsed().as_secs() > 120 { break }
    }
    let w = app.world_mut();
    let mut list: Vec<Value> = w.query::<(&Name, &Parts, &Transform, Option<&SceneId>)>().iter(w).map(|(n, p, t, id)| serde_json::json!({ "id": id.map(|i| &i.0), "name": n.as_str(), "place": level::place(t), "components": p.0.iter().filter(|c| c.0 != "transform").collect::<std::collections::HashMap<_, _>>() })).collect();
    list.truncate(500);
    let lines: Vec<Value> = log::since(from).into_iter().map(|l| serde_json::json!({ "level": l.level, "from": l.from, "text": l.text, "times": l.times })).collect();
    serde_json::json!({ "seconds": done as f32 / 60.0, "took": t.elapsed().as_secs_f32(), "entities": list, "log": lines })
}
