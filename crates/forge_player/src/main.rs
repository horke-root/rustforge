#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(any(target_arch = "wasm32", target_os = "android", target_os = "ios"), allow(unused_imports))]
//! forge-player [папка] [--scene файл] [--server] [--size 1280x720] [--shot файл.png] [--frames N]
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use forge_core::Project;
use forge_runtime::{ForgePlugin, Level, Mode, log};
use std::path::PathBuf;

#[cfg(target_os = "ios")]
fn main() { forge_game::ios() }
#[cfg(any(target_arch = "wasm32", target_os = "android"))]
fn main() {}

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
fn main() -> AppExit {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // Сборка сервера кладёт рядом ключи, с которыми его запускать.
    if args.is_empty() && let Some(own) = std::env::current_exe().ok().and_then(|e| std::fs::read_to_string(e.with_file_name("forge.args.json")).ok()) { args = serde_json::from_str(&own).unwrap_or_default() }
    let after = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let exe = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)).unwrap_or_default();
    let root = args.first().filter(|a| !a.starts_with("--")).map(PathBuf::from).unwrap_or_else(|| ["game", "../Resources/game"].iter().map(|d| exe.join(d)).find(|d| d.exists()).unwrap_or(".".into()));
    let project = match root.canonicalize().map_err(|e| format!("{}: {e}", root.display())).and_then(|r| Ok((plain(r.clone()), Project::load(&r)?))) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return AppExit::error();
        }
    };
    let (root, project) = project;
    let scene = after("--scene").unwrap_or_else(|| project.main.clone());
    let headless = args.iter().any(|a| a == "--server");
    let mut app = if headless { forge_runtime::headless(&root, &project) } else { App::new() };
    if !headless {
        app.add_plugins(forge_runtime::base(&root, &project, &project.name));
        if let Some(s) = after("--size") && let Some((w, h)) = s.split_once('x') && let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) {
            app.add_systems(PreStartup, move |mut q: Query<&mut Window>| for mut x in &mut q { x.resolution.set(w as f32, h as f32) });
        }
    }
    if !headless { app.add_plugins(ForgePlugin { root, project, mode: Mode { play: true, ..default() }, headless }); }
    app.world_mut().resource_mut::<Level>().next = Some(scene);
    // Журнал в консоль: у сервера и при проверках окна нет.
    app.add_systems(Last, |mut n: Local<u64>| for l in log::since(*n) { *n = l.n; println!("[{}] {}: {}", l.level, l.from, l.text) });
    let frames = after("--frames").and_then(|n| n.parse::<u32>().ok());
    let shot = after("--shot");
    if frames.is_some() || shot.is_some() {
        let last = frames.unwrap_or(120);
        app.add_systems(Update, move |mut n: Local<u32>, mut commands: Commands, mut exit: MessageWriter<AppExit>, busy: Query<(), With<Screenshot>>| {
            *n += 1;
            if *n == last && let Some(f) = &shot { commands.spawn(Screenshot::primary_window()).observe(save_to_disk(f.clone())); }
            if *n > last + 2 && busy.is_empty() { exit.write(AppExit::Success); }
        });
    }
    app.run()
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
/// Windows отдаёт путь вида \\?\C:\…, его понимают не все программы.
fn plain(p: PathBuf) -> PathBuf {
    p.to_str().and_then(|s| s.strip_prefix(r"\\?\")).map(PathBuf::from).unwrap_or(p)
}
