//! Окно «Сервер»: живая игра за стеклом. Таблицы, действия, числа баланса и журнал приходят от самого сервера.
//! Здесь же связь, которой пользуются окно «Экономика» и нейросеть.
use forge_core::{lang::{say, tl}, tf};
use crate::fields::Form;
use crate::state::{Ed, Tab};
use crate::theme::colors;
use bevy_egui::egui::{self, Button, ComboBox, RichText, ScrollArea, Sense, Slider, TextEdit, Ui};
use egui_extras::{Column, TableBuilder};
use forge_core::Field;
use forge_core::project::Server;
use forge_live::client::{Link, local};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Mutex, mpsc::Receiver};
use std::time::{Duration, Instant};

use forge_run::own_key;

/// Серверы, добавленные человеком, с ключами. Лежат в его папке, а не в проекте: проект уходит в Git.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Saved {
    keys: BTreeMap<String, String>,
    more: Vec<Server>,
}
fn file() -> Option<PathBuf> {
    let home = std::env::var_os("FORGE_HOME").or_else(|| std::env::var_os("USERPROFILE")).or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".forge").join("live.json"))
}

pub enum Want { Hello, Status, Rows, Look, Log, Economy, Job, Start, Done(String) }
type Wait = (Want, Mutex<Receiver<Result<Value, String>>>);

#[derive(Clone, Copy, PartialEq, Default)]
enum Page { #[default] State, Table, Actions, Knobs, Log }

pub struct Live {
    saved: Saved,
    pub server: usize,
    pub link: Option<Link>,
    pub hello: Value,
    pub problem: String,
    wait: Vec<Wait>,
    next: HashMap<&'static str, Instant>,
    page: Page,
    pub table: String,
    pub rows: Value,
    filter: String,
    pub map: crate::live_map::MapView,
    /// Ячейка, которую сейчас правят: строка, поле, текст.
    cell: Option<(String, String, String)>,
    args: Value,
    sure: String,
    log: Vec<(String, String)>,
    seen: u64,
    pub economy: Value,
    pub job: String,
    pub progress: Value,
    pub result: Vec<Value>,
    new: Server,
    new_key: String,
}
impl Default for Live {
    fn default() -> Self {
        let saved = file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Live { saved, server: 0, link: None, hello: Value::Null, problem: String::new(), wait: vec![], next: HashMap::new(), page: Page::State, table: String::new(), rows: Value::Null, filter: String::new(), map: Default::default(), cell: None, args: json!({}), sure: String::new(), log: vec![], seen: 0, economy: Value::Null, job: String::new(), progress: Value::Null, result: vec![], new: Server::default(), new_key: String::new() }
    }
}

impl Live {
    fn save(&self) -> Result<(), String> {
        let f = file().ok_or(tl("не найдена домашняя папка"))?;
        std::fs::create_dir_all(f.parent().unwrap()).and_then(|_| std::fs::write(&f, serde_json::to_string_pretty(&self.saved).unwrap())).map_err(|e| format!("{}: {e}", f.display()))
    }
    pub fn send(&mut self, want: Want, q: Value) {
        if let Some(l) = &self.link { self.wait.push((want, Mutex::new(l.send(q)))) }
    }
    pub fn ready(&self) -> bool {
        self.link.is_some() && self.hello.is_object()
    }
    pub fn close(&mut self) {
        (self.link, self.hello, self.economy, self.rows, self.log, self.seen, self.cell) = (None, Value::Null, Value::Null, Value::Null, vec![], 0, None);
        self.wait.clear();
        self.next.clear();
        if !self.job.is_empty() { self.job.clear(); self.progress = Value::Null }
    }
    /// Пора ли снова спрашивать. Пока ответа нет, второй вопрос не посылаем.
    pub fn due(&mut self, what: &'static str, every: f32) -> bool {
        if self.next.get(what).is_some_and(|t| *t > Instant::now()) || self.wait.len() > 12 { return false }
        self.next.insert(what, Instant::now() + Duration::from_secs_f32(every));
        true
    }
    pub fn again(&mut self, what: &'static str) {
        self.next.remove(what);
    }
}
pub fn servers(ed: &Ed) -> Vec<Server> {
    ed.ws.project.live.iter().chain(&ed.live.saved.more).cloned().collect()
}

pub fn connect(ed: &mut Ed, n: usize) -> Result<(), String> {
    let s = servers(ed).get(n).cloned().ok_or(tl("такого сервера нет"))?;
    let key = if !s.run.is_empty() { own_key().to_string() } else { ed.live.saved.keys.get(&s.url).cloned().ok_or(tf!("для «{}» не задан ключ", s.name))? };
    ed.live.close();
    ed.live.server = n;
    ed.live.link = Some(Link::new(&s.url, &key)?);
    ed.live.problem.clear();
    ed.live.send(Want::Hello, json!({ "op": "hello" }));
    Ok(())
}

/// Разбирает ответы. Зовётся каждый кадр, сам ничего не ждёт.
pub fn tick(ed: &mut Ed) {
    let mut got = vec![];
    ed.live.wait.retain(|(want, rx)| match rx.lock().unwrap().try_recv() {
        Ok(r) => { got.push((match want { Want::Hello => Want::Hello, Want::Status => Want::Status, Want::Rows => Want::Rows, Want::Look => Want::Look, Want::Log => Want::Log, Want::Economy => Want::Economy, Want::Job => Want::Job, Want::Start => Want::Start, Want::Done(s) => Want::Done(s.clone()) }, r)); false }
        Err(std::sync::mpsc::TryRecvError::Empty) => true,
        Err(_) => false,
    });
    for (want, r) in got {
        ed.awake = Instant::now();
        let l = &mut ed.live;
        match (want, r) {
            (Want::Hello, Ok(v)) if v["protocol"] == forge_live::PROTOCOL => { l.problem.clear(); l.hello = v; if l.table.is_empty() { l.table = l.hello["tables"][0]["id"].as_str().unwrap_or("").into() } }
            (Want::Hello, Ok(_)) => { l.close(); l.problem = tf!("сервер говорит не на {}", forge_live::PROTOCOL) }
            (Want::Hello, Err(e)) => { l.close(); l.problem = e }
            (Want::Status, Ok(v)) => { l.problem.clear(); l.hello["status"] = v }
            (Want::Status, Err(e)) => l.problem = e,
            (Want::Rows, Ok(v)) => l.rows = v,
            (Want::Look, Ok(v)) => l.map.look = v,
            (Want::Log, Ok(v)) => for x in v.as_array().into_iter().flatten() {
                l.seen = l.seen.max(x["n"].as_u64().unwrap_or(0));
                l.log.push((x["at"].as_str().unwrap_or("").into(), x["text"].as_str().unwrap_or("").into()));
                if l.log.len() > 3000 { l.log.drain(..500); }
            },
            (Want::Economy, Ok(v)) => l.economy = v,
            (Want::Start, Ok(v)) => { l.job = v.as_str().unwrap_or("").into(); l.progress = json!({ "state": "run", "done": 0.0 }); l.again("job") }
            (Want::Job, Ok(mut v)) => {
                match v["state"].as_str() {
                    Some("run") => {}
                    Some("done") => { l.job.clear(); if let Value::Array(a) = v["variants"].take() { l.result = a } }
                    s => { let t = v["error"].as_str().unwrap_or(tl("остановлено")).to_string(); l.job.clear(); if s == Some("fail") { ed.fail(tf!("Симуляция: {t}")) } }
                }
                ed.live.progress = v;
            }
            (Want::Done(what), Ok(v)) => { l.next.clear(); l.sure.clear(); ed.say(v.as_str().map_or(what.clone(), |t| format!("{what}: {t}"))); ed.live.send(Want::Hello, json!({ "op": "hello" })) }
            (Want::Done(what), Err(e)) => { l.again("rows"); ed.fail(format!("{what}: {e}")) }
            (Want::Start, Err(e)) => ed.fail(tf!("Симуляция: {e}")),
            (Want::Job, Err(e)) => { l.job.clear(); ed.fail(tf!("Симуляция: {e}")) }
            (_, Err(e)) => l.problem = e,
        }
    }
    if !ed.live.job.is_empty() && ed.live.due("job", 0.5) { let q = json!({ "op": "job", "id": ed.live.job }); ed.live.send(Want::Job, q) }
}

/// Верхняя строка обоих окон: какой сервер, есть ли связь. Ложь: связи нет, показывать нечего.
pub fn bar(ui: &mut Ui, ed: &mut Ed) -> bool {
    if !ed.live.wait.is_empty() || ed.live.ready() { ui.ctx().request_repaint_after(Duration::from_millis(if ed.live.wait.is_empty() { 500 } else { 50 })) }
    let all = servers(ed);
    ed.live.server = ed.live.server.min(all.len().saturating_sub(1));
    let k = colors(ui);
    ui.horizontal_wrapped(|ui| {
        let mut n = ed.live.server;
        if !all.is_empty() {
            ComboBox::from_id_salt(tl("сервер")).width(210.0).selected_text(say(&all[n].name)).show_ui(ui, |ui| for (i, s) in all.iter().enumerate() { ui.selectable_value(&mut n, i, say(&s.name)).on_hover_text(say(format!("{}\n{}", s.url, s.about))); });
            if n != ed.live.server { ed.live.close(); ed.live.problem.clear(); ed.live.server = n }
            let s = &all[n];
            if ed.live.ready() {
                ui.colored_label(k.good, tl("● на связи"));
                if ui.button(tl("Отключиться")).clicked() { ed.live.close() }
            } else if ed.live.link.is_some() {
                ui.spinner();
                ui.weak(tl("подключаюсь"));
            } else {
                if ui.button(tl("🔌 Подключиться")).clicked() { let r = connect(ed, n); if let Err(e) = r { ed.live.problem = e } }
                if !s.run.is_empty() && !ed.run.running() && ui.button(tl("▶ Поднять сервер")).on_hover_text(tf!("Запуск «{}»", s.run)).clicked() { let r = s.run.clone(); crate::run::start(ed, &r) }
            }
            if !local(&s.url) { ui.colored_label(k.warn, tl("⚠ чужой компьютер: правки увидят игроки")); }
        }
        ui.menu_button(tl("➕ Сервер"), |ui| add(ui, ed));
        if !ed.live.problem.is_empty() { ui.colored_label(k.bad, format!("✖ {}", ed.live.problem)); }
    });
    ui.separator();
    // Свой сервер поднялся: подключаемся сами.
    if ed.live.link.is_none() && let Some(s) = all.get(ed.live.server) && !s.run.is_empty() && ed.run.profile.as_ref().is_some_and(|p| p.steps.iter().any(|s| s.env.values().any(|v| v.contains("${liveKey}")))) && ed.run.jobs.iter().any(|j| j.is_ready && j.end.is_none()) && ed.live.due("own", 3.0) {
        let n = ed.live.server;
        if let Err(e) = connect(ed, n) { ed.live.problem = e }
    }
    if ed.live.ready() { return true }
    ui.add_space(20.0);
    ui.vertical_centered(|ui| {
        ui.heading(say(if all.is_empty() { tl("Серверов пока нет") } else { tl("Связи с сервером нет") }));
        ui.label(tl("Редактор показывает и правит работающую игру: игроков, склады, цены, числа баланса, журнал."));
        ui.label(tl("Сервер впускает его по ключу FORGE_LIVE_KEY. Свои серверы описывают в настройках проекта, раздел live."));
    });
    false
}
fn add(ui: &mut Ui, ed: &mut Ed) {
    ui.set_width(330.0);
    ui.strong(tl("Свой сервер"));
    ui.add(TextEdit::singleline(&mut ed.live.new.name).hint_text(tl("Название")).desired_width(f32::INFINITY));
    ui.add(TextEdit::singleline(&mut ed.live.new.url).hint_text(tl("https://игра.example/forge")).desired_width(f32::INFINITY));
    ui.add(TextEdit::singleline(&mut ed.live.new_key).password(true).hint_text(tl("Ключ FORGE_LIVE_KEY")).desired_width(f32::INFINITY));
    ui.weak(tl("Ключ хранится в вашей папке .forge на этом компьютере, в проект не попадает."));
    ui.horizontal(|ui| {
        let full = !ed.live.new.name.trim().is_empty() && ed.live.new_key.trim().len() >= forge_live::MIN_KEY;
        if ui.add_enabled(full, Button::new(tl("Добавить"))).clicked() {
            let (s, key) = (ed.live.new.clone(), ed.live.new_key.trim().to_string());
            let r = Link::new(&s.url, &key).and_then(|_| {
                ed.live.saved.keys.insert(s.url.clone(), key);
                ed.live.saved.more.retain(|x| x.url != s.url);
                ed.live.saved.more.push(s);
                ed.live.save()
            });
            if ed.check(r).is_some() { ed.live.new = Server::default(); ed.live.new_key.clear(); ed.live.server = servers(ed).len() - 1; ui.close() }
        }
        let mine = ed.live.server.checked_sub(ed.ws.project.live.len()).filter(|i| *i < ed.live.saved.more.len());
        if let Some(i) = mine && ui.button(tl("Забыть выбранный")).clicked() {
            let s = ed.live.saved.more.remove(i);
            ed.live.saved.keys.remove(&s.url);
            ed.live.close();
            let r = ed.live.save();
            ed.check(r);
            ui.close();
        }
    });
}

pub fn panel(ui: &mut Ui, ed: &mut Ed) {
    if !bar(ui, ed) { return }
    if ed.live.due("status", 2.0) { ed.live.send(Want::Status, json!({ "op": "status" })) }
    egui::Panel::left(tl("сервер-меню")).resizable(true).default_size(190.0).show(ui, |ui| ScrollArea::vertical().auto_shrink(false).show(ui, |ui| menu(ui, ed)));
    egui::CentralPanel::default().show(ui, |ui| match ed.live.page {
        Page::State => state(ui, ed),
        Page::Table => table(ui, ed),
        Page::Actions => actions(ui, ed),
        Page::Knobs => knobs(ui, ed),
        Page::Log => log(ui, ed),
    });
}
fn menu(ui: &mut Ui, ed: &mut Ed) {
    let l = &mut ed.live;
    let mut item = |ui: &mut Ui, page: Page, title: &str| if ui.selectable_label(l.page == page, say(title)).clicked() { l.page = page };
    item(ui, Page::State, tl("📊 Состояние"));
    item(ui, Page::Knobs, tl("⚙ Числа баланса"));
    item(ui, Page::Actions, tl("⚡ Действия"));
    item(ui, Page::Log, tl("📜 Журнал"));
    if l.hello["economy"] == true && ui.button(tl("📈 Экономика")).clicked() { ed.open(Tab::Economy); return }
    let mut groups: Vec<String> = vec![];
    let tables = ed.live.hello["tables"].as_array().cloned().unwrap_or_default();
    for t in &tables { let g = t["group"].as_str().unwrap_or("").to_string(); if !groups.contains(&g) { groups.push(g) } }
    for g in groups {
        ui.add_space(6.0);
        ui.strong(say(&g));
        for t in tables.iter().filter(|t| t["group"] == g.as_str()) {
            let id = t["id"].as_str().unwrap_or("");
            if ui.selectable_label(ed.live.page == Page::Table && ed.live.table == id, say(t["title"].as_str().unwrap_or(id))).clicked() {
                (ed.live.page, ed.live.table, ed.live.rows, ed.live.cell) = (Page::Table, id.into(), Value::Null, None);
                ed.live.map = Default::default();
                ed.live.again("rows");
            }
        }
    }
}
/// По-английски дробь отделяет точка, в остальных языках словаря запятая.
pub fn point() -> &'static str { if forge_core::lang::now() == "en" { "." } else { "," } }
pub fn number(v: f64) -> String {
    let whole = v.abs() >= 1000.0 || v.fract().abs() < 1e-9;
    let s = if whole { format!("{:.0}", v.abs()) } else { format!("{:.2}", v.abs()) };
    let (a, b) = s.split_once('.').map_or((s.as_str(), ""), |x| x);
    let mut out = String::new();
    for (i, c) in a.chars().enumerate() { if i > 0 && (a.len() - i) % 3 == 0 { out.push('\u{a0}') } out.push(c) }
    format!("{}{out}{}{b}", if v < 0.0 && s.trim_matches(['0', '.']) != "" { "-" } else { "" }, if b.is_empty() { "" } else { point() })
}
pub fn show(v: &Value) -> String {
    match v { Value::String(s) => s.clone(), Value::Number(n) => number(n.as_f64().unwrap_or(0.0)), Value::Bool(b) => if *b { tl("да").into() } else { tl("нет").into() }, Value::Null => String::new(), v => v.to_string() }
}

fn state(ui: &mut Ui, ed: &mut Ed) {
    ui.heading(say(format!("{} {}", show(&ed.live.hello["name"]), show(&ed.live.hello["version"]))));
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| egui::Grid::new(tl("состояние")).num_columns(2).spacing([24.0, 8.0]).show(ui, |ui| for (k, v) in ed.live.hello["status"].as_object().into_iter().flatten() {
        ui.weak(say(k));
        ui.add(egui::Label::new(RichText::new(say(show(v))).strong()).wrap());
        ui.end_row();
    }));
}

fn table(ui: &mut Ui, ed: &mut Ed) {
    let Some(t) = ed.live.hello["tables"].as_array().into_iter().flatten().find(|t| t["id"] == ed.live.table.as_str()).cloned() else { return };
    ui.horizontal(|ui| {
        ui.strong(say(show(&t["title"])));
        if ui.add(TextEdit::singleline(&mut ed.live.filter).hint_text(tl("🔍 найти")).desired_width(200.0)).changed() { ed.live.again("rows") }
        let (n, all) = (ed.live.rows["rows"].as_array().map_or(0, Vec::len), ed.live.rows["total"].as_u64().unwrap_or(0));
        ui.weak(say(if all as usize > n { tf!("показано {n} из {all}") } else { format!("{all}") }));
        ui.weak(tl("Двойной щелчок по ячейке с ✏ правит её на сервере."));
    });
    // Пока человек пишет в ячейке, таблица под ним не должна прыгать.
    if ed.live.cell.is_none() && ed.live.due("rows", 1.5) { let q = json!({ "op": "rows", "table": ed.live.table, "filter": ed.live.filter, "limit": 5000 }); ed.live.send(Want::Rows, q) }
    if t["map"].is_object() {
        ui.horizontal(|ui| { ui.selectable_value(&mut ed.live.map.list, false, tl("🗺 Карта")); ui.selectable_value(&mut ed.live.map.list, true, tl("☰ Таблица")); });
        if !ed.live.map.list { crate::live_map::panel(ui, ed, &t); return }
    }
    let cols = t["columns"].as_array().cloned().unwrap_or_default();
    let rows = ed.live.rows["rows"].as_array().cloned().unwrap_or_default();
    let mut send = None;
    ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
        let mut b = TableBuilder::new(ui).id_salt(&ed.live.table).striped(true).resizable(true).column(Column::initial(70.0).clip(true));
        for c in &cols { b = b.column(Column::initial(if c["type"] == "text" { 160.0 } else { 100.0 }).at_least(40.0).clip(true)) }
        b.header(24.0, |mut h| {
            h.col(|ui| { ui.strong("id"); });
            for c in &cols { h.col(|ui| { let r = ui.add(egui::Label::new(RichText::new(say(format!("{}{}", show(&c["title"]), if c["edit"] == true { " ✏" } else { "" }))).strong()).truncate()); if let Some(t) = c["help"].as_str() { r.on_hover_text(say(t)); } }); }
        }).body(|b| b.rows(24.0, rows.len(), |mut row| {
            let x = &rows[row.index()];
            let id = show_id(&x["id"]);
            row.col(|ui| { ui.add(egui::Label::new(RichText::new(say(&id)).monospace().weak()).truncate()); });
            for c in &cols {
                let key = c["key"].as_str().unwrap_or("");
                row.col(|ui| {
                    if let Some((i, k, text)) = &mut ed.live.cell && *i == id && k == key {
                        let r = ui.add(TextEdit::singleline(text).desired_width(f32::INFINITY));
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) { ed.live.cell = None; return }
                        if r.lost_focus() {
                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                let v = if c["type"] == "text" { json!(text) } else { text.replace(',', ".").replace([' ', '\u{a0}'], "").parse::<f64>().map_or(Value::Null, |n| if n.fract() == 0.0 { json!(n as i64) } else { json!(n) }) };
                                send = Some((id.clone(), key.to_string(), v));
                            }
                            ed.live.cell = None;
                        } else { r.request_focus() }
                        return;
                    }
                    let r = ui.add(egui::Label::new(show(&x[key])).truncate().sense(Sense::click()));
                    if c["edit"] == true && r.double_clicked() { ed.live.cell = Some((id.clone(), key.into(), x[key].as_str().map_or_else(|| x[key].to_string(), Into::into))) }
                });
            }
        }));
    });
    if let Some((id, key, value)) = send { let q = json!({ "op": "set", "table": ed.live.table, "id": id, "key": key, "value": value }); ed.live.send(Want::Done(tl("Записано").into()), q) }
}
fn show_id(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), Into::into)
}

fn actions(ui: &mut Ui, ed: &mut Ed) {
    let list = ed.live.hello["actions"].as_array().cloned().unwrap_or_default();
    let names = ed.names();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for a in list {
        let id = a["id"].as_str().unwrap_or("").to_string();
        let danger = a["danger"] == true;
        egui::CollapsingHeader::new(RichText::new(say(format!("{}{}", if danger { "⚠ " } else { "" }, show(&a["title"])))).strong()).id_salt(&id).default_open(!danger).show(ui, |ui| {
            ui.weak(say(show(&a["about"])));
            let fields: Vec<Field> = a["fields"].as_array().into_iter().flatten().filter_map(|f| { let mut f = f.clone(); f.as_object_mut()?.shift_remove("edit"); if f["ref"].is_string() { f["type"] = json!("ref") } serde_json::from_value(f).ok() }).collect();
            if !ed.live.args[&id].is_object() { ed.live.args[&id] = Value::Object(fields.iter().map(|f| (f.key.clone(), f.blank())).collect()) }
            let mut form = Form::new("", &names);
            ui.push_id(&id, |ui| for f in &fields { form.row(ui, &format!("/{}", f.key), f, Some(&ed.live.args[&id][&f.key])) });
            for op in form.ops { if let forge_core::Op::Set { path, value, .. } = op { ed.live.args[&id][path.trim_start_matches('/')] = value } }
            let full = fields.iter().all(|f| { let v = &ed.live.args[&id][&f.key]; !v.is_null() && v != "" });
            ui.horizontal(|ui| {
                let sure = ed.live.sure == id;
                if ui.add_enabled(full, Button::new(say(if sure { tl("Точно выполнить") } else { tl("Выполнить") }))).clicked() {
                    if danger && !sure { ed.live.sure = id.clone() } else { let q = json!({ "op": "act", "action": id, "args": ed.live.args[&id] }); ed.live.send(Want::Done(show(&a["title"])), q) }
                }
                if sure && ui.button(tl("Не надо")).clicked() { ed.live.sure.clear() }
            });
        });
        ui.add_space(4.0);
    });
}

fn knobs(ui: &mut Ui, ed: &mut Ed) {
    ui.label(tl("Сервер принимает число сразу, без перезапуска. Что изменится в экономике, сначала можно посчитать в окне «Экономика»."));
    let list = ed.live.hello["knobs"].as_array().cloned().unwrap_or_default();
    if list.is_empty() { ui.weak(tl("Игра пока не объявила ни одного числа.")); }
    let mut send = None;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| egui::Grid::new(tl("числа")).num_columns(3).spacing([16.0, 6.0]).striped(true).show(ui, |ui| for k in &list {
        let key = k["key"].as_str().unwrap_or("");
        let f = |n: &str| k[n].as_f64().unwrap_or(0.0);
        ui.monospace(say(key));
        let id = ui.id().with(key);
        let mut v = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(f("value"));
        ui.spacing_mut().slider_width = 220.0;
        let r = ui.add(Slider::new(&mut v, f("min")..=f("max")).max_decimals(3).trailing_fill(true));
        if r.changed() { ui.data_mut(|d| d.insert_temp(id, v)); }
        // Посылаем, когда отпустили: сотня правок за одно движение серверу не нужна.
        if r.drag_stopped() || r.lost_focus() || r.changed() && !r.dragged() && !r.has_focus() { ui.data_mut(|d| d.remove::<f64>(id)); if (v - f("value")).abs() > (f("max") - f("min")).abs() * 1e-5 { send = Some((key.to_string(), v)) } }
        if (f("value") - f("default")).abs() > 1e-9 { if ui.button(tf!("вернуть {}", number(f("default")))).clicked() { send = Some((key.to_string(), f("default"))) } } else { ui.weak(tl("обычное")); }
        ui.end_row();
    }));
    if let Some((key, v)) = send {
        for k in ed.live.hello["knobs"].as_array_mut().into_iter().flatten() { if k["key"] == key.as_str() { k["value"] = json!(v) } }
        ed.live.send(Want::Done(format!("{key} = {}", number(v))), json!({ "op": "tune", "key": key, "value": v }));
    }
}

fn log(ui: &mut Ui, ed: &mut Ed) {
    if ed.live.due("log", 1.0) { let q = json!({ "op": "log", "since": ed.live.seen }); ed.live.send(Want::Log, q) }
    ui.add(TextEdit::singleline(&mut ed.live.filter).hint_text(tl("🔍 строки с этими буквами")).desired_width(260.0));
    let find = ed.live.filter.to_lowercase();
    let lines: Vec<&(String, String)> = ed.live.log.iter().filter(|l| find.is_empty() || l.1.to_lowercase().contains(&find)).collect();
    if lines.is_empty() { ui.weak(tl("Записей пока нет. Правки из редактора тоже попадают сюда.")); }
    ScrollArea::both().auto_shrink(false).stick_to_bottom(true).show_rows(ui, 17.0, lines.len(), |ui, r| for l in &lines[r] { ui.horizontal(|ui| { ui.weak(say(&l.0)); ui.monospace(say(l.1.replace('\n', " "))) }); });
}

/// Для нейросети: тот же протокол через открытое соединение. На чужом сервере она только смотрит и считает.
pub fn tool(ed: &mut Ed, a: &Value) -> Result<Value, String> {
    if let Some(n) = a["connect"].as_str() {
        let i = servers(ed).iter().position(|s| s.name == n).ok_or(tl("такого сервера нет в списке"))?;
        connect(ed, i)?;
        ed.open(Tab::Server);
    }
    if let Some(p) = a["show"].as_str() {
        match p {
            "economy" | "trial" => { ed.economy.trial = p == "trial"; ed.open(Tab::Economy) }
            _ => {
                ed.live.page = match p { "state" => Page::State, "actions" => Page::Actions, "knobs" => Page::Knobs, "log" => Page::Log, t => { (ed.live.table, ed.live.rows) = (t.into(), Value::Null); ed.live.again("rows"); Page::Table } };
                ed.open(Tab::Server);
            }
        }
    }
    let q = &a["ask"];
    let Some(op) = q["op"].as_str() else {
        return Ok(json!({ "servers": servers(ed).iter().map(|s| json!({ "name": s.name, "url": s.url, "about": s.about, "run": s.run })).collect::<Vec<_>>(), "connected": ed.live.link.as_ref().map(|l| l.url()), "problem": ed.live.problem }));
    };
    let link = ed.live.link.clone().ok_or(tl("редактор не подключён: назовите сервер в connect"))?;
    if !local(link.url()) && !matches!(op, "hello" | "status" | "rows" | "look" | "log" | "economy" | "simulate" | "job" | "cancel") { return Err(tl("это чужой сервер с живыми игроками: правит его человек в окне «Сервер»").into()) }
    let mut v = link.ask(q)?;
    // Опыт нейросети человек видит в том же окне, что и свой.
    if op == "simulate" && let Some(id) = v.as_str() { (ed.live.job, ed.live.progress) = (id.into(), json!({ "state": "run", "done": 0.0 })); ed.economy.swept = None; ed.economy.asked = sweep(&q["variants"]) }
    if a["full"] != true { short(&mut v); for x in v.get_mut("variants").and_then(Value::as_array_mut).into_iter().flatten() { short(x) } }
    Ok(v)
}
/// Одно и то же число с разными значениями: по таким вариантам рисуется зависимость.
fn sweep(variants: &Value) -> Option<(String, Vec<(usize, f64)>)> {
    let one: Vec<(usize, &String, f64)> = variants.as_array()?.iter().enumerate().filter_map(|(i, v)| { let k = v["knobs"].as_object().filter(|k| k.len() == 1)?; let (n, x) = k.iter().next()?; Some((i, n, x.as_f64()?)) }).collect();
    (one.len() > 1 && one.iter().all(|x| x.1 == one[0].1)).then(|| (one[0].1.clone(), one.iter().map(|x| (x.0, x.2)).collect()))
}
/// Сотни точек истории нейросети ни к чему: хватит начала, середины и конца.
fn short(v: &mut Value) {
    let Some(lines) = v["history"]["lines"].as_array() else { return };
    v["history"] = lines.iter().map(|l| { let x = l["values"].as_array().cloned().unwrap_or_default(); json!({ "id": l["id"], "title": l["title"], "group": l["group"], "start": x.first(), "middle": x.get(x.len() / 2), "end": x.last() }) }).collect();
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_read_like_numbers() {
        for (v, t) in [(0.0, "0"), (1234567.0, "1\u{a0}234\u{a0}567"), (-1500.4, "-1\u{a0}500"), (0.05, "0,05"), (-0.001, "0,00"), (100.0, "100")] { assert_eq!(number(v), t) }
    }
}
