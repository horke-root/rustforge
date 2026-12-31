//! Запуски в редакторе: кнопки и вывод. Сами программы ведёт `forge_run`.
use forge_core::{lang::{say, tl}, tf};
use crate::state::{Ed, Tab};
use bevy_egui::egui::{self, RichText, ScrollArea, Ui};
pub use forge_run::{Runner, vars};

pub fn start(ed: &mut Ed, name: &str) {
    start_with(ed, name, vec![])
}
pub fn start_with(ed: &mut Ed, name: &str, vars: Vec<(String, String)>) {
    let Some(p) = ed.ws.project.run.iter().find(|p| p.name == name).cloned() else { return ed.fail(tf!("запуска «{name}» нет")) };
    // Игра должна увидеть последние правки.
    let r = ed.ws.save_all();
    if ed.check(r).is_none() { return }
    let embed = p.steps.iter().any(|s| !s.embed.is_empty());
    let root = ed.ws.root.clone();
    let r = ed.run.start(p, vars, &root);
    if ed.check(r).is_none() { return }
    ed.open(if embed { Tab::Game } else { Tab::Run });
    // Не запрещаем: игра может обойтись и без этого поля. Но о причине человек узнает заранее.
    match ed.ws.validate().as_slice() {
        [] => ed.say(tf!("Запускаю: {name}")),
        [first, more @ ..] => ed.fail(tf!("Запускаю: {name}. В данных есть ошибки ({}): {}. Все: вкладка «Проблемы»", more.len() + 1, first.what)),
    }
}

pub fn panel(ui: &mut Ui, ed: &mut Ed) {
    ui.horizontal_wrapped(|ui| {
        for p in ed.ws.project.run.clone() { if ui.button(say(format!("▶ {}", p.name))).on_hover_text(say(&p.about)).clicked() { start(ed, &p.name) } }
        if ed.run.running() && ui.button(tl("⏹ Остановить")).clicked() { ed.run.stop() }
        if ed.ws.project.run.is_empty() { ui.weak(tl("Способы запуска описывают в настройках проекта, раздел run")); }
    });
    ui.horizontal(|ui| for (i, j) in ed.run.jobs.iter().enumerate() {
        let mark = match j.end { None if j.is_ready || j.ready.is_empty() => "●", None => "…", Some(0) => "✔", Some(_) => "✖" };
        if ui.selectable_label(ed.run.look == i, say(format!("{mark} {}", j.name))).clicked() { ed.run.look = i }
    });
    if let Some(j) = ed.run.jobs.get(ed.run.look) {
        let lines: Vec<String> = j.log.lock().unwrap().iter().cloned().collect();
        ScrollArea::both().auto_shrink(false).stick_to_bottom(true).show_rows(ui, 16.0, lines.len(), |ui, r| for l in &lines[r] { ui.label(RichText::new(say(l)).monospace()); });
        let _ = egui::Id::NULL;
    }
}
