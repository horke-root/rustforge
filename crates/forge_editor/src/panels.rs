//! Панели: состав сцены, свойства, файлы, консоль, проблемы, поиск, производительность, Git, настройки, справка.
use forge_core::{lang::{say, tl}, tf};
use crate::fields::{Form, pick};
use crate::state::{Ed, Pick, Tab};
use crate::theme::colors;
use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::{Entity, Name, World};
use bevy_egui::egui::{self, Align, CollapsingHeader, Key, Layout, RichText, ScrollArea, Sense, TextEdit, Ui, vec2};
use forge_core::{Field, Op, Type, git, scene};
use forge_runtime::{Game, Level, Mode, Parts, Registry, host, level, log, script};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

fn filter(ui: &mut Ui, ed: &mut Ed, key: &'static str, hint: &str) -> String {
    let s = ed.filters.entry(key).or_default();
    ui.horizontal(|ui| {
        let w = ui.available_width();
        ui.add(TextEdit::singleline(s).hint_text(say(format!("🔍 {hint}"))).desired_width(w - 26.0));
        if !s.is_empty() && ui.small_button("✖").clicked() { s.clear() }
    });
    s.clone()
}

// --- Состав сцены ---

/// Готовые наборы для меню «Создать».
pub fn templates() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        (tl("Пустая сущность"), "", json!({ "transform": {} })),
        (tl("Куб"), "3D", json!({ "transform": {}, "mesh": { "shape": "box" }, "material": {}, "collider": {} })),
        (tl("Шар"), "3D", json!({ "transform": {}, "mesh": { "shape": "sphere" }, "material": {}, "collider": {} })),
        (tl("Пол"), "3D", json!({ "transform": {}, "mesh": { "shape": "box", "size": [40, 1, 40] }, "material": { "color": "#5A6068" }, "collider": {} })),
        (tl("Падающий ящик"), "3D", json!({ "transform": { "position": [0, 4, 0] }, "mesh": { "shape": "box" }, "material": { "color": "#B98A4E" }, "collider": {}, "body": {} })),
        (tl("Персонаж"), "3D", json!({ "transform": { "position": [0, 1, 0] }, "mesh": { "shape": "capsule", "size": [0.8, 1.8, 0.8] }, "material": {}, "collider": { "shape": "capsule", "size": [0.8, 1.8, 0.8] }, "character": {} })),
        (tl("Ландшафт"), "3D", json!({ "transform": {}, "terrain": {} })),
        (tl("Поле камней"), "3D", json!({ "transform": {}, "scatter": {} })),
        (tl("Спрайт"), "2D", json!({ "transform": {}, "sprite": {} })),
        (tl("Плоская земля"), "2D", json!({ "transform": {}, "sprite": { "size": [10, 1, 0], "color": "#4E9F50" }, "collider2d": {} })),
        (tl("Плоский ящик"), "2D", json!({ "transform": { "position": [0, 4, 0] }, "sprite": {}, "collider2d": {}, "body2d": {} })),
        (tl("Солнце"), tl("Свет"), json!({ "transform": { "position": [0, 10, 0], "rotation": [-50, 30, 0] }, "light": { "kind": "sun" } })),
        (tl("Лампа"), tl("Свет"), json!({ "transform": { "position": [0, 3, 0] }, "light": { "kind": "point" } })),
        (tl("Прожектор"), tl("Свет"), json!({ "transform": { "position": [0, 5, 0], "rotation": [-90, 0, 0] }, "light": { "kind": "spot" } })),
        (tl("Небо и воздух"), tl("Свет"), json!({ "environment": { "sky": "air" } })),
        (tl("Камера"), tl("Камеры"), json!({ "transform": { "position": [0, 3, 10], "rotation": [-12, 0, 0] }, "camera": {} })),
        (tl("Плоская камера"), tl("Камеры"), json!({ "transform": {}, "camera": { "kind": "2d" } })),
        (tl("Частицы"), tl("Эффекты"), json!({ "transform": {}, "particles": {} })),
        (tl("Звук"), tl("Эффекты"), json!({ "transform": {}, "audio": {} })),
        (tl("Панель"), tl("Интерфейс"), json!({ "ui": { "kind": "panel", "background": "#101418D0", "text": tl("Панель") } })),
        (tl("Надпись"), tl("Интерфейс"), json!({ "ui": { "kind": "text", "text": tl("Надпись") } })),
        (tl("Кнопка"), tl("Интерфейс"), json!({ "ui": { "kind": "button", "background": "#3A6FC4", "text": tl("Кнопка"), "event": "press" } })),
        (tl("Полоска"), tl("Интерфейс"), json!({ "ui": { "kind": "bar", "size": [200, 14, 0], "background": "#00000080", "color": "#5FD068" } })),
        (tl("Карта проходимости"), tl("ИИ"), json!({ "transform": {}, "navmap": {} })),
        (tl("Идущий по карте"), tl("ИИ"), json!({ "transform": { "position": [0, 1, 0] }, "mesh": { "shape": "capsule" }, "material": {}, "agent": {} })),
        (tl("Агент с моделью ИИ"), tl("ИИ"), json!({ "transform": {}, "mind": {}, "script": {} })),
    ]
}
pub fn create_menu(ui: &mut Ui, ed: &mut Ed, parent: &str) {
    let mut groups: Vec<&str> = vec![];
    for (name, g, v) in templates() {
        if g.is_empty() {
            if ui.button(say(name)).clicked() { ed.add_entity(name, parent, v); ui.close() }
        } else if !groups.contains(&g) {
            groups.push(g);
            ui.menu_button(say(g), |ui| for (n, _, v) in templates().into_iter().filter(|t| t.1 == g) {
                if ui.button(say(n)).clicked() { ed.add_entity(n, parent, v); ui.close() }
            });
        }
    }
}

pub fn hierarchy(ui: &mut Ui, w: &mut World, ed: &mut Ed) {
    ui.horizontal(|ui| {
        ui.menu_button(tl("➕ Создать"), |ui| create_menu(ui, ed, ""));
        let scenes: Vec<String> = ed.ws.files.iter().filter(|f| f.ends_with(".scene.json") || f.ends_with(".prefab.json")).cloned().collect();
        let now = ed.scene.rsplit('/').next().unwrap_or("").to_string();
        if let Some(f) = pick(ui, tl("сцены"), if now.is_empty() { tl("открыть сцену") } else { &now }, ui.available_width(), |q| scenes.iter().filter(|s| q.is_empty() || q.score(s) > 0).map(|s| (s.clone(), s.rsplit('/').next().unwrap().into(), s.clone())).collect()) { ed.open_scene(&f) }
    });
    let find = filter(ui, ed, "tree", tl("имя, компонент"));
    let play = w.resource::<Mode>().play;
    let all = std::mem::take(&mut ed.shown);
    let mut kids: HashMap<Option<&str>, Vec<&scene::Entity>> = HashMap::new();
    for e in &all { kids.entry(e.parent.as_deref()).or_default().push(e) }
    kids.values_mut().for_each(|v| v.sort_by_key(|e| e.index));
    let mut act = Act::default();
    ScrollArea::both().auto_shrink(false).show(ui, |ui| {
        if ed.preview.is_some() { ui.weak(tl("Показана запись, а не сцена")); }
        if find.is_empty() {
            for e in kids.get(&None).into_iter().flatten() { branch(ui, ed, e, &kids, &mut act, 0) }
        } else {
            let q = forge_core::Query::new(&find);
            for e in all.iter().filter(|e| q.score(&format!("{} {} {}", e.name, e.id, e.components.keys().cloned().collect::<Vec<_>>().join(" "))) > 0) { node(ui, ed, e, &mut act); }
        }
        if play {
            let mut st = w.query_filtered::<(Entity, &Name), (bevy::prelude::With<Parts>, bevy::prelude::Without<forge_runtime::SceneId>, bevy::prelude::Without<level::Keep>)>();
            let live: Vec<(Entity, String)> = st.iter(w).map(|(e, n)| (e, n.to_string())).take(500).collect();
            if !live.is_empty() {
                CollapsingHeader::new(tf!("Созданы игрой ({})", live.len())).show(ui, |ui| for (e, n) in live {
                    if ui.selectable_label(ed.pick == Pick::Live(e), say(n)).clicked() { ed.pick = Pick::Live(e) }
                });
            }
        }
        // Пустое место снизу: снять выбор или вынести в корень.
        let r = ui.allocate_response(ui.available_size().max(vec2(0.0, 40.0)), Sense::click());
        if r.clicked() { ed.pick = Pick::None }
        if let Some(d) = r.dnd_release_payload::<Moved>() { act.parent = Some((d.0.clone(), String::new())) }
        if let Some(f) = r.dnd_release_payload::<String>() { crate::view::drop_file(ed, &f, bevy::math::Vec3::ZERO) }
        r.context_menu(|ui| create_menu(ui, ed, ""));
    });
    drop(kids);
    ed.shown = all;
    act.run(w, ed);
}
struct Moved(String);
#[derive(Default)]
struct Act {
    parent: Option<(String, String)>,
    on: Option<(usize, bool)>,
    prefab: Option<String>,
    open: Option<String>,
    child: bool,
    copy: bool,
    delete: bool,
    focus: bool,
}
impl Act {
    fn run(self, w: &mut World, ed: &mut Ed) {
        let file = ed.scene.clone();
        if let Some((id, p)) = self.parent { let r = scene::reparent(&mut ed.ws, &file, &id, &p); ed.check(r); }
        if let Some((i, on)) = self.on { ed.edit(tl("Включить или выключить"), vec![Op::set(&file, &format!("/entities/{i}/on"), json!(on))]); }
        if self.copy { ed.copy_picked() }
        if self.delete { ed.delete_picked() }
        if self.child { let p = ed.chosen().first().cloned().unwrap_or_default(); ed.add_entity(tl("Вложенная"), &p, json!({ "transform": {} })) }
        if self.focus { crate::view::focus(w, ed) }
        if let Some(f) = self.open { ed.open_scene(&f) }
        if let Some(id) = self.prefab { make_prefab(ed, &id) }
    }
}
/// Сохраняет сущность с вложенными отдельным файлом и ставит на её место ссылку.
fn make_prefab(ed: &mut Ed, id: &str) {
    let file = ed.scene.clone();
    let Some(list) = ed.ws.doc(&file).ok().and_then(|d| d.get("/entities")).and_then(|v| v.as_array().cloned()) else { return };
    let mut kin: HashSet<String> = [id.to_string()].into();
    loop {
        let n = kin.len();
        for e in &list { if kin.contains(scene::text(e, "parent")) { kin.insert(scene::text(e, "id").into()); } }
        if kin.len() == n { break }
    }
    let mut part: Vec<Value> = list.iter().filter(|e| kin.contains(scene::text(e, "id"))).cloned().collect();
    part.sort_by_key(|e| scene::text(e, "id") != id);
    let place = part[0]["components"]["transform"].clone();
    if let Some(m) = part[0].as_object_mut() { m.remove("parent"); if let Some(c) = m.get_mut("components").and_then(Value::as_object_mut) { c.remove("transform"); } }
    let dir = file.rsplit_once('/').map_or(String::new(), |d| format!("{}/", d.0));
    let to = (1..).map(|n| format!("{dir}{id}{}.prefab.json", if n > 1 { format!("-{n}") } else { String::new() })).find(|f| !ed.ws.files.contains(f)).unwrap();
    let text = forge_core::doc::write(&json!({ "format": scene::FORMAT, "entities": part }), "", false) + "\n";
    let mut ops = vec![Op::Text { file: to.clone(), text }];
    for (i, e) in list.iter().enumerate().rev() {
        let me = scene::text(e, "id");
        if me == id { ops.push(Op::set(&file, &format!("/entities/{i}"), json!({ "id": id, "name": e["name"], "parent": e.get("parent").cloned().unwrap_or(json!("")), "prefab": to, "components": { "transform": place } }))) } else if kin.contains(me) { ops.push(Op::remove(&file, &format!("/entities/{i}"))) }
    }
    if ed.edit(tl("Сделать заготовку"), ops) { let r = ed.ws.save(&to); ed.check(r); ed.say(tf!("Заготовка: {to}")) }
}

fn node(ui: &mut Ui, ed: &mut Ed, e: &scene::Entity, act: &mut Act) -> egui::Response {
    let inner = e.index.is_none();
    let mut t = RichText::new(say(format!("{} {}", icon(&e.components), e.name)));
    if !e.on { t = t.weak().strikethrough() } else if inner { t = t.weak() }
    let r = ui.selectable_label(ed.chosen().contains(&e.id), t).interact(Sense::click_and_drag());
    if r.clicked() {
        let more = ui.input(|i| i.modifiers.ctrl || i.modifiers.shift);
        let mut l = if more { ed.chosen() } else { vec![] };
        if l.contains(&e.id) { l.retain(|x| *x != e.id) } else { l.push(e.id.clone()) }
        ed.pick = Pick::Entities(l);
    }
    if r.double_clicked() { act.focus = true }
    if !inner { r.dnd_set_drag_payload(Moved(e.id.clone())) }
    if let Some(d) = r.dnd_release_payload::<Moved>() && d.0 != e.id && !inner { act.parent = Some((d.0.clone(), e.id.clone())) }
    if r.dnd_hover_payload::<Moved>().is_some() { ui.painter().rect_stroke(r.rect, 3.0, egui::Stroke::new(1.5, colors(ui).accent), egui::StrokeKind::Inside); }
    r.context_menu(|ui| {
        if !ed.chosen().contains(&e.id) { ed.pick = Pick::Entities(vec![e.id.clone()]) }
        if ui.button(tl("Показать  F")).clicked() { act.focus = true; ui.close() }
        if let Some(i) = e.index {
            if ui.button(tl("Вложить новую")).clicked() { act.child = true; ui.close() }
            if ui.button(tl("Копия  Ctrl+D")).clicked() { act.copy = true; ui.close() }
            if ui.button(say(if e.on { tl("Выключить") } else { tl("Включить") })).clicked() { act.on = Some((i, !e.on)); ui.close() }
            if ui.button(tl("Сделать заготовкой")).clicked() { act.prefab = Some(e.id.clone()); ui.close() }
            if e.parent.is_some() && ui.button(tl("Вынести в корень")).clicked() { act.parent = Some((e.id.clone(), String::new())); ui.close() }
            if ui.button(tl("Удалить  Delete")).clicked() { act.delete = true; ui.close() }
        } else {
            ui.weak(tl("Часть заготовки"));
        }
        let scene = ed.scene.clone();
        let prefab = e.index.and_then(|i| ed.ws.doc(&scene).ok()?.get(&format!("/entities/{i}/prefab"))?.as_str().map(String::from)).filter(|s| !s.is_empty());
        if let Some(f) = prefab && ui.button(tl("Открыть заготовку")).clicked() { act.open = Some(f); ui.close() }
    });
    r
}
fn icon(c: &serde_json::Map<String, Value>) -> &'static str {
    for (k, i) in [("camera", "🎥"), ("light", "💡"), ("environment", "☁"), ("terrain", "🗻"), ("particles", "✨"), ("audio", "🔊"), ("ui", "📺"), ("character", "🚶"), ("agent", "🚶"), ("mind", "💬"), ("model", "📦"), ("sprite", "🖼"), ("mesh", "⬛"), ("script", "📜")] {
        if c.contains_key(k) { return i }
    }
    "▫"
}
fn branch(ui: &mut Ui, ed: &mut Ed, e: &scene::Entity, kids: &HashMap<Option<&str>, Vec<&scene::Entity>>, act: &mut Act, depth: usize) {
    let Some(inside) = kids.get(&Some(e.id.as_str())).filter(|_| depth < 40) else {
        ui.horizontal(|ui| { ui.add_space(18.0); node(ui, ed, e, act) });
        return;
    };
    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), egui::Id::new((tl("ветка"), &e.id)), e.index.is_some() && inside.len() < 12).show_header(ui, |ui| node(ui, ed, e, act)).body(|ui| for k in inside { branch(ui, ed, k, kids, act, depth + 1) });
}

// --- Свойства ---

pub fn inspector(ui: &mut Ui, w: &mut World, ed: &mut Ed) {
    match ed.pick.clone() {
        Pick::None => { ui.weak(tl("Выберите предмет в сцене, запись в таблице или файл")); }
        Pick::Entities(ids) => entities(ui, w, ed, &ids),
        Pick::Live(e) => live(ui, w, ed, e),
        Pick::Record(t, id) => crate::data::record(ui, ed, &t, &id),
        Pick::File(f) => file(ui, ed, &f),
    }
}

fn entities(ui: &mut Ui, w: &mut World, ed: &mut Ed, ids: &[String]) {
    let scene_file = ed.scene.clone();
    let list: Vec<scene::Entity> = ids.iter().filter_map(|i| ed.shown.iter().find(|e| e.id == *i).cloned()).collect();
    let Some(first) = list.first().cloned() else { ui.weak(tl("Сущности больше нет")); return };
    let Some(index) = first.index else {
        ui.heading(say(&first.name));
        ui.label(tl("Это часть заготовки. Меняйте её в самой заготовке: правка появится во всех копиях."));
        let root = first.id.split('/').next().unwrap();
        let at = scene::index(&mut ed.ws, &scene_file, root).unwrap_or(0);
        if let Some(f) = ed.ws.doc(&scene_file).ok().and_then(|d| d.get(&format!("/entities/{at}/prefab"))).and_then(|v| v.as_str().map(String::from)) && ui.button(tf!("Открыть {f}")).clicked() { ed.open_scene(&f) }
        ui.separator();
        ScrollArea::vertical().show(ui, |ui| for (k, v) in &first.components { ui.strong(say(k)); ui.weak(say(v.to_string())); });
        return;
    };
    let base = format!("/entities/{index}");
    let own = ed.ws.doc(&scene_file).ok().and_then(|d| d.get(&base)).unwrap_or_default();
    let names = ed.names();
    let mut form = Form::new(&scene_file, &names);
    ui.horizontal(|ui| {
        let mut on = first.on;
        if ui.checkbox(&mut on, "").on_hover_text(tl("Включено")).changed() { form.ops.push(Op::set(&scene_file, &format!("{base}/on"), json!(on))) }
        let mut n = first.name.clone();
        if ui.add(TextEdit::singleline(&mut n).desired_width(ui.available_width())).changed() { form.ops.push(Op::set(&scene_file, &format!("{base}/name"), json!(n))) }
    });
    if list.len() > 1 { ui.label(tf!("Выбрано: {}. Правка меняет все.", list.len())); } else { ui.weak(say(&first.id)); }
    if let Some(f) = own["prefab"].as_str().filter(|f| !f.is_empty()) { ui.horizontal(|ui| { ui.label(tl("Заготовка")); if ui.link(say(f)).clicked() { form.go = Some(crate::fields::Go::File(f.into())) } }); }
    form.filter = filter(ui, ed, "props", tl("свойство"));
    let defs: Vec<(String, String, String, String, Vec<Field>)> = w.resource::<Registry>().list.iter().map(|c| (c.id.clone(), c.title.clone(), c.group.clone(), c.about.clone(), c.fields.clone())).collect();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        // Показываем только общие компоненты: правка должна подойти всем выбранным.
        for (id, title, _, about, fields) in defs.iter().filter(|d| list.iter().all(|e| e.components.contains_key(&d.0))) {
            let v = &first.components[id];
            let at = format!("{base}/components/{id}");
            let mut kill = false;
            let r = CollapsingHeader::new(RichText::new(say(title)).strong()).id_salt((tl("часть"), id)).default_open(true).show(ui, |ui| {
                let params = if id == "script" { params(w, ed, v["file"].as_str().unwrap_or("")) } else { shader_params(ed, v["shader"].as_str().unwrap_or("")) };
                if params.is_empty() { form.object(ui, &at, fields, v) } else {
                    let f: Vec<Field> = fields.iter().map(|f| if f.key == "params" { Field { kind: Type::Object, fields: params.clone(), ..f.clone() } } else { f.clone() }).collect();
                    form.object(ui, &at, &f, v);
                }
                if id == "script" { script_tools(ui, ed, v["file"].as_str().unwrap_or(""), &at, &mut form.ops) }
                if id == "material" || id == "sky" { shader_tools(ui, ed, v["shader"].as_str().unwrap_or(""), &at, &mut form.ops) }
            });
            r.header_response.on_hover_text(say(about)).context_menu(|ui| {
                if own["components"].get(id).is_some() && ui.button(tl("Убрать компонент")).clicked() { kill = true; ui.close() }
                if ui.button(tl("Копировать как JSON")).clicked() { ui.ctx().copy_text(json!({ id.clone(): v }).to_string()); ui.close() }
            });
            if kill { form.ops.push(Op::remove(&scene_file, &at)) }
            ui.separator();
        }
        for (k, _) in first.components.iter().filter(|(k, _)| !defs.iter().any(|d| d.0 == **k)) {
            ui.horizontal(|ui| { ui.colored_label(colors(ui).warn, tf!("⚠ {k}: модуль выключен или имя с ошибкой")); if ui.small_button(tl("убрать")).clicked() { form.ops.push(Op::remove(&scene_file, &format!("{base}/components/{k}"))) } });
        }
        if let Some(id) = pick(ui, tl("компонент"), tl("➕ Добавить компонент"), ui.available_width(), |q| {
            let mut l: Vec<_> = defs.iter().filter(|d| !first.components.contains_key(&d.0) && (q.is_empty() || q.score(&format!("{} {} {}", d.1, d.0, d.2)) > 0)).map(|d| (d.0.clone(), format!("{}  ·  {}", d.1, d.2), d.3.clone())).collect();
            l.sort_by(|a, b| a.1.split('·').nth(1).cmp(&b.1.split('·').nth(1)));
            l
        }) { form.ops.push(Op::set(&scene_file, &format!("{base}/components/{id}"), json!({}))) }
        if w.resource::<Mode>().play { ui.weak(tl("Правки во время игры сохраняются в сцену.")); }
    });
    let (ops, go) = (form.ops, form.go);
    // Те же правки остальным выбранным.
    let mut all = ops.clone();
    for e in list.iter().skip(1) {
        let Some(i) = e.index else { continue };
        let there = format!("/entities/{i}");
        for o in &ops {
            if let Op::Set { file, path, value } = o && !path.ends_with("/name") { all.push(Op::set(file, &path.replacen(&base, &there, 1), value.clone())) }
            if let Op::Remove { file, path } = o { all.push(Op::remove(file, &path.replacen(&base, &there, 1))) }
        }
    }
    // У части заготовки своего компонента может не быть: создаём его перед правкой поля.
    ed.edit(tl("Свойства"), all);
    if let Some(g) = go { ed.go(g) }
}
fn params(w: &mut World, ed: &mut Ed, f: &str) -> Vec<Field> {
    let Ok(t) = std::fs::metadata(ed.ws.root.join(f)).and_then(|m| m.modified()) else { return vec![] };
    if let Some((old, v)) = ed.params.get(f) && *old == t { return v.clone() }
    let root = ed.ws.root.clone();
    let v = script::with(w, |_, b| b.0.iter_mut().find(|b| b.ext().iter().any(|e| f.ends_with(&format!(".{e}")))).map(|b| b.params(&root, f)).unwrap_or_default()).unwrap_or_default();
    ed.params.insert(f.into(), (t, v.clone()));
    v
}
/// Настройки шейдера из блоков: поля с именами, а не p[0], p[1].
fn shader_params(ed: &mut Ed, f: &str) -> Vec<Field> {
    if !forge_runtime::visual_shader::is(f) { return vec![] }
    let Ok(g) = ed.ws.doc(f).map(|d| d.to_value()) else { return vec![] };
    forge_runtime::visual_shader::params(&g).into_iter().map(|(k, v)| Field::new(&k, if v.is_string() { Type::Color } else { Type::Float }).title(&k).by(v)).collect()
}
fn shader_tools(ui: &mut Ui, ed: &mut Ed, f: &str, at: &str, ops: &mut Vec<Op>) {
    if f.is_empty() { if ui.button(tl("Новый шейдер из блоков")).clicked() && let Some(n) = new_file(ed, "blocks") { ops.push(Op::set(&ed.scene, &format!("{at}/shader"), json!(n))) } }
    else if ui.button(tl("Открыть шейдер")).clicked() { ed.open_file(f, None) }
}
fn script_tools(ui: &mut Ui, ed: &mut Ed, f: &str, at: &str, ops: &mut Vec<Op>) {
    ui.horizontal(|ui| {
        if !f.is_empty() && ui.button(tl("Открыть код")).clicked() { ed.open_file(f, None) }
        if f.is_empty() {
            for (name, graph) in [(tl("Новый скрипт"), false), (tl("Новый граф"), true)] {
                if ui.button(say(name)).clicked() && let Some(n) = new_file(ed, if graph { "graph" } else { "script" }) { ops.push(Op::set(&ed.scene, &format!("{at}/file"), json!(n))) }
            }
        }
    });
}
/// Создаёт файл с заготовкой содержимого. Возвращает его имя.
pub fn new_file(ed: &mut Ed, kind: &str) -> Option<String> {
    let (ext, text) = match kind {
        "scene" => ("scene.json", forge_core::doc::write(&scene::blank(), "", false) + "\n"),
        "graph" => ("graph.json", "{\n  \"format\": \"forge.graph/1\",\n  \"nodes\": [\n    { \"id\": \"start\", \"kind\": \"start\", \"at\": [0, 0] },\n    { \"id\": \"print\", \"kind\": \"print\", \"at\": [220, 0] }\n  ],\n  \"links\": [\n    [\"start\", \"then\", \"print\", \"do\"]\n  ]\n}\n".into()),
        "cs" => ("cs", "using Forge;\n\npublic class Script : Behaviour\n{\n    public float Speed = 3;\n\n    public override void Update(float dt)\n    {\n        Entity.Turn(new(0, Speed * dt * 20, 0));\n    }\n}\n".into()),
        "blocks" => ("shader.json", include_str!("../templates/new.shader.json").into()),
        "shader" => ("wesl", include_str!("../templates/shader.wesl").into()),
        _ => ("py", tl("class New(Script):\n    speed = 3\n\n    def start(self):\n        print(\"привет,\", self.name)\n\n    def update(self, dt):\n        self.turn(vec(0, self.speed * dt * 20, 0))\n").into()),
    };
    let dir = ed.scene.rsplit_once('/').map_or(String::new(), |d| format!("{}/", d.0));
    let name = (1..).map(|n| format!("{dir}{}{}.{ext}", if kind == "scene" { "scene" } else { "new" }, if n > 1 { n.to_string() } else { String::new() })).find(|f| !ed.ws.files.contains(f))?;
    if !ed.edit(&tf!("Создать {name}"), vec![Op::Text { file: name.clone(), text }]) { return None }
    let r = ed.ws.save(&name);
    ed.check(r)?;
    ed.open_file(&name, None);
    Some(name)
}

fn live(ui: &mut Ui, w: &mut World, ed: &mut Ed, e: Entity) {
    let Some(p) = w.get::<Parts>(e).cloned() else { ui.weak(tl("Сущности больше нет")); return };
    ui.heading(say(w.get::<Name>(e).map_or("", |n| n.as_str())));
    ui.weak(tl("Создана игрой. Правки действуют до остановки."));
    let defs = w.resource::<Registry>().list.clone();
    let names = ed.names();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for d in defs.iter().filter(|d| p.0.contains_key(&d.id)) {
        let mut v = p.0[&d.id].clone();
        if d.id == "transform" && let Some(t) = w.get::<bevy::prelude::Transform>(e) { v = level::place(t) }
        CollapsingHeader::new(say(&d.title)).default_open(true).show(ui, |ui| {
            let mut form = Form::new("", &names);
            form.object(ui, "", &d.fields, &v);
            if let Some(Op::Set { path, value, .. }) = form.ops.pop() && let Some(k) = path.split('/').nth(1) && path.matches('/').count() == 1 { v[k] = value; let _ = level::put(w, e, &d.id, v.clone()); }
        });
    });
}

fn file(ui: &mut Ui, ed: &mut Ed, f: &str) {
    ui.heading(say(f.rsplit('/').next().unwrap()));
    ui.weak(say(f));
    if let Ok(m) = std::fs::metadata(ed.ws.root.join(f)) { ui.label(tf!("{:.1} КБ", m.len() as f64 / 1024.0)); }
    if ui.button(tl("Открыть")).clicked() { ed.open_file(f, None) }
    if crate::state::text_file(f) && ui.button(tl("Открыть как текст")).clicked() { ed.codes.entry(f.into()).or_default(); ed.open(Tab::Code(f.into())) }
    if (f.ends_with(".glb") || f.ends_with(".gltf") || f.ends_with(".png")) && ui.button(tl("Поставить в сцену")).clicked() { crate::view::drop_file(ed, f, bevy::math::Vec3::ZERO) }
    ui.separator();
    ui.strong(tl("Где используется"));
    let stem = f.rsplit('/').next().unwrap().split('.').next().unwrap().to_string();
    let mut hits = ed.ws.search(f, 30);
    if f.ends_with(".glb") { hits.extend(ed.ws.search(&stem, 60).into_iter().filter(|h| h.title.ends_with(&format!(": {stem}")))) }
    hits.retain(|h| h.kind != "file");
    if hits.is_empty() { ui.weak(tl("Ссылок не нашлось")); }
    for h in hits { if ui.link(say(&h.title)).on_hover_text(say(&h.detail)).clicked() { ed.jump(&h.file, &h.path) } }
}

// --- Файлы ---

pub fn assets(ui: &mut Ui, ed: &mut Ed) {
    ui.horizontal(|ui| {
        ui.menu_button(tl("➕ Создать"), |ui| for (n, k) in [(tl("Сцена"), "scene"), (tl("Скрипт Python"), "script"), (tl("Скрипт C#"), "cs"), (tl("Граф"), "graph"), (tl("Шейдер из блоков"), "blocks"), (tl("Шейдер кодом"), "shader")] { if ui.button(say(n)).clicked() { new_file(ed, k); ui.close() } });
        if ui.button("⟲").on_hover_text(tl("Перечитать файлы")).clicked() { ed.ws.rescan() }
        let s = ed.filters.entry("assets").or_default();
        ui.add(TextEdit::singleline(s).hint_text(tl("🔍 файл или вид: .glb")).desired_width(ui.available_width()));
    });
    let find = ed.filters["assets"].clone();
    let files = ed.ws.files.clone();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        if !find.is_empty() {
            let q = forge_core::Query::new(&find);
            for f in files.iter().filter(|f| f.ends_with(&find) || q.score(f) > 0).take(400) { one_file(ui, ed, f, f) }
            return;
        }
        let mut tree = Dir::default();
        for f in &files { let mut d = &mut tree; let mut parts: Vec<&str> = f.split('/').collect(); let name = parts.pop().unwrap(); for p in parts { d = d.dirs.entry(p.into()).or_default(); } d.files.push((name.into(), f.clone())) }
        show_dir(ui, ed, &tree, "");
    });
}
#[derive(Default)]
struct Dir {
    dirs: BTreeMap<String, Dir>,
    files: Vec<(String, String)>,
}
fn show_dir(ui: &mut Ui, ed: &mut Ed, d: &Dir, path: &str) {
    for (n, x) in &d.dirs { CollapsingHeader::new(say(format!("📁 {n}"))).id_salt((path, n)).show(ui, |ui| show_dir(ui, ed, x, &format!("{path}{n}/"))); }
    for (n, f) in &d.files { one_file(ui, ed, n, f) }
}
fn one_file(ui: &mut Ui, ed: &mut Ed, name: &str, f: &str) {
    let i = match f.rsplit('.').next().unwrap_or("") { "glb" | "gltf" | "sculta" => "📦", "png" | "jpg" | "hdr" => "🖼", "wav" | "ogg" | "mp3" => "🔊", "py" | "lua" | "cs" => "📜", "wesl" | "frag" | "glsl" | "comp" => "🎨", "json" if f.contains(".scene.") => "🎬", "json" if f.contains(".prefab.") => "🔧", "json" if f.contains(".graph.") => "🔀", "json" if f.contains(".shader.") => "🎨", "json" => "📑", _ => "📄" };
    let r = ui.selectable_label(ed.pick == Pick::File(f.into()), say(format!("{i} {name}{}", if ed.ws.dirty(f) { " •" } else { "" }))).interact(Sense::click_and_drag()).on_hover_text(say(f));
    r.dnd_set_drag_payload(f.to_string());
    if r.dragged() { ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing) }
    if r.double_clicked() { ed.open_file(f, None) } else if r.clicked() { ed.pick = Pick::File(f.into()) }
    r.context_menu(|ui| {
        if ui.button(tl("Открыть")).clicked() { ed.open_file(f, None); ui.close() }
        if crate::state::text_file(f) && ui.button(tl("Открыть как текст")).clicked() { ed.codes.entry(f.into()).or_default(); ed.open(Tab::Code(f.into())); ui.close() }
        if ui.button(tl("Копировать путь")).clicked() { ui.ctx().copy_text(f.into()); ui.close() }
        if ui.button(tl("Найти, где используется")).clicked() { ed.go(crate::fields::Go::Find(f.into())); ui.close() }
    });
}

// --- Консоль и проблемы ---

pub fn console(ui: &mut Ui, ed: &mut Ed) {
    ui.horizontal(|ui| {
        if ui.button(tl("Очистить")).clicked() { log::clear() }
        let only = ed.filters.entry("level").or_default();
        for (t, k) in [(tl("все"), ""), (tl("ошибки"), "error"), (tl("предупреждения"), "warn")] { if ui.selectable_label(only == k, say(t)).clicked() { *only = k.into() } }
        let s = ed.filters.entry("log").or_default();
        ui.add(TextEdit::singleline(s).hint_text(tl("🔍 текст")).desired_width(200.0));
    });
    let (only, find) = (ed.filters["level"].clone(), ed.filters["log"].to_lowercase());
    let all: Vec<_> = log::since(0).into_iter().filter(|l| (only.is_empty() || l.level == only) && (find.is_empty() || l.text.to_lowercase().contains(&find) || l.from.to_lowercase().contains(&find))).collect();
    let c = colors(ui);
    ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show_rows(ui, 18.0, all.len(), |ui, rows| for l in &all[rows] {
        let color = match l.level { "error" => c.bad, "warn" => c.warn, _ => c.text };
        let first = l.text.lines().next().unwrap_or("");
        let t = format!("{}  {first}{}", l.from, if l.times > 1 { format!("  ×{}", l.times) } else { String::new() });
        let r = ui.add(egui::Label::new(RichText::new(say(t)).color(color).monospace()).truncate().sense(Sense::click())).on_hover_text(say(&l.text));
        r.context_menu(|ui| if ui.button(tl("Копировать")).clicked() { ui.ctx().copy_text(l.text.clone()); ui.close() });
        // «файл.py:12» открывает код на этой строке.
        if r.double_clicked() && let Some((f, n)) = place_in(&l.text, &ed.ws.files).or_else(|| ed.ws.files.contains(&l.from).then(|| (l.from.clone(), None))) { ed.open_file(&f, n) }
    });
}
fn place_in(text: &str, files: &[String]) -> Option<(String, Option<usize>)> {
    text.split(|c: char| c.is_whitespace() || "()'\"«»".contains(c)).find_map(|w| {
        let (f, rest) = w.split_once(':')?;
        let f = files.iter().find(|x| x.as_str() == f || (f.contains('.') && x.ends_with(&format!("/{f}"))))?;
        Some((f.clone(), rest.split(':').next().and_then(|n| n.parse().ok())))
    })
}

pub fn problems(ui: &mut Ui, w: &mut World, ed: &mut Ed) {
    ed.check_all();
    let level = w.resource::<Level>().problems.clone();
    let c = colors(ui);
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        if ed.problems.is_empty() && level.is_empty() { ui.colored_label(c.good, tl("✔ Ошибок в данных нет")); }
        for f in ed.ws.conflicts.clone() {
            ui.horizontal(|ui| {
                ui.colored_label(c.warn, tf!("⚠ {f}: изменён и здесь, и на диске"));
                if ui.button(tl("Оставить моё")).clicked() { let r = ed.ws.save(&f); ed.check(r); }
                if ui.button(tl("Взять с диска")).clicked() { ed.ws.discard(&f) }
            });
        }
        for p in level { ui.colored_label(c.warn, format!("⚠ {p}")); }
        for p in ed.problems.clone() {
            let r = ui.add(egui::Label::new(RichText::new(say(format!("✖ {}", p.what))).color(c.bad)).sense(Sense::click())).on_hover_text(say(format!("{}:{}  {}", p.file, p.line, p.path)));
            if r.clicked() { ed.jump(&p.file, &p.path) }
        }
    });
}

// --- Поиск ---

pub fn search(ui: &mut Ui, ed: &mut Ed) {
    let find = filter(ui, ed, "search", tl("имя, значение, слово из кода, или условие: hp>500"));
    if ed.found.0 != find || ed.found.1 != ed.ws.version() {
        let (a, b) = if find.trim().is_empty() { (vec![], vec![]) } else { (ed.ws.search(&find, 300), ed.ws.grep(&find, 200)) };
        ed.found = (find, ed.ws.version(), a, b);
    }
    let (hits, lines) = (ed.found.2.clone(), ed.found.3.clone());
    ui.weak(tf!("В данных: {}   В коде и текстах: {}", hits.len(), lines.len()));
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (kind, title) in [("table", tl("Таблицы")), ("data", tl("Данные")), ("entity", tl("Сцены")), ("file", tl("Файлы"))] {
            let list: Vec<_> = hits.iter().filter(|h| h.kind == kind).collect();
            if list.is_empty() { continue }
            CollapsingHeader::new(say(format!("{title} ({})", list.len()))).default_open(true).show(ui, |ui| for h in list {
                if ui.selectable_label(false, say(&h.title)).on_hover_text(say(&h.detail)).clicked() { ed.jump(&h.file, &h.path) }
            });
        }
        if !lines.is_empty() {
            CollapsingHeader::new(tf!("Код и тексты ({})", lines.len())).default_open(true).show(ui, |ui| for (f, n, t) in &lines {
                if ui.selectable_label(false, RichText::new(say(format!("{f}:{n}  {t}"))).monospace()).clicked() { ed.codes.entry(f.clone()).or_default().line = Some(*n); ed.open(Tab::Code(f.clone())) }
            });
        }
    });
}

/// Быстрый поиск по всему: Ctrl+K. Команды, данные, файлы, сущности.
pub fn palette(ctx: &egui::Context, w: &mut World, ed: &mut Ed) {
    if !ed.palette.open {
        return;
    }
    let m = egui::Modal::new(egui::Id::new(tl("найти"))).show(ctx, |ui| {
        ui.set_width(620.0);
        let t = ui.add(TextEdit::singleline(&mut ed.palette.text).hint_text(tl("Команда, предмет, корабль, файл, число: hp>500")).font(egui::TextStyle::Heading).desired_width(f32::INFINITY));
        t.request_focus();
        if t.changed() { ed.palette.pick = 0 }
        let q = forge_core::Query::new(&ed.palette.text);
        // (вес, подпись, пояснение, что сделать)
        let mut list: Vec<(i32, String, String, String, String)> = crate::commands(ed).into_iter().filter_map(|(id, title, group, key)| { let s = if q.is_empty() { 1 } else { q.score(&format!("{title} {group}")) }; (s > 0).then(|| (s + 50, title, format!("{group}  {key}"), id, String::new())) }).collect();
        if !q.is_empty() { let text = ed.palette.text.clone(); list.extend(ed.ws.search(&text, 60).into_iter().map(|h| (h.score, h.title, h.detail, format!("\0{}", h.file), h.path))) }
        list.sort_by_key(|l| -l.0);
        list.truncate(60);
        let (down, up, enter) = ui.input(|i| (i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowUp), i.key_pressed(Key::Enter)));
        if down { ed.palette.pick = (ed.palette.pick + 1).min(list.len().saturating_sub(1)) }
        if up { ed.palette.pick = ed.palette.pick.saturating_sub(1) }
        let mut go = None;
        ScrollArea::vertical().max_height(420.0).show(ui, |ui| for (i, (_, title, more, id, path)) in list.iter().enumerate() {
            let on = i == ed.palette.pick;
            let r = ui.horizontal(|ui| {
                let r = ui.selectable_label(on, say(title));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(say(more)).weak()).truncate()));
                r
            }).inner;
            if on && (down || up) { r.scroll_to_me(None) }
            if r.clicked() || (on && enter) { go = Some((id.clone(), path.clone())) }
        });
        go
    });
    if let Some((id, path)) = m.inner.clone() {
        ed.palette.open = false;
        match id.strip_prefix('\0') { Some(f) => ed.jump(f, &path), None => crate::command(w, ed, &id) }
    } else if m.should_close() { ed.palette.open = false }
}

// --- Производительность и отладка ---

pub fn profiler(ui: &mut Ui, w: &mut World, ed: &mut Ed) {
    let store = w.resource::<DiagnosticsStore>();
    let get = |p: &bevy::diagnostic::DiagnosticPath| store.get(p).and_then(|d| d.smoothed()).unwrap_or(0.0);
    let (fps, ms) = (get(&FrameTimeDiagnosticsPlugin::FPS), get(&FrameTimeDiagnosticsPlugin::FRAME_TIME));
    let mut gpu: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for d in store.iter() {
        let p = d.path().as_str();
        if let Some(n) = p.strip_prefix("render/") && let Some(v) = d.smoothed() {
            if let Some(n) = n.strip_suffix("/elapsed_gpu") { gpu.entry(n.into()).or_default().0 = v }
            if let Some(n) = n.strip_suffix("/elapsed_cpu") { gpu.entry(n.into()).or_default().1 = v }
        }
    }
    let whole: f64 = gpu.iter().filter(|(k, _)| !gpu.keys().any(|p| k.len() > p.len() && k.starts_with(&format!("{p}/")))).map(|x| x.1.0).sum();
    ui.horizontal_wrapped(|ui| {
        ui.strong(tf!("{fps:.0} кадров в секунду"));
        ui.label(tf!("кадр {ms:.2} мс"));
        ui.label(tf!("видеокарта {whole:.2} мс"));
    });
    let n = w.query::<(Entity, &Parts)>().iter(w).count();
    let seen = w.query::<&bevy::camera::visibility::ViewVisibility>().iter(w).filter(|v| v.get()).count();
    let mesh = w.query::<&bevy::prelude::Mesh3d>().iter(w).count();
    let memory = w.resource::<DiagnosticsStore>().iter().find(|d| d.path().as_str().contains("process/mem")).and_then(|d| d.smoothed());
    ui.weak(tf!("Сущностей {n}, форм {mesh}, видно {seen}{}", memory.map_or(String::new(), |m| tf!(", память {m:.2} ГБ"))));
    let line = egui_plot::Line::new(tl("мс"), egui_plot::PlotPoints::from_iter(ed.frames.iter().enumerate().map(|(i, f)| [i as f64, *f as f64])));
    egui_plot::Plot::new(tl("кадры")).height(110.0).allow_drag(false).allow_zoom(false).allow_scroll(false).show_x(false).include_y(0.0).include_y(17.0).y_axis_label(tl("мс")).show(ui, |p| { p.line(line); p.hline(egui_plot::HLine::new(tl("60 кадров"), 16.67)) });
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.columns(2, |c| {
            c[0].strong(tl("Скрипты, мс за кадр"));
            let mut s: Vec<(String, f32, u32)> = w.resource::<script::Cost>().0.iter().map(|(k, v)| (k.clone(), v.0, v.1)).collect();
            s.sort_by(|a, b| b.1.total_cmp(&a.1));
            if s.is_empty() { c[0].weak(tl("Скрипты не работали")); }
            for (k, ms, n) in s.iter().take(40) { if c[0].link(format!("{:.3}  {k}  ×{n}", ms)).clicked() { ed.open_file(k, None) } }
            c[1].strong(tl("Проходы видеокарты, мс"));
            let mut g: Vec<_> = gpu.into_iter().collect();
            g.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
            if g.is_empty() { c[1].weak(tl("Видеокарта не отдаёт замеры")); }
            for (k, (gpu, cpu)) in g.into_iter().take(40) { c[1].label(format!("{gpu:.3}  {k}")).on_hover_text(tf!("процессор: {cpu:.3} мс")); }
        });
    });
}

pub fn debugger(ui: &mut Ui, w: &mut World, ed: &mut Ed) {
    ui.horizontal(|ui| {
        let stop = script::debug(w, script::Debug::Where);
        if ui.add_enabled(stop.is_some(), egui::Button::new(tl("▶ Дальше"))).clicked() { script::debug(w, script::Debug::Resume); w.resource_mut::<Mode>().paused = false }
        if ui.add_enabled(stop.is_some(), egui::Button::new(tl("⤵ Строка"))).clicked() { script::debug(w, script::Debug::Next); }
        ui.weak(tl("Точка остановки: щелчок слева от номера строки в коде"));
    });
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        if let Some(s) = script::debug(w, script::Debug::Where) {
            let (f, n) = (s["file"].as_str().unwrap_or("").to_string(), s["line"].as_u64().unwrap_or(0));
            if ui.link(tf!("Стоим: {f}, строка {n}")).clicked() { ed.open_file(&f, Some(n as usize)) }
            ui.columns(2, |c| {
                c[0].strong(tl("Переменные"));
                for (k, v) in s["vars"].as_object().into_iter().flatten() { tree(&mut c[0], k, v) }
                c[1].strong(tl("Откуда вызвано"));
                for x in s["stack"].as_array().into_iter().flatten() { c[1].monospace(x.as_str().unwrap_or("")); }
            });
            ui.separator();
        }
        ui.strong(tl("Точки остановки"));
        let mut changed = false;
        for (f, list) in ed.points.clone() {
            for n in list {
                ui.horizontal(|ui| {
                    if ui.small_button("✖").clicked() { ed.points.get_mut(&f).unwrap().retain(|x| *x != n); changed = true }
                    if ui.link(say(format!("{f}:{n}"))).clicked() { ed.open_file(&f, Some(n as usize)) }
                });
            }
        }
        if changed { script::debug(w, script::Debug::Points(ed.points.clone())); }
    });
}
fn tree(ui: &mut Ui, k: &str, v: &Value) {
    match v {
        Value::Object(m) if !m.is_empty() => { CollapsingHeader::new(say(format!("{k} {{{}}}", m.len()))).id_salt(k).show(ui, |ui| m.iter().for_each(|(k, v)| tree(ui, k, v))); }
        Value::Array(a) if !a.is_empty() => { CollapsingHeader::new(say(format!("{k} [{}]", a.len()))).id_salt(k).show(ui, |ui| a.iter().enumerate().for_each(|(i, v)| tree(ui, &(i + 1).to_string(), v))); }
        _ => { ui.monospace(say(format!("{k} = {v}"))); }
    }
}

// --- Git ---

#[derive(Default)]
pub struct Git {
    list: Vec<git::Change>,
    off: HashSet<String>,
    message: String,
    diff: (String, String),
    pub branch: String,
    at: Option<std::time::Instant>,
}
impl Git {
    pub fn refresh(&mut self, root: &std::path::Path) {
        self.branch = git::branch(root);
        self.list = git::status(root).unwrap_or_default();
        self.at = Some(std::time::Instant::now());
    }
}
pub fn git_panel(ui: &mut Ui, ed: &mut Ed) {
    let root = ed.ws.root.clone();
    if ed.git.at.is_none_or(|t| t.elapsed().as_secs() > 5) { ed.git.refresh(&root) }
    let c = colors(ui);
    ui.horizontal(|ui| {
        ui.strong(say(if ed.git.branch.is_empty() { tl("нет ветки или папка не в Git").into() } else { tf!("Ветка {}", ed.git.branch) }));
        if ui.button("⟲").clicked() { ed.git.at = None }
        ui.add(TextEdit::singleline(&mut ed.git.message).hint_text(tl("Что изменилось")).desired_width(320.0));
        let files: Vec<String> = ed.git.list.iter().map(|c| c.file.clone()).filter(|f| !ed.git.off.contains(f)).collect();
        if ui.add_enabled(!ed.git.message.trim().is_empty() && !files.is_empty(), egui::Button::new(tf!("Записать ({})", files.len()))).clicked() {
            let r = ed.ws.save_all().and_then(|_| git::commit(&root, &ed.git.message, &files));
            if ed.check(r).is_some() { ed.git.message.clear(); ed.git.at = None; ed.say(tl("Записано в Git")) }
        }
    });
    let mut show = None;
    ui.columns(2, |col| {
        ScrollArea::vertical().id_salt(tl("список")).auto_shrink(false).show(&mut col[0], |ui| {
            if ed.git.list.is_empty() { ui.weak(tl("Изменений нет")); }
            for x in ed.git.list.clone() {
                ui.horizontal(|ui| {
                    let mut on = !ed.git.off.contains(&x.file);
                    if ui.checkbox(&mut on, "").changed() { if on { ed.git.off.remove(&x.file); } else { ed.git.off.insert(x.file.clone()); } }
                    ui.colored_label(match x.mark.as_str() { "D" => c.bad, "M" => c.warn, _ => c.good }, &x.mark);
                    if ui.selectable_label(ed.git.diff.0 == x.file, say(&x.file)).clicked() { show = Some(x.file.clone()) }
                });
            }
        });
        ScrollArea::both().id_salt(tl("разница")).auto_shrink(false).show(&mut col[1], |ui| for l in ed.git.diff.1.lines().take(2000) {
            ui.label(RichText::new(say(l)).monospace().color(match l.as_bytes().first() { Some(b'+') => c.good, Some(b'-') => c.bad, Some(b'@') => c.accent, _ => c.text }));
        });
    });
    if let Some(f) = show { let d = git::diff(&root, &f).unwrap_or_else(|e| e); ed.git.diff = (f, if d.is_empty() { tl("Новый файл").into() } else { d }) }
}

pub fn history(ui: &mut Ui, ed: &mut Ed) {
    let (undo, redo) = ed.ws.history();
    let (undo, redo): (Vec<String>, Vec<String>) = (undo.into_iter().map(Into::into).collect(), redo.into_iter().map(Into::into).collect());
    let mut go = 0i32;
    ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
        if undo.is_empty() && redo.is_empty() { ui.weak(tl("Правок ещё не было")); }
        for (i, l) in undo.iter().enumerate() { if ui.selectable_label(i + 1 == undo.len(), say(l)).clicked() { go = i as i32 + 1 - undo.len() as i32 } }
        for (i, l) in redo.iter().enumerate() { if ui.selectable_label(false, RichText::new(say(l)).weak()).clicked() { go = i as i32 + 1 } }
    });
    for _ in 0..go.abs() { ed.undo(go < 0) }
}

// --- Настройки ---

pub const MODULES: [(&str, &str); 18] = [("physics3d", "Физика 3D"), ("physics2d", "Физика 2D"), ("python", "Скрипты Python и графы"), ("csharp", "Скрипты C#"), ("native", "Нативные плагины"), ("nav", "Навигация"), ("net", "Сеть"), ("ai", "Модели ИИ"), ("jobs", "Задачи на других ядрах"), ("economy", "Экономика"), ("live", "Вход редактора на сервер"), ("animation", "Анимация"), ("terrain", "Ландшафт"), ("stars", "Звёзды"), ("particles", "Частицы"), ("audio", "Звук"), ("ui", "Интерфейс игры"), ("mcp", "Связь с нейросетью (MCP)")];

pub fn settings(ui: &mut Ui, w: &mut World, ed: &mut Ed) {
    const F: &str = forge_core::project::FILE;
    let v = match ed.ws.doc(F) { Ok(d) => d.to_value(), Err(e) => { ui.label(say(e)); return } };
    let names = ed.names();
    let mut form = Form::new(F, &names);
    form.filter = filter(ui, ed, "settings", tl("настройка"));
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        use forge_runtime::registry::*;
        CollapsingHeader::new(tl("Проект")).default_open(true).show(ui, |ui| for f in [text("name", tl("Название")), Field::new("about", Type::Long).title(tl("Описание")), asset("main", tl("Первая сцена"), "scene.json"), text("version", tl("Версия"))].iter().filter(|f| f.key != "version") { form.row(ui, &format!("/{}", f.key), f, v.get(&f.key)) });
        CollapsingHeader::new(tl("Модули движка")).default_open(true).show(ui, |ui| {
            ui.weak(tl("Выключенный модуль не загружается. Изменение видно после перезапуска редактора."));
            for (id, title) in MODULES { form.row(ui, &format!("/modules/{id}"), &flag(id, tl(title), true), v["modules"].get(id)) }
        });
        CollapsingHeader::new(tl("Графика")).default_open(true).show(ui, |ui| for f in [
            choice("quality", tl("Качество"), &["auto", "low", "medium", "high", "ultra"]).help(tl("auto выбирает по видеокарте.")),
            choice("api", tl("Графический интерфейс"), &["auto", "vulkan", "dx12", "metal"]).help(tl("После перезапуска.")),
            flag("vsync", tl("Без разрывов кадра"), true),
            choice("upscale", tl("Масштабирование"), &["off", "ultra", "quality", "balanced", "performance"]).help(tl("Сцена рисуется меньше экрана и увеличивается фильтром: быстрее на слабой видеокарте. Видно в окне игры.")),
            choice("upscaler", tl("Чем увеличивать"), &["auto", "fsr", "dlss", "xess"]).help(tl("fsr встроен и работает везде. Для dlss нужна сборка с SDK NVIDIA: docs/upscaling.md.")),
            flag("raytracing", tl("Трассировка лучей"), false).help(tl("Нужна сборка с --features raytracing и видеокарта с RT.")),
            flag("virtualGeometry", tl("Виртуальная геометрия"), false).help(tl("Нужна сборка с --features virtual_geometry и Vulkan.")),
        ] { form.row(ui, &format!("/settings/graphics/{}", f.key), &f, v["settings"]["graphics"].get(&f.key)) });
        CollapsingHeader::new(tl("Задачи")).show(ui, |ui| form.row(ui, "/settings/jobs/parallel", &int("parallel", tl("Считать сразу, не больше"), 0, 0, 64).help(tl("0: сколько позволяют ядра.")), v["settings"]["jobs"].get("parallel")));
        CollapsingHeader::new(tl("Модели ИИ")).show(ui, |ui| {
            form.row(ui, "/settings/ai/parallel", &int("parallel", tl("Вопросов сразу"), 2, 1, 32), v["settings"]["ai"].get("parallel"));
            let one = Field { kind: Type::Object, fields: vec![text("url", tl("Адрес")).help(tl("OpenAI-совместимый: LM Studio, llama.cpp, облако.")), text("model", tl("Имя модели")), text("keyEnv", tl("Переменная с ключом")).help(tl("Ключ в проекте не хранится, только имя переменной среды."))], ..Default::default() };
            form.row(ui, "/settings/ai/models", &Field { fields: vec![one], ..Field::new("models", Type::Map).title(tl("Модели")).help(tl("Имя, которое пишут в скриптах, и куда обращаться.")) }, v["settings"]["ai"].get("models"));
        });
        CollapsingHeader::new(tl("Управление")).show(ui, |ui| {
            let keys = Field { kind: Type::List, fields: vec![Field::new("", Type::Text).by(json!("Space"))], ..Default::default() };
            form.row(ui, "/settings/input", &Field { fields: vec![keys], ..Field::new("input", Type::Map).title(tl("Действия")).help(tl("Клавиша как написана: W, Space, ArrowUp, MouseLeft, PadSouth.")) }, v["settings"].get("input"));
        });
        CollapsingHeader::new(tl("Сборка")).show(ui, |ui| {
            let words = |k: &str, title: &str, help: &str| Field { fields: vec![Field::new("", Type::Text).by(json!("*.psd"))], ..Field::new(k, Type::List).title(title).help(help) };
            let x = &v["settings"]["export"];
            for f in [words("exclude", tl("Не класть в игру"), tl("Имя со звёздочкой или путь: *.psd, notes/*.")), words("include", tl("Всё же положить"), tl("Важнее запретов: raw/keep.txt."))] { form.row(ui, &format!("/settings/export/{}", f.key), &f, x.get(&f.key)) }
            form.row(ui, "/settings/export/server/scene", &asset("scene", tl("Сцена сервера"), "scene.json"), x["server"].get("scene"));
            form.row(ui, "/settings/export/server/exclude", &words("exclude", tl("Серверу не нужно"), tl("По умолчанию звуки.")), x["server"].get("exclude"));
            let any = Field { fields: vec![Field::new("", Type::Any)], ..Field::new("", Type::Map) };
            form.row(ui, "/settings/platforms", &Field { fields: vec![any], ..Field::new("platforms", Type::Map).title(tl("Отличия систем")).help(tl("web, android и другие: эти настройки лягут поверх общих. Например, web: graphics: quality: low.")) }, v["settings"].get("platforms"));
        });
        CollapsingHeader::new(tl("Всё остальное, полями")).show(ui, |ui| form.object(ui, "", &[], &v));
        let _ = w.resource::<Game>();
    });
    let (ops, go) = (form.ops, form.go);
    ed.edit(tl("Настройки проекта"), ops);
    if let Some(g) = go { ed.go(g) }
}

pub fn json_form(ui: &mut Ui, ed: &mut Ed, f: &str) {
    let v = match ed.ws.doc(f) { Ok(d) => d.to_value(), Err(e) => { ui.label(say(e)); return } };
    let names = ed.names();
    let mut form = Form::new(f, &names);
    ui.horizontal(|ui| { ui.weak(say(f)); if ui.button(tl("Как текст")).clicked() { ed.codes.entry(f.into()).or_default(); ed.open(Tab::Code(f.into())) } });
    form.filter = filter(ui, ed, "json", tl("поле или значение"));
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| if v.is_array() { form.row(ui, "", &Field::new("", Type::List).title(tl("Список")), Some(&v)) } else { form.object(ui, "", &[], &v) });
    let (ops, go) = (form.ops, form.go);
    ed.edit(&tf!("Правка {f}"), ops);
    if let Some(g) = go { ed.go(g) }
}

pub fn help(ui: &mut Ui, w: &mut World, ed: &mut Ed) {
    let find = filter(ui, ed, "help", tl("функция, компонент, узел графа, клавиша"));
    let q = forge_core::Query::new(&find);
    let ok = |s: &str| q.is_empty() || q.score(s) > 0;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        CollapsingHeader::new(tl("Клавиши")).default_open(true).show(ui, |ui| for c in crate::state::COMMANDS.iter().filter(|c| !c.3.is_empty() && ok(c.1)) { ui.horizontal(|ui| { ui.monospace(say(format!("{:<14}", c.3))); ui.label(say(c.1)); }); });
        CollapsingHeader::new(tl("Мышь в сцене")).show(ui, |ui| for t in [tl("Правая кнопка: осмотреться, с ней WASD и QE: лететь, Shift: быстрее"), tl("Средняя кнопка: сдвинуть вид"), tl("Alt и левая: вращаться вокруг точки"), tl("Колесо: ближе и дальше"), tl("Ctrl при перемещении: по шагу, Shift: тянуть копию"), tl("Рамка левой кнопкой: выбрать несколько")] { ui.label(say(t)); });
        CollapsingHeader::new(tl("Функции для скриптов")).default_open(!find.is_empty()).show(ui, |ui| for c in w.resource::<host::Calls>().list.iter().filter(|c| ok(&format!("{} {}", c.name, c.help))) { ui.monospace(say(format!("forge.{}({})", c.name, c.args))); ui.weak(say(c.help)); });
        CollapsingHeader::new(tl("Компоненты")).default_open(!find.is_empty()).show(ui, |ui| for c in w.resource::<Registry>().list.iter().filter(|c| ok(&format!("{} {} {}", c.id, c.title, c.about))) {
            CollapsingHeader::new(say(format!("{}  ({})", c.title, c.id))).show(ui, |ui| { ui.label(say(&c.about)); for f in &c.fields { ui.monospace(say(format!("{}: {}", f.key, f.kind.about()))); ui.weak(say(format!("{} {}", f.title, f.help))); } });
        });
        CollapsingHeader::new(tl("Узлы графа и шейдера")).show(ui, |ui| for k in forge_runtime::visual_graph::KINDS.iter().chain(forge_runtime::visual_shader::KINDS).filter(|k| ok(&format!("{} {}", k.title, k.id))) { ui.label(say(format!("{}: {}", k.group, k.title))); });
    });
}
