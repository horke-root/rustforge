//! Окно «Сборка игры»: для каких систем собрать, чего для этого не хватает, поставить на телефон.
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
    ed.run.start(Profile { name: tl("Сборка игры").into(), steps: vec![Step { name: tf!("Сборка: {list}"), cmd: "${forge}".into(), args, ..Default::default() }], ..Default::default() }, &root)?;
    ed.open(Tab::Run);
    Ok(())
}

pub fn panel(ui: &mut Ui, ed: &mut Ed) {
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
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for r in list.iter() {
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
    });
    if again { ask(ed) }
    if let Some((l, run)) = go { let r = start(ed, &l, ed.build.server, ed.build.zip, run); ed.check(r); }
}
fn ask(ed: &mut Ed) {
    let a = Answer::default();
    ed.build.wait = Some(a.clone());
    std::thread::spawn(move || { let r = look(); *a.lock().unwrap() = Some(r) });
}
