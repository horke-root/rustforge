//! Окно «Сборка игры»: для каких систем собрать, чего для этого не хватает, поставить на телефон.
//! Проект может собираться по-своему: плагины с `menu = "build"` показаны здесь же, первыми.
use forge_core::{lang::{say, tl}, tf};
use crate::state::{Ed, Tab};
use bevy_egui::egui::{CollapsingHeader, Frame, RichText, ScrollArea, Ui};
use forge_build::{make, platform, tools};
use forge_core::project::{Profile, Step};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// Готовность одной системы на этом компьютере.
pub struct Ready {
    pub id: String,
    pub title: String,
    pub player: bool,
    /// Можно ли собрать проигрыватель отсюда.
    pub here: bool,
    pub server: bool,
    hosts: String,
    /// Пометка и строка про каждый инструмент.
    pub lines: Vec<(&'static str, String)>,
}
impl Ready {
    pub fn state(&self) -> String {
        let bad = self.lines.iter().any(|l| l.0 == "✖");
        match (self.player, self.here) {
            (true, _) if !bad => tl("готово к сборке").into(),
            (false, true) if !bad => tl("готово, первая сборка займёт несколько минут").into(),
            (_, true) => tl("не хватает инструментов").into(),
            _ => tf!("собирают на: {}", self.hosts),
        }
    }
}
/// Опрашивает программы, поэтому занимает до секунды: из окна вызывать в отдельном потоке.
pub fn look() -> Result<Vec<Ready>, String> {
    platform::all()?.into_iter().map(|p| {
        let here = p.hosts.iter().any(|h| h == platform::host());
        let mut lines = vec![];
        if here {
            for f in tools::find(&p, &mut tools::vars()) {
                lines.push(match &f.dir {
                    Some(d) if f.ok() => ("✔", format!("{} {} [{}] {}", f.tool.title, f.version, f.tool.id, d.display())),
                    _ => (if f.tool.optional { "·" } else { "✖" }, format!("{} [{}]: {}. {}", f.tool.title, f.tool.id, f.bad, f.tool.how)),
                });
            }
            if let Err(e) = tools::target(&p.build("")?.1.triple) { lines.push(("✖", tf!("Rust для этой системы: {e}"))) }
        }
        Ok(Ready { player: make::player(&p).is_some(), here, server: p.traits.server, hosts: p.hosts.join(", "), id: p.id, title: p.title, lines })
    }).collect()
}

type Answer = Arc<Mutex<Option<Result<Vec<Ready>, String>>>>;
#[derive(Default)]
pub struct State {
    list: Vec<Ready>,
    wait: Option<Answer>,
    chosen: BTreeSet<String>,
    server: bool,
    zip: bool,
    asked: bool,
}

/// Сборка идёт отдельной программой: редактор не ждёт, а её вывод виден в «Запусках».
pub fn start(ed: &mut Ed, list: &str, server: bool, zip: bool, run: bool) -> Result<(), String> {
    for id in list.split(',') { platform::get(id)?; }
    ed.ws.save_all()?;
    let to = format!("${{project}}/build/{}", if list.contains(',') { "all" } else { list }) + if server { "-server" } else { "" };
    let mut args: Vec<String> = ["export", "${project}", &to, "--for", list, "--strict"].map(String::from).into();
    for (on, k) in [(server, "--server"), (zip, "--zip"), (run, "--run")] { if on { args.push(k.into()) } }
    let root = ed.ws.root.clone();
    ed.run.start(Profile { name: tl("Сборка игры").into(), steps: vec![Step { name: tf!("Сборка: {list}"), cmd: "${forge}".into(), args, ..Default::default() }], ..Default::default() }, vec![], &root)?;
    ed.open(Tab::Run);
    Ok(())
}

pub fn panel(ui: &mut Ui, ed: &mut Ed) {
    let own = ed.plugins.in_menu("build");
    if own.is_empty() { return systems(ui, ed, true) }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (file, title) in own {
            ui.heading(say(&title));
            ui.push_id(&file, |ui| crate::plugins::body(ui, ed, &file));
            ui.separator();
        }
        // Содержимое спрятанного раздела не рисуется, поэтому и инструменты без нужды не опрашиваются.
        CollapsingHeader::new(tl("Сборка проигрывателем Forge")).show(ui, |ui| systems(ui, ed, false));
    });
}
/// Сборка самим движком. scroll: список прокручивается сам, а не вместе с окном.
fn systems(ui: &mut Ui, ed: &mut Ed, scroll: bool) {
    if !ed.build.asked { ed.build.asked = true; ask(ed) }
    if let Some(r) = ed.build.wait.as_ref().and_then(|w| w.lock().unwrap().take()) { ed.build.wait = None; if let Some(l) = ed.check(r) { ed.build.list = l } }
    let (mut go, mut again) = (None, false);
    ui.horizontal_wrapped(|ui| {
        let list = ed.build.chosen.iter().cloned().collect::<Vec<_>>().join(",");
        ui.add_enabled_ui(!list.is_empty() && !ed.run.running(), |ui| {
            if ui.button(tl("🔨 Собрать")).on_hover_text(tl("В папку build внутри проекта")).clicked() { go = Some((list.clone(), false)) }
            if ui.add_enabled(ed.build.chosen.len() == 1, bevy_egui::egui::Button::new(tl("▶ Собрать и запустить"))).on_hover_text(tl("На этом компьютере, в браузере или на подключённом телефоне")).clicked() { go = Some((list, true)) }
        });
        ui.checkbox(&mut ed.build.server, tl("Сервер без окна"));
        ui.checkbox(&mut ed.build.zip, tl("Архив zip"));
        if ui.button(tl("Проверить снова")).clicked() { again = true }
        if ed.build.wait.is_some() { ui.spinner(); }
    });
    ui.weak(tl("Что класть в игру и чем системы отличаются: «Настройки проекта», раздел «Сборка»."));
    let State { list, chosen, server, .. } = &mut ed.build;
    let mut rows = |ui: &mut Ui| for r in list.iter() {
        let can = r.here && (!*server || r.server) || r.player;
        if !can { chosen.remove(&r.id); }
        Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let mut on = chosen.contains(&r.id);
                if ui.add_enabled(can, bevy_egui::egui::Checkbox::new(&mut on, RichText::new(say(&r.title)).strong())).changed() { if on { chosen.insert(r.id.clone()); } else { chosen.remove(&r.id); } }
                ui.label(say(r.state()));
            });
            if !r.lines.is_empty() { CollapsingHeader::new(tl("Инструменты")).id_salt(&r.id).default_open(r.lines.iter().any(|l| l.0 == "✖")).show(ui, |ui| for (m, l) in &r.lines { ui.horizontal_wrapped(|ui| { ui.label(say(*m)); ui.label(say(l)); }); }); }
        });
    };
    if scroll { ScrollArea::vertical().auto_shrink(false).show(ui, rows); } else { rows(ui) }
    if again { ask(ed) }
    if let Some((l, run)) = go { let r = start(ed, &l, ed.build.server, ed.build.zip, run); ed.check(r); }
}
fn ask(ed: &mut Ed) {
    let a = Answer::default();
    ed.build.wait = Some(a.clone());
    std::thread::spawn(move || { let r = look(); *a.lock().unwrap() = Some(r) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_egui::egui::{Context, RawInput, Rect, Shape, pos2, vec2};

    /// Рисует окно без экрана и возвращает все его надписи.
    fn words(ed: &mut Ed) -> String {
        let ctx = Context::default();
        let mut all = String::new();
        // Первый проход egui только меряет.
        for _ in 0..3 {
            let input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 1600.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| panel(ui, ed));
            // Видеокарты здесь нет: картинки кадра выбрасываем явно, иначе egui сочтёт их потерянными.
            out.textures_delta.clear();
            all = out.shapes.iter().filter_map(|s| if let Shape::Text(t) = &s.shape { Some(t.galley.text().to_string() + "\n") } else { None }).collect();
        }
        all
    }
    fn open(name: &str, plugin: &str) -> (std::path::PathBuf, Ed) {
        let dir = std::env::temp_dir().join(format!("forge-build-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("editor")).unwrap();
        std::fs::write(dir.join("forge.project.json"), r#"{ "format": "forge.project/1", "name": "Проба" }"#).unwrap();
        std::fs::write(dir.join("editor/own.py"), plugin).unwrap();
        let mut ed = Ed::with(&dir, Default::default(), Default::default(), Default::default()).unwrap();
        crate::plugins::refresh(&mut ed);
        (dir, ed)
    }

    #[test]
    fn project_adds_its_own_build_menu() {
        let (dir, mut ed) = open("own", "title = 'Моя сборка'\nmenu = 'build'\ndef draw():\n    ui.label('своё поле')\n");
        let t = words(&mut ed);
        assert!(t.contains("Моя сборка") && t.contains("своё поле") && t.contains("Сборка проигрывателем Forge"), "{t}");
        assert!(!ed.build.asked, "инструменты движка не опрашиваются, пока раздел закрыт");
        // Ошибка плагина не уносит окно.
        std::fs::write(dir.join("editor/own.py"), "title = 'Моя'\nmenu = 'build'\ndef draw():\n    нет_такого()\n").unwrap();
        ed.plugins = Default::default();
        crate::plugins::refresh(&mut ed);
        let t = words(&mut ed);
        assert!(t.contains("нет_такого") && t.contains("Сборка проигрывателем Forge"), "{t}");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn without_a_plugin_the_window_is_the_same_as_before() {
        let (dir, mut ed) = open("plain", "title = 'Другое'\ndef draw():\n    ui.label('не сюда')\n");
        let t = words(&mut ed);
        assert!(!t.contains("не сюда") && t.contains("Сервер без окна"), "{t}");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn one_menu_opens_nothing_else_and_leaves_no_trace() {
        let (dir, mut ed) = open("menu", "");
        assert!(ed.menu("нет").is_err());
        ed.menu("build").unwrap();
        for t in [Tab::Run, Tab::Git] { ed.open(t) }
        ed.settle();
        assert!(ed.dock.find_tab(&Tab::Build).is_some() && ed.dock.find_tab(&Tab::Run).is_some() && ed.dock.find_tab(&Tab::Git).is_none());
        ed.remember();
        assert!(!dir.join(".forge/session.json").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
