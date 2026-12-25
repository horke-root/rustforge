//! Поля. По описанию любого значения рисуется удобная правка: число, цвет, ссылка, файл, список, словарь.
//! Поля сами ничего не меняют: они складывают правки, а выполняет их рабочее место, поэтому всё можно отменить.
use forge_core::{lang::{say, tl}, tf};
use bevy_egui::egui::{self, Align, Color32, DragValue, Layout, RichText, Slider, TextEdit, Ui, vec2};
use forge_core::{Field, Op, Type};
use forge_core::doc::join;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Всё, на что поля могут ссылаться. Собирается один раз на версию проекта.
#[derive(Default)]
pub struct Names {
    /// Таблица: (id, подпись).
    pub refs: HashMap<String, Vec<(String, String)>>,
    pub files: Vec<String>,
}

pub enum Go {
    Record(String, String),
    File(String),
    /// Где ещё стоит это значение.
    Find(String),
}

pub struct Form<'a> {
    pub file: String,
    pub names: &'a Names,
    pub ops: Vec<Op>,
    pub go: Option<Go>,
    /// Показывать только поля с этими буквами.
    pub filter: String,
    pub lock: bool,
}

impl<'a> Form<'a> {
    pub fn new(file: &str, names: &'a Names) -> Form<'a> {
        Form { file: file.into(), names, ops: vec![], go: None, filter: String::new(), lock: false }
    }
    fn set(&mut self, path: &str, v: Value) {
        if !self.lock { self.ops.push(Op::set(&self.file, path, v)) }
    }
    fn shows(&self, f: &Field, v: Option<&Value>) -> bool {
        if self.filter.is_empty() {
            return true;
        }
        let q = forge_core::Query::new(&self.filter);
        q.score(&format!("{} {}", f.title, f.key)) > 0
            || f.fields.iter().any(|f| f.kind != Type::Any && self.shows(f, None))
            || v.is_some_and(|v| match v { Value::Object(m) => m.iter().any(|(k, v)| q.score(&format!("{k} {}", v.as_str().unwrap_or(""))) > 0), Value::String(s) => q.score(s) > 0, _ => false })
    }

    /// Все поля записи: сначала описанные, потом остальные, какие нашлись.
    pub fn object(&mut self, ui: &mut Ui, path: &str, fields: &[Field], v: &Value) {
        for f in fields.iter().filter(|f| !f.key.is_empty()) {
            self.row(ui, &join(path, &f.key), f, v.get(&f.key));
        }
        for (k, x) in v.as_object().into_iter().flatten() {
            if !fields.iter().any(|f| f.key == *k) {
                self.row(ui, &join(path, k), &Field::infer(k, x), Some(x));
            }
        }
    }

    /// Одна строка: подпись слева, правка справа.
    pub fn row(&mut self, ui: &mut Ui, path: &str, f: &Field, v: Option<&Value>) {
        if !self.shows(f, v) {
            return;
        }
        match (f.kind, v) {
            (Type::List, _) => return self.list(ui, path, f, v),
            (Type::Map, _) => return self.map(ui, path, f, v),
            (Type::Object, _) => return self.group(ui, path, f, v),
            (Type::Any, Some(x)) if x.is_array() || x.is_object() => return self.row(ui, path, &Field { kind: Field::infer(&f.key, x).kind, ..f.clone() }, v),
            _ => {}
        }
        let blank = f.blank();
        let now = v.unwrap_or(&blank);
        let r = ui.horizontal(|ui| {
            let changed = v.is_some() && f.default.as_ref().is_some_and(|d| v != Some(d));
            let l = label(ui, f, changed);
            l.context_menu(|ui| {
                if f.default.is_some() && ui.button(tl("Вернуть обычное значение")).clicked() { self.set(path, blank.clone()); ui.close() }
                if v.is_some() && !f.required && ui.button(tl("Убрать поле")).clicked() { self.ops.push(Op::remove(&self.file, path)); ui.close() }
                if ui.button(tl("Копировать значение")).clicked() { ui.ctx().copy_text(now.as_str().map_or_else(|| now.to_string(), Into::into)); ui.close() }
                if ui.button(tl("Копировать путь")).clicked() { ui.ctx().copy_text(format!("{}{path}", self.file)); ui.close() }
                if let Some(s) = now.as_str() && !s.is_empty() && ui.button(tl("Найти везде")).clicked() { self.go = Some(Go::Find(s.into())); ui.close() }
            });
            ui.add_enabled_ui(!self.lock, |ui| self.value(ui, path, f, now)).inner
        }).inner;
        if let Some(new) = r && Some(&new) != v { self.set(path, new) }
        if let Some(bad) = v.and_then(|v| f.check(v)) {
            ui.label(RichText::new(say(format!("⚠ {bad}"))).small().color(ui.visuals().warn_fg_color));
        }
    }

    /// Правка одного простого значения. Ею же пользуются ячейки таблиц.
    pub fn value(&mut self, ui: &mut Ui, path: &str, f: &Field, v: &Value) -> Option<Value> {
        let wide = ui.available_width();
        let line = ui.spacing().interact_size.y;
        match f.kind {
            Type::Bool => {
                let mut b = v.as_bool().unwrap_or(false);
                ui.checkbox(&mut b, "").changed().then(|| json!(b))
            }
            Type::Int | Type::Float => {
                let int = f.kind == Type::Int;
                let mut n = v.as_f64().unwrap_or(0.0);
                let (min, max) = (f.min.unwrap_or(f64::NEG_INFINITY), f.max.unwrap_or(f64::INFINITY));
                let step = f.step.unwrap_or(if int { 1.0 } else { 0.0 });
                let span = max - min;
                // Ползунок нужен, только когда пределы такие, что на нём можно попасть в значение.
                let slide = span.is_finite() && span <= if int { 200.0 } else { 100.0 } && wide > 150.0;
                let mut hit = false;
                if slide {
                    ui.spacing_mut().slider_width = (wide - 74.0).max(40.0);
                    let mut s = Slider::new(&mut n, min..=max).show_value(false).trailing_fill(true);
                    if int { s = s.integer() }
                    if step > 0.0 { s = s.step_by(step) }
                    hit = ui.add(s).changed();
                }
                let speed = if step > 0.0 { step } else { (n.abs() * 0.01).clamp(0.005, if span.is_finite() { span / 100.0 } else { 1e6 }.max(0.005)) };
                let mut d = DragValue::new(&mut n).speed(speed).range(min..=max).suffix(if f.unit.is_empty() { String::new() } else { format!(" {}", say(&f.unit)) });
                d = if int { d.fixed_decimals(0) } else { d.max_decimals(4) };
                hit |= ui.add_sized([if slide { 66.0 } else { wide.clamp(50.0, 120.0) }, line], d).changed();
                hit.then(|| if int { json!(n.round() as i64) } else { json!((n * 1e4).round() / 1e4) }).filter(|x| x.as_f64() != v.as_f64())
            }
            Type::Text => {
                let mut s = v.as_str().unwrap_or("").to_string();
                ui.add(TextEdit::singleline(&mut s).id_salt(path).desired_width(wide)).changed().then(|| json!(s))
            }
            Type::Long => {
                let mut s = v.as_str().unwrap_or("").to_string();
                ui.add(TextEdit::multiline(&mut s).id_salt(path).desired_width(wide).desired_rows(2)).changed().then(|| json!(s))
            }
            Type::Color => color(ui, v),
            Type::Vector => {
                let mut a: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
                if a.is_empty() { a = vec![0.0; 3] }
                let n = a.len() as f32;
                let w = ((wide - (n - 1.0) * 4.0) / n - 14.0).clamp(28.0, 90.0);
                let mut hit = false;
                ui.spacing_mut().item_spacing.x = 3.0;
                for (i, x) in a.iter_mut().enumerate() {
                    ui.label(RichText::new(say(["x", "y", "z", "w"][i])).small().strong().color(crate::theme::AXES[i.min(3)]));
                    let speed = (x.abs() * 0.01).clamp(0.01, 1e5);
                    hit |= ui.add_sized([w, line], DragValue::new(x).speed(speed).max_decimals(3)).changed();
                }
                hit.then(|| a.iter().map(|x| { let x = (x * 1e3).round() / 1e3; if x.fract() == 0.0 && x.abs() < 1e15 { json!(x as i64) } else { json!(x) } }).collect())
            }
            Type::Choice => {
                let now = v.as_str().unwrap_or("");
                let mut out = None;
                egui::ComboBox::from_id_salt(path).selected_text(say(now)).width(wide.min(220.0)).show_ui(ui, |ui| {
                    for o in &f.options { if ui.selectable_label(o == now, say(o)).clicked() { out = Some(json!(o)) } }
                });
                out
            }
            Type::Ref => {
                let now = v.as_str().unwrap_or("").to_string();
                let list = self.names.refs.get(&f.refer).map(Vec::as_slice).unwrap_or(&[]);
                let title = list.iter().find(|x| x.0 == now).map_or(now.clone(), |x| x.1.clone());
                let r = pick(ui, path, &title, wide - 38.0, |q| list.iter().filter(|x| q.is_empty() || q.score(&format!("{} {}", x.1, x.0)) > 0).map(|x| (x.0.clone(), x.1.clone(), x.0.clone())).collect());
                if !now.is_empty() && ui.small_button("➡").on_hover_text(tl("Открыть запись")).clicked() { self.go = Some(Go::Record(f.refer.clone(), now)) }
                r.map(Value::from)
            }
            Type::Asset => {
                let now = v.as_str().unwrap_or("").to_string();
                let (stem, ext) = (f.ext.starts_with('~'), f.ext.trim_start_matches('~'));
                let ends: Vec<String> = ext.split(',').filter(|e| !e.is_empty()).map(|e| format!(".{}", e.trim())).collect();
                let files = &self.names.files;
                let fits = |x: &str| ends.is_empty() || ends.iter().any(|e| x.ends_with(e.as_str()));
                let name = |x: &str| if stem { x.rsplit('/').next().unwrap().split('.').next().unwrap().to_string() } else { x.to_string() };
                let r = pick(ui, path, if now.is_empty() { tl("выбрать файл") } else { &now }, wide - 38.0, |q| {
                    let mut l = vec![(String::new(), tl("нет").to_string(), String::new())];
                    l.extend(files.iter().filter(|x| fits(x) && (q.is_empty() || q.score(x) > 0)).take(300).map(|x| (name(x), x.rsplit('/').next().unwrap().to_string(), x.clone())));
                    l
                });
                if !now.is_empty() && ui.small_button("➡").on_hover_text(tl("Открыть файл")).clicked() {
                    self.go = Some(Go::File(files.iter().find(|x| **x == now || (stem && name(x) == now && fits(x))).cloned().unwrap_or(now)));
                }
                r.map(Value::from)
            }
            _ => {
                // Неизвестное показываем как JSON: лучше так, чем спрятать.
                let id = ui.id().with(path);
                let mut s = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() });
                let r = ui.add(TextEdit::singleline(&mut s).id_salt(path).desired_width(wide).hint_text("JSON"));
                if r.changed() { ui.data_mut(|d| { d.insert_temp(id, s.clone()); }) }
                if r.lost_focus() {
                    ui.data_mut(|d| d.remove::<String>(id));
                    return Some(serde_json::from_str(&s).unwrap_or(json!(s)));
                }
                None
            }
        }
    }

    fn group(&mut self, ui: &mut Ui, path: &str, f: &Field, v: Option<&Value>) {
        let empty = json!({});
        let v = v.unwrap_or(&empty);
        egui::CollapsingHeader::new(say(f.name())).id_salt(path).default_open(!self.filter.is_empty() || v.as_object().is_some_and(|m| m.len() <= 8)).show(ui, |ui| {
            self.object(ui, path, &f.fields, v);
            if f.fields.is_empty() && !self.lock { self.new_key(ui, path, v) }
        });
    }

    fn new_key(&mut self, ui: &mut Ui, path: &str, v: &Value) {
        ui.menu_button(tl("+ поле"), |ui| {
            let id = ui.id().with(tl("имя"));
            let mut s = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
            ui.add(TextEdit::singleline(&mut s).hint_text(tl("имя поля")));
            ui.data_mut(|d| { d.insert_temp(id, s.clone()); });
            for (title, x) in [(tl("Число"), json!(0)), (tl("Текст"), json!("")), (tl("Да или нет"), json!(false)), (tl("Цвет"), json!("#FFFFFF")), (tl("Список"), json!([])), (tl("Группа"), json!({}))] {
                if ui.add_enabled(!s.is_empty() && v.get(&s).is_none(), egui::Button::new(say(title))).clicked() {
                    self.set(&join(path, &s), x);
                    ui.data_mut(|d| d.remove::<String>(id));
                    ui.close();
                }
            }
        });
    }

    fn list(&mut self, ui: &mut Ui, path: &str, f: &Field, v: Option<&Value>) {
        let none = vec![];
        let items = v.and_then(Value::as_array).unwrap_or(&none);
        let item = f.fields.first();
        egui::CollapsingHeader::new(say(format!("{} ({})", f.name(), items.len()))).id_salt(path).default_open(items.len() <= 6).show(ui, |ui| {
            for (i, x) in items.iter().enumerate() {
                let at = join(path, &i.to_string());
                let mut one = item.cloned().unwrap_or_else(|| Field::infer("", x));
                if one.kind == Type::Any { one.kind = Field::infer("", x).kind }
                let big = matches!(one.kind, Type::Object | Type::List | Type::Map);
                ui.push_id(i, |ui| {
                    let tools = |ui: &mut Ui, me: &mut Self| {
                        if ui.small_button("✖").on_hover_text(tl("Удалить")).clicked() { me.ops.push(Op::remove(&me.file, &at)) }
                        if i > 0 && ui.small_button("⬆").on_hover_text(tl("Выше")).clicked() { me.ops.push(Op::Shift { file: me.file.clone(), path: at.clone(), to: i - 1 }) }
                        if ui.small_button("📋").on_hover_text(tl("Копия")).clicked() { me.ops.push(Op::Insert { file: me.file.clone(), path: path.into(), at: i + 1, key: String::new(), value: x.clone() }) }
                    };
                    if big {
                        // Подпись элемента: первое короткое значение внутри.
                        let hint = x.as_object().and_then(|m| m.values().find_map(|v| v.as_str())).unwrap_or("").to_string();
                        let h = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), ui.id().with(&at), items.len() <= 3);
                        h.show_header(ui, |ui| { ui.label(say(format!("{}. {hint}", i + 1))); if !self.lock { ui.with_layout(Layout::right_to_left(Align::Center), |ui| tools(ui, self)); } }).body(|ui| match one.kind {
                            Type::Object => self.object(ui, &at, &one.fields, x),
                            _ => self.row(ui, &at, &one, Some(x)),
                        });
                    } else {
                        ui.horizontal(|ui| {
                            ui.weak(say(format!("{}", i + 1)));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if !self.lock { tools(ui, self) }
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| if let Some(n) = self.value(ui, &at, &one, x) { self.set(&at, n) });
                            });
                        });
                    }
                });
            }
            if !self.lock && ui.button(tl("+ добавить")).clicked() {
                let x = item.map(Field::blank).filter(|x| !x.is_null()).or_else(|| items.last().cloned()).unwrap_or(json!(""));
                self.set(&join(path, "-"), x);
            }
        });
    }

    fn map(&mut self, ui: &mut Ui, path: &str, f: &Field, v: Option<&Value>) {
        let none = serde_json::Map::new();
        let items = v.and_then(Value::as_object).unwrap_or(&none);
        let item = f.fields.first();
        let names = self.names;
        let list = names.refs.get(&f.refer).map(Vec::as_slice).unwrap_or(&[]);
        egui::CollapsingHeader::new(say(format!("{} ({})", f.name(), items.len()))).id_salt(path).default_open(true).show(ui, |ui| {
            if !f.help.is_empty() { ui.weak(say(&f.help)); }
            for (k, x) in items {
                let at = join(path, k);
                let mut one = item.cloned().unwrap_or_else(|| Field::infer(k, x));
                if one.kind == Type::Any { one.kind = Field::infer(k, x).kind }
                one.title = list.iter().find(|r| r.0 == *k).map_or(k.clone(), |r| r.1.clone());
                if matches!(one.kind, Type::Object | Type::List | Type::Map) {
                    self.row(ui, &at, &one, Some(x));
                    continue;
                }
                ui.horizontal(|ui| {
                    let l = label(ui, &one, false);
                    if !f.refer.is_empty() && l.double_clicked() { self.go = Some(Go::Record(f.refer.clone(), k.clone())) }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !self.lock && ui.small_button("✖").on_hover_text(tl("Удалить")).clicked() { self.ops.push(Op::remove(&self.file, &at)) }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| if let Some(n) = self.value(ui, &at, &one, x) { self.set(&at, n) });
                    });
                });
            }
            if self.lock {
                return;
            }
            let blank = item.map(Field::blank).filter(|x| !x.is_null()).unwrap_or_else(|| items.values().last().cloned().unwrap_or(json!(1)));
            if f.refer.is_empty() {
                let id = ui.id().with((path, tl("новый")));
                let mut s = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut s).hint_text(tl("имя")).desired_width(120.0));
                    if ui.add_enabled(!s.trim().is_empty() && !items.contains_key(s.trim()), egui::Button::new(tl("+ добавить"))).clicked() { self.set(&join(path, s.trim()), blank); s.clear() }
                });
                ui.data_mut(|d| d.insert_temp(id, s));
            } else if let Some(k) = pick(ui, &format!("{path}+"), tl("+ добавить"), 160.0, |q| list.iter().filter(|x| !items.contains_key(&x.0) && (q.is_empty() || q.score(&format!("{} {}", x.1, x.0)) > 0)).map(|x| (x.0.clone(), x.1.clone(), x.0.clone())).collect()) {
                self.set(&join(path, &k), blank);
            }
        });
    }
}

fn label(ui: &mut Ui, f: &Field, changed: bool) -> egui::Response {
    let w = (ui.available_width() * 0.38).clamp(70.0, 190.0);
    let h = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(vec2(w, h), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(w);
        let mut t = RichText::new(say(f.name()));
        if changed { t = t.strong() }
        let r = ui.add(egui::Label::new(t).truncate().sense(egui::Sense::click()));
        r.on_hover_ui(|ui| {
            if !f.help.is_empty() { ui.label(say(&f.help)); }
            ui.weak(say(format!("{} · {}", f.key, f.kind.about())));
            if let (Some(a), Some(b)) = (f.min, f.max) { ui.weak(tf!("от {a} до {b}")); }
            if let Some(d) = &f.default { ui.weak(tf!("обычно {d}")); }
        })
    }).inner
}

fn color(ui: &mut Ui, v: &Value) -> Option<Value> {
    if let Some(a) = v.as_array().filter(|a| a.len() >= 3) {
        let mut c = [0, 1, 2].map(|i| a[i].as_f64().unwrap_or(0.0) as f32);
        let r = ui.color_edit_button_rgb(&mut c);
        ui.weak(say(c.map(|x| format!("{x:.2}")).join(" ")));
        return r.changed().then(|| { let mut out: Vec<Value> = c.iter().map(|x| json!((*x as f64 * 1000.0).round() / 1000.0)).collect(); out.extend(a.iter().skip(3).cloned()); Value::Array(out) });
    }
    let s = v.as_str().unwrap_or("#FFFFFF");
    let byte = |i: usize| s.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok()).unwrap_or(255);
    let mut c = Color32::from_rgba_unmultiplied(byte(1), byte(3), byte(5), if s.len() > 7 { byte(7) } else { 255 });
    let r = ui.color_edit_button_srgba(&mut c);
    let mut text = s.to_string();
    let t = ui.add(TextEdit::singleline(&mut text).desired_width(84.0).font(egui::TextStyle::Monospace));
    if t.changed() && forge_core::schema::is_hex(&text) {
        return Some(json!(text));
    }
    r.changed().then(|| { let [r, g, b, a] = c.to_srgba_unmultiplied(); json!(if a == 255 { format!("#{r:02X}{g:02X}{b:02X}") } else { format!("#{r:02X}{g:02X}{b:02X}{a:02X}") }) })
}

/// Выбор из длинного списка с поиском. Список: (что вернуть, подпись, пояснение).
pub fn pick(ui: &mut Ui, salt: &str, now: &str, width: f32, list: impl FnOnce(&forge_core::Query) -> Vec<(String, String, String)>) -> Option<String> {
    let id = ui.id().with((salt, tl("выбор")));
    let b = ui.add_sized([width.max(40.0), ui.spacing().interact_size.y], egui::Button::new(say(now)).truncate());
    let mut out = b.dnd_release_payload::<String>().map(|s| s.to_string());
    egui::Popup::menu(&b).id(id).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(300.0);
        let mut q = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
        let t = ui.add(TextEdit::singleline(&mut q).hint_text(tl("🔍 поиск")).desired_width(f32::INFINITY));
        if b.clicked() { t.request_focus() }
        ui.data_mut(|d| { d.insert_temp(id, q.clone()); });
        let items = list(&forge_core::Query::new(&q));
        let enter = t.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        egui::ScrollArea::vertical().max_height(320.0).show_rows(ui, 20.0, items.len(), |ui, rows| {
            for i in rows {
                let (v, title, more) = &items[i];
                if ui.selectable_label(false, say(title)).on_hover_text(say(more)).clicked() || (enter && i == 0) { out = Some(v.clone()) }
            }
        });
        if out.is_some() { ui.data_mut(|d| d.remove::<String>(id)); ui.close() }
    });
    out
}
