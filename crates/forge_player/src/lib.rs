//! Игра без командной строки: в браузере и на телефоне её запускает оболочка, а файлы лежат в наборе `forge.pack.json`.
#![cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
use bevy::prelude::*;
use forge_core::{Project, disk};
use forge_runtime::{ForgePlugin, Level, Mode, log};
use std::path::PathBuf;

/// Запускает игру из набора. Картинки, модели и звуки движок догружает сам из папки `assets`.
fn run(text: &str, save: fn(&str, &str) -> Result<(), String>, load: fn(&str) -> Option<String>) -> Result<(), String> {
    let files = serde_json::from_str(text).map_err(|e| format!("forge.pack.json: {e}"))?;
    disk::mount(disk::Pack { files, save, load });
    let root = PathBuf::from("assets");
    let project = Project::load(&root)?;
    let mut app = App::new();
    app.add_plugins(forge_runtime::base(&root, &project, &project.name));
    // Страница в фоне и так не рисуется: браузер сам останавливает кадры.
    #[cfg(target_arch = "wasm32")]
    app.insert_resource(bevy::winit::WinitSettings::continuous());
    let scene = project.main.clone();
    app.add_plugins(ForgePlugin { root, project, mode: Mode { play: true, ..default() }, headless: false });
    app.world_mut().resource_mut::<Level>().next = Some(scene);
    app.add_systems(Last, |mut n: Local<u64>| for l in log::since(*n) { *n = l.n; bevy::log::info!(target: "game", "[{}] {}: {}", l.level, l.from, l.text) });
    app.run();
    Ok(())
}

#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = "export function forge_save(k, v) { try { localStorage.setItem('forge:' + document.title + ':' + k, v); return true } catch { return false } } export function forge_load(k) { return localStorage.getItem('forge:' + document.title + ':' + k) ?? undefined }")]
    extern "C" {
        fn forge_save(k: &str, v: &str) -> bool;
        fn forge_load(k: &str) -> Option<String>;
    }

    #[wasm_bindgen]
    pub fn start(pack: &str) -> Result<(), JsValue> {
        super::run(pack, |k, v| if forge_save(k, v) { Ok(()) } else { Err("браузер не дал места для сохранения".into()) }, |k| forge_load(k)).map_err(|e| JsValue::from_str(&e))
    }
}

/// Телефон: сохранения лежат в личной папке приложения.
#[cfg(any(target_os = "android", target_os = "ios"))]
mod phone {
    use std::path::PathBuf;
    use std::sync::OnceLock;
    static HOME: OnceLock<PathBuf> = OnceLock::new();

    fn file(k: &str) -> Option<PathBuf> {
        Some(HOME.get()?.join(k.replace(['/', '\\', ':'], "_")))
    }
    fn save(k: &str, v: &str) -> Result<(), String> {
        file(k).ok_or("телефон не дал папку для сохранений".to_string()).and_then(|f| std::fs::write(f, v).map_err(|e| e.to_string()))
    }
    fn load(k: &str) -> Option<String> {
        std::fs::read_to_string(file(k)?).ok()
    }
    pub fn start(pack: &str, home: Option<PathBuf>) {
        if let Some(h) = home { let _ = HOME.set(h); }
        if let Err(e) = super::run(pack, save, load) { panic!("{e}") }
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: bevy::android::android_activity::AndroidApp) {
    use std::io::Read;
    let mut text = String::new();
    if let Some(mut f) = app.asset_manager().open(c"forge.pack.json") { let _ = f.read_to_string(&mut text); }
    let home = app.internal_data_path();
    let _ = bevy::android::ANDROID_APP.set(app);
    phone::start(&text, home);
}

/// На iOS файлы игры лежат рядом с программой, в папке `assets`.
#[cfg(target_os = "ios")]
pub fn ios() {
    let dir = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)).unwrap_or_default();
    let text = std::fs::read_to_string(dir.join("forge.pack.json")).unwrap_or_default();
    phone::start(&text, std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Documents")));
}
