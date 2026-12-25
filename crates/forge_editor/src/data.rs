//! Данные игры: таблицы, карточки, карта со связями и страница одной записи.
use forge_core::{lang::{say, tl}, tf};
use crate::fields::{Form, Go};
use crate::state::{Ed, Pick, Tab, TableView};
use crate::theme::colors;
use bevy_egui::egui::{self, Align2, Color32, CollapsingHeader, FontId, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, vec2};
use egui_extras::{Column, TableBuilder};
use forge_core::doc::join;
use forge_core::project::Collection;
use forge_core::{Field, Op, Query, Type};
use serde_json::{Value, json};

/// Все таблицы по группам: главное меню данных.
pub fn index(ui: &mut Ui, ed: &mut Ed) {
    let tables = ed.ws.project.data.clone();
    if tables.is_empty() {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| { ui.heading(tl("Таблиц пока нет")); ui.label(tl("Опишите файл с данными в настройках проекта, раздел data, и здесь появится удобное меню.")); if ui.button(tl("Открыть настройки")).clicked() { ed.open(Tab::Settings) } });
        return;
    }
    ed.check_all();
    let mut groups: Vec<String> = vec![];
    for c in &tables { if !groups.contains(&c.group) { groups.push(c.group.clone()) } }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for g in groups {
            ui.add_space(6.0);
            ui.label(RichText::new(say(if g.is_empty() { tl("Прочее") } else { &g })).strong().size(15.0));
            ui.horizontal_wrapped(|ui| for c in tables.iter().filter(|c| c.group == g) {
                let n = ed.ws.rows(c).len();
                let bad = ed.problems.iter().filter(|p| p.file == c.file && (c.at.is_empty() || p.path.starts_with(&c.at))).count();
                let (rect, r) = ui.allocate_exact_size(vec2(214.0, 66.0), Sense::click());
                let v = ui.style().interact(&r);
                ui.painter().rect(rect, 6.0, v.bg_fill, v.bg_stroke, egui::StrokeKind::Inside);
                let p = ui.painter_at(rect.shrink(8.0));
                p.text(rect.min + vec2(10.0, 9.0), Align2::LEFT_TOP, say(format!("{} {}", c.icon, c.title)), FontId::proportional(14.0), v.text_color());
                p.text(rect.min + vec2(10.0, 32.0), Align2::LEFT_TOP, say(if c.view == "form" { tl("настройки").into() } else { tf!("записей: {n}") }), FontId::proportional(11.5), ui.visuals().weak_text_color());
                if bad > 0 { p.text(rect.right_top() + vec2(-10.0, 9.0), Align2::RIGHT_TOP, say(format!("⚠ {bad}")), FontId::proportional(12.0), colors(ui).warn); }
                if r.on_hover_text(say(&c.about)).clicked() { ed.open(Tab::Table(c.id.clone())) }
            });
        }
    });
}

pub fn table(ui: &mut Ui, ed: &mut Ed, id: &str) {
    let Some(c) = ed.ws.project.collection(id).cloned() else { ui.label(tl("Такой таблицы нет")); return };
    let mut v = ed.tables.remove(id).unwrap_or_default();
    if v.view.is_empty() { v.view = if c.view.is_empty() { "table".into() } else { c.view.clone() } }
    let whole = ed.ws.doc(&c.file).ok().and_then(|d| d.get(&c.at));
    let Some(whole) = whole else {
        ui.label(tf!("{} не читается", c.file));
        if ui.button(tl("Открыть как текст")).clicked() { ed.codes.entry(c.file.clone()).or_default(); ed.open(Tab::Code(c.file.clone())) }
        return;
    };
    if v.view == "form" {
        let names = ed.names();
        let mut form = Form::new(&c.file, &names);
        ui.horizontal(|ui| { ui.heading(say(format!("{} {}", c.icon, c.title))); ui.weak(say(&c.about)); });
        ui.add(TextEdit::singleline(&mut v.filter).hint_text(tl("🔍 настройка")));
        form.filter = v.filter.clone();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| form.object(ui, &c.at, &c.fields, &whole));
        finish(ed, form.ops, form.go, &c.title);
        ed.tables.insert(id.into(), v);
        return;
    }
    let q = Query::new(&v.filter);
    let mut rows: Vec<(String, String, String, Value)> = ed.ws.rows(&c).into_iter().filter_map(|(id, label, path)| {
        let key = path.strip_prefix(&c.at).unwrap_or(&path);
        let x = forge_core::doc::split(key).into_iter().try_fold(&whole, |v, k| match v { Value::Array(a) => a.get(k.parse::<usize>().ok()?), Value::Object(m) => m.get(&k), _ => None })?.clone();
        Some((id, label, path, x))
    }).filter(|(id, label, _, x)| match &q.compare {
        Some((k, s, n)) => x.as_object().into_iter().flatten().any(|(key, v)| { let t = c.fields.iter().find(|f| f.key == *key).map_or("", |f| f.name()); Query::new(k).score(&format!("{t} {key}")) > 0 && v.as_f64().is_some_and(|v| match s { '>' => v > *n, '<' => v < *n, _ => v == *n }) }),
        None => q.is_empty() || q.score(&format!("{label} {id}")) > 0 || q.score(&x.to_string()) > 0,
    }).collect();
    if let Some((k, down)) = &v.sort {
        rows.sort_by(|a, b| { let o = order(a.3.get(k).unwrap_or(&json!(a.0)), b.3.get(k).unwrap_or(&json!(b.0))); if *down { o.reverse() } else { o } });
    }
    ui.horizontal(|ui| {
        ui.strong(say(format!("{} {}", c.icon, c.title))).on_hover_text(say(&c.about));
        ui.weak(say(format!("{}", rows.len())));
        ui.add(TextEdit::singleline(&mut v.filter).hint_text(tl("🔍 имя, значение или hp>500")).desired_width(220.0));
        if ui.button(tl("➕ Новая")).clicked() { ed.new_record(id, None, None) }
        let here = matches!(&ed.pick, Pick::Record(t, _) if t == id);
        if ui.add_enabled(here, egui::Button::new(tl("📋 Копия"))).clicked() { ed.copy_picked() }
        if ui.add_enabled(here, egui::Button::new(tl("✖ Удалить"))).clicked() { ed.delete_picked() }
        let mut views = vec![("table", tl("Таблица")), ("cards", tl("Карточки"))];
        if !c.place.is_empty() { views.push(("graph", tl("Карта"))) }
        for (k, n) in views { ui.selectable_value(&mut v.view, k.into(), say(n)); }
        for (p, title) in ed.plugins.for_table(id) { if ui.button(say(format!("⚙ {title}"))).clicked() { ed.open(Tab::Plugin(p)) } }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| if ui.small_button(say(&c.file)).on_hover_text(tl("Открыть файл как текст")).clicked() { ed.codes.entry(c.file.clone()).or_default(); ed.open(Tab::Code(c.file.clone())) });
    });
    match v.view.as_str() {
        "cards" => cards(ui, ed, &c, &rows),
        "graph" => map(ui, ed, &c, &rows, &mut v),
        _ => grid(ui, ed, &c, &rows, &mut v),
    }
    ed.tables.insert(id.into(), v);
}
fn finish(ed: &mut Ed, ops: Vec<Op>, go: Option<Go>, title: &str) {
    ed.edit(title, ops);
    if let Some(g) = go { ed.go(g) }
}
fn order(a: &Value, b: &Value) -> std::cmp::Ordering {
    match (a.as_f64(), b.as_f64()) { (Some(a), Some(b)) => a.total_cmp(&b), _ => a.as_str().map_or_else(|| a.to_string(), Into::into).cmp(&b.as_str().map_or_else(|| b.to_string(), Into::into)) }
}
type Row = (String, String, String, Value);

fn grid(ui: &mut Ui, ed: &mut Ed, c: &Collection, rows: &[Row], v: &mut TableView) {
    // В столбцы идёт только то, что помещается в ячейку. Остальное в «Свойствах».
    let mut cols: Vec<Field> = c.fields.iter().filter(|f| !matches!(f.kind, Type::Object | Type::List | Type::Map | Type::Any) && f.key != c.key).cloned().collect();
    if c.fields.is_empty() && let Some(r) = rows.first() { cols = r.3.as_object().into_iter().flatten().filter(|(k, x)| !x.is_array() && !x.is_object() && **k != c.key).map(|(k, x)| Field::infer(k, x)).collect() }
    let names = ed.names();
    let mut form = Form::new(&c.file, &names);
    let picked = if let Pick::Record(t, id) = &ed.pick && *t == c.id { Some(id.clone()) } else { None };
    if v.marked.len() > 1 { ui.weak(tf!("Отмечено строк: {}. Действия в заголовке столбца меняют только их.", v.marked.len())); }
    let mut math: Option<(String, char, f64)> = None;
    let mut choose = None;
    ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
        let mut b = TableBuilder::new(ui).striped(true).resizable(true).sense(Sense::click()).column(Column::initial(130.0).at_least(60.0).clip(true));
        for f in &cols {
            let w = match f.kind { Type::Bool => 60.0, Type::Int | Type::Float => 92.0, Type::Vector => 190.0, Type::Color => 150.0, Type::Long => 260.0, _ => 140.0 };
            b = b.column(Column::initial(w).at_least(44.0).clip(true));
        }
        b.header(24.0, |mut h| {
            let mut head = |ui: &mut Ui, key: &str, title: &str, f: Option<&Field>| {
                let arrow = match &v.sort { Some((k, d)) if k == key => if *d { " ⏷" } else { " ⏶" }, _ => "" };
                let r = ui.add(egui::Label::new(RichText::new(say(format!("{title}{arrow}"))).strong()).truncate().sense(Sense::click()));
                let r = if let Some(f) = f { r.on_hover_text(say(format!("{}\n{}", f.help, f.key))) } else { r };
                if r.clicked() { v.sort = match v.sort.take() { Some((k, false)) if k == key => Some((k, true)), Some((k, true)) if k == key => None, _ => Some((key.into(), false)) } }
                if let Some(f) = f && matches!(f.kind, Type::Int | Type::Float) {
                    r.context_menu(|ui| {
                        ui.label(tl("Изменить весь столбец"));
                        ui.add(TextEdit::singleline(&mut v.math).hint_text(tl("число")).desired_width(120.0));
                        let n = v.math.replace(',', ".").trim().parse::<f64>().ok();
                        for (s, t) in [('*', tl("умножить на")), ('+', tl("прибавить")), ('=', tl("поставить всем")), ('%', tl("изменить на %"))] { if ui.add_enabled(n.is_some(), egui::Button::new(say(t))).clicked() { math = Some((key.into(), s, n.unwrap())); ui.close() } }
                    });
                }
            };
            h.col(|ui| head(ui, &c.key, if c.key.is_empty() { "id" } else { "id" }, None));
            for f in &cols { h.col(|ui| head(ui, &f.key, f.name(), Some(f))); }
        }).body(|b| b.rows(26.0, rows.len(), |mut row| {
            let (id, _, path, x) = &rows[row.index()];
            row.set_selected(picked.as_deref() == Some(id) || v.marked.contains(id));
            row.col(|ui| { ui.add(egui::Label::new(RichText::new(say(id)).monospace()).truncate()); });
            for f in &cols {
                row.col(|ui| {
                    let at = join(path, &f.key);
                    let blank = f.blank();
                    let now = x.get(&f.key);
                    ui.push_id(&at, |ui| if let Some(n) = form.value(ui, &at, f, now.unwrap_or(&blank)) { form.ops.push(Op::set(&c.file, &at, n)) });
                });
            }
            let r = row.response();
            if r.clicked() { choose = Some((id.clone(), r.ctx.input(|i| i.modifiers.ctrl))) }
        }));
    });
    if let Some((id, more)) = choose {
        if !more { v.marked.clear() }
        if !v.marked.insert(id.clone()) { v.marked.remove(&id); }
        ed.pick = Pick::Record(c.id.clone(), id);
        ed.seen = if ed.want_preview { 0 } else { ed.seen };
    }
    if let Some((key, sign, n)) = math {
        let f = cols.iter().find(|f| f.key == key).unwrap();
        for (_, _, path, x) in rows.iter().filter(|r| v.marked.len() < 2 || v.marked.contains(&r.0)) {
            let Some(old) = x.get(&key).and_then(Value::as_f64) else { continue };
            let new = match sign { '*' => old * n, '+' => old + n, '%' => old * (1.0 + n / 100.0), _ => n }.clamp(f.min.unwrap_or(f64::MIN), f.max.unwrap_or(f64::MAX));
            form.ops.push(Op::set(&c.file, &join(path, &key), if f.kind == Type::Int { json!(new.round() as i64) } else { json!((new * 1e4).round() / 1e4) }));
        }
    }
    finish(ed, form.ops, form.go, &c.title);
}

fn cards(ui: &mut Ui, ed: &mut Ed, c: &Collection, rows: &[Row]) {
    let short: Vec<&Field> = c.fields.iter().filter(|f| matches!(f.kind, Type::Int | Type::Float | Type::Choice | Type::Bool)).take(4).collect();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| ui.horizontal_wrapped(|ui| for (id, label, _, x) in rows {
        let on = ed.pick == Pick::Record(c.id.clone(), id.clone());
        let (rect, r) = ui.allocate_exact_size(vec2(200.0, 108.0), Sense::click());
        let s = ui.style().interact_selectable(&r, on);
        ui.painter().rect(rect, 6.0, s.bg_fill, s.bg_stroke, egui::StrokeKind::Inside);
        let p = ui.painter_at(rect.shrink(6.0));
        p.text(rect.min + vec2(10.0, 8.0), Align2::LEFT_TOP, say(label), FontId::proportional(14.0), s.text_color());
        p.text(rect.min + vec2(10.0, 27.0), Align2::LEFT_TOP, say(id), FontId::monospace(10.5), s.text_color().gamma_multiply(0.7));
        for (i, f) in short.iter().enumerate() {
            let v = x.get(&f.key).map_or("—".into(), |v| v.as_str().map_or_else(|| v.to_string(), Into::into));
            p.text(rect.min + vec2(10.0, 44.0 + i as f32 * 14.0), Align2::LEFT_TOP, say(format!("{}: {v}", f.name())), FontId::proportional(11.5), s.text_color());
        }
        if r.clicked() { ed.pick = Pick::Record(c.id.clone(), id.clone()); ed.seen = 0 }
    }));
}

/// Карта: точки записей и связи между ними. Точки таскают мышью, Shift протягивает связь.
fn map(ui: &mut Ui, ed: &mut Ed, c: &Collection, rows: &[Row], v: &mut TableView) {
    let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let p = ui.painter_at(rect);
    let k = colors(ui);
    p.rect_filled(rect, 0.0, k.canvas);
    // Верх карты: большие y, как на карте в самой игре.
    let at = |x: &Value| x.get(&c.place).and_then(Value::as_array).filter(|a| a.len() >= 2).map(|a| vec2(a[0].as_f64().unwrap_or(0.0) as f32, -a[1].as_f64().unwrap_or(0.0) as f32));
    if v.zoom == 0.0 {
        // Первый раз показываем всю карту.
        let all: Vec<_> = rows.iter().filter_map(|r| at(&r.3)).collect();
        let (min, max) = all.iter().fold((vec2(f32::MAX, f32::MAX), vec2(f32::MIN, f32::MIN)), |(a, b), p| (a.min(*p), b.max(*p)));
        if all.is_empty() { v.zoom = 1.0 } else { let s = (max - min).max(vec2(1.0, 1.0)); v.zoom = ((rect.width() - 160.0) / s.x).min((rect.height() - 120.0) / s.y).clamp(0.001, 200.0); v.pan = -(min + max) * 0.5 * v.zoom }
    }
    let mouse = ui.input(|i| i.pointer.latest_pos()).unwrap_or(rect.center());
    if r.hovered() {
        let s = ui.input(|i| i.smooth_scroll_delta.y);
        if s != 0.0 { let f = (s * 0.002).exp(); let m = mouse - rect.center(); v.pan = m - (m - v.pan) * f; v.zoom = (v.zoom * f).clamp(0.0005, 1000.0) }
    }
    if r.dragged_by(egui::PointerButton::Middle) || r.dragged_by(egui::PointerButton::Secondary) { v.pan += r.drag_delta() }
    let (zoom, pan) = (v.zoom, v.pan);
    let screen = |w: egui::Vec2| rect.center() + pan + w * zoom;
    let world = |s: egui::Pos2| (s - rect.center() - pan) / zoom;
    let spots: Vec<(usize, egui::Pos2)> = rows.iter().enumerate().filter_map(|(i, r)| Some((i, screen(at(&r.3)?)))).collect();
    let spot = |id: &str| spots.iter().find(|s| rows[s.0].0 == id).map(|s| s.1);
    let links = |x: &Value| -> Vec<String> { x.get(&c.links).and_then(Value::as_array).into_iter().flatten().filter_map(|l| l.as_str().map(Into::into)).collect() };
    for (i, a) in &spots {
        for l in links(&rows[*i].3) {
            let Some(b) = spot(&l) else { continue };
            // Связь в одну сторону рисуем со стрелкой: чаще всего это ошибка.
            let back = rows.iter().find(|r| r.0 == l).is_some_and(|r| links(&r.3).contains(&rows[*i].0));
            p.line_segment([*a, b], Stroke::new(1.6, if back { k.text.gamma_multiply(0.4) } else { k.warn }));
            if !back { p.arrow(*a, (b - *a) * 0.55, Stroke::new(1.6, k.warn)); }
        }
    }
    let over = spots.iter().filter(|s| s.1.distance(mouse) < 15.0 && r.hovered()).min_by(|a, b| a.1.distance(mouse).total_cmp(&b.1.distance(mouse))).map(|s| s.0);
    let picked = if let Pick::Record(t, id) = &ed.pick && *t == c.id { Some(id.clone()) } else { None };
    for (i, s) in &spots {
        let (id, label, _, x) = &rows[*i];
        let color = paint(x.get(&c.color), k.accent);
        let on = picked.as_deref() == Some(id);
        p.circle(*s, if on || over == Some(*i) { 11.0 } else { 8.0 }, color, Stroke::new(if on { 3.0 } else { 1.0 }, if on { k.text } else { Color32::from_black_alpha(90) }));
        p.text(*s + vec2(0.0, 14.0), Align2::CENTER_TOP, say(label), FontId::proportional(if on { 14.0 } else { 12.0 }), k.text);
    }
    let mut ops = vec![];
    let shift = ui.input(|i| i.modifiers.shift);
    if r.drag_started_by(egui::PointerButton::Primary) {
        let press = ui.input(|i| i.pointer.press_origin()).unwrap_or(mouse);
        let from = spots.iter().find(|s| s.1.distance(press) < 15.0).map(|s| rows[s.0].0.clone());
        if let Some(id) = from { v.link = Some(if shift { format!(">{id}") } else { id.clone() }); ed.pick = Pick::Record(c.id.clone(), id) } else { v.link = None }
    }
    if let Some(l) = v.link.clone() {
        if let Some(from) = l.strip_prefix('>') {
            if let Some(a) = spot(from) { p.line_segment([a, mouse], Stroke::new(2.0, k.good)); }
            if r.drag_stopped() && let Some(to) = over.map(|i| rows[i].0.clone()).filter(|t| t != from) && !c.links.is_empty() {
                // Протянули ещё раз: связь убирается. Меняем обе стороны.
                let has = rows.iter().any(|r| (r.0 == from && links(&r.3).contains(&to)) || (r.0 == to && links(&r.3).iter().any(|x| x == from)));
                for (me, other) in [(from, to.as_str()), (to.as_str(), from)] {
                    let row = rows.iter().find(|r| r.0 == me).unwrap();
                    let mut all = links(&row.3);
                    all.retain(|x| x != other);
                    if !has { all.push(other.into()) }
                    ops.push(Op::set(&c.file, &join(&row.2, &c.links), json!(all)));
                }
            }
        } else if r.dragged_by(egui::PointerButton::Primary) && let Some(row) = rows.iter().find(|r| r.0 == l) {
            let w = world(mouse);
            // Точность такая, чтобы шаг был меньше точки экрана.
            let q = 10f32.powf((1.0 / zoom).log10().floor()).min(1.0);
            let n = |x: f32| { let x = ((x / q).round() * q) as f64; if q >= 1.0 { json!(x as i64) } else { json!((x * 1e4).round() / 1e4) } };
            let mut place = vec![n(w.x), n(-w.y)];
            place.extend(row.3[&c.place].as_array().into_iter().flatten().skip(2).cloned());
            ops.push(Op::set(&c.file, &join(&row.2, &c.place), json!(place)));
        }
        if r.drag_stopped() { v.link = None }
    } else if r.dragged_by(egui::PointerButton::Primary) {
        v.pan += r.drag_delta();
    }
    if r.clicked() {
        ed.pick = over.map_or(Pick::None, |i| Pick::Record(c.id.clone(), rows[i].0.clone()));
        if ed.want_preview { ed.seen = 0 }
    }
    if r.double_clicked() && over.is_none() { let w = world(mouse); ed.new_record(&c.id, None, Some([w.x as f64, -w.y as f64])) }
    p.text(rect.left_bottom() + vec2(10.0, -8.0), Align2::LEFT_BOTTOM, tl("Тащить точку: место.  Shift и тащить: связь.  Двойной щелчок: новая запись.  Колесо: масштаб."), FontId::proportional(11.5), k.text.gamma_multiply(0.6));
    ed.edit(&tf!("Карта: {}", c.title), ops);
}
fn paint(v: Option<&Value>, plain: Color32) -> Color32 {
    match v {
        // 0 красный, 1 зелёный: как безопасность или полезность.
        Some(Value::Number(n)) => { let t = (n.as_f64().unwrap_or(0.0) as f32).clamp(0.0, 1.0); egui::ecolor::Hsva::new(t * 0.38, 0.72, 0.86, 1.0).into() }
        Some(Value::Bool(b)) => if *b { Color32::from_rgb(90, 190, 110) } else { Color32::from_rgb(220, 90, 80) },
        Some(Value::String(s)) if forge_core::schema::is_hex(s) => Color32::from_hex(s).unwrap_or(plain),
        Some(Value::String(s)) => egui::ecolor::Hsva::new(s.bytes().fold(7u32, |h, b| h.wrapping_mul(31) + b as u32) as f32 % 360.0 / 360.0, 0.6, 0.85, 1.0).into(),
        _ => plain,
    }
}

/// Страница записи в «Свойствах».
pub fn record(ui: &mut Ui, ed: &mut Ed, table: &str, id: &str) {
    let Some(c) = ed.ws.project.collection(table).cloned() else { return };
    let Some((_, label, path)) = ed.ws.rows(&c).into_iter().find(|r| r.0 == id) else { ui.weak(tl("Записи больше нет")); return };
    let Some(v) = ed.ws.doc(&c.file).ok().and_then(|d| d.get(&path)) else { return };
    ui.heading(say(&label));
    ui.horizontal(|ui| {
        ui.weak(say(&c.title));
        let key = ui.id().with(("id", table, id));
        let mut s = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| id.into());
        if ui.add(TextEdit::singleline(&mut s).font(egui::TextStyle::Monospace).desired_width(130.0)).on_hover_text(tl("id записи. При смене меняются и все ссылки на неё.")).changed() { ui.data_mut(|d| { d.insert_temp(key, s.clone()); }) }
        if s != id && ui.button(tl("Переименовать")).clicked() {
            let r = ed.ws.rename_id(table, id, s.trim());
            if let Some(n) = ed.check(r) { ed.pick = Pick::Record(table.into(), s.trim().into()); ed.say(tf!("Ссылок исправлено: {n}")) }
            ui.data_mut(|d| d.remove::<String>(key));
        }
        if !c.model.is_empty() || ed.plugins.can_preview(table) {
            if ui.toggle_value(&mut ed.want_preview, tl("👁 в 3D")).changed() { ed.preview = None; ed.seen = 0; if ed.want_preview { ed.open(Tab::Scene) } }
        }
    });
    if ed.want_preview && ed.preview.as_ref().is_none_or(|p| p.0 != table || p.1 != id) { ed.seen = 0 }
    let names = ed.names();
    let mut form = Form::new(&c.file, &names);
    let f = ed.filters.entry("props").or_default();
    ui.add(TextEdit::singleline(f).hint_text(tl("🔍 свойство")).desired_width(f32::INFINITY));
    form.filter = f.clone();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let fields: Vec<Field> = c.fields.iter().filter(|f| f.key != c.key).cloned().collect();
        let mut shown = v.clone();
        if let Some(m) = shown.as_object_mut() { m.shift_remove(&c.key); }
        form.object(ui, &path, &fields, &shown);
        // Та же запись в соседних таблицах: небо сектора рядом с самим сектором.
        for o in ed.ws.project.data.clone().iter().filter(|o| o.same == table || (!c.same.is_empty() && (o.id == c.same || o.same == c.same) && o.id != c.id)) {
            CollapsingHeader::new(RichText::new(say(format!("{} {}", o.icon, o.title))).strong()).default_open(true).show(ui, |ui| {
                match ed.ws.rows(o).into_iter().find(|r| r.0 == id) {
                    Some((_, _, p)) => if let Some(x) = ed.ws.doc(&o.file).ok().and_then(|d| d.get(&p)) {
                        let mut f = Form::new(&o.file, &names);
                        f.filter = form.filter.clone();
                        f.object(ui, &p, &o.fields.iter().filter(|f| f.key != o.key).cloned().collect::<Vec<_>>(), &x);
                        form.ops.append(&mut f.ops);
                        if f.go.is_some() { form.go = f.go }
                    },
                    None => if o.key.is_empty() && ui.button(tl("Создать")).clicked() { form.ops.push(Op::set(&o.file, &join(&o.at, id), Value::Object(o.fields.iter().map(|f| (f.key.clone(), f.blank())).collect()))) },
                }
            });
        }
        ui.separator();
        let uses = ed.ws.usages(table, id);
        CollapsingHeader::new(tf!("Где используется ({})", uses.len())).show(ui, |ui| for (file, at, _) in uses {
            let owner = at.rsplit_once('/').map_or("", |x| x.0).trim_start_matches('/').to_string();
            if ui.link(say(format!("{file}  {owner}"))).clicked() { ed.jump(&file, &at) }
        });
    });
    finish(ed, form.ops, form.go, &format!("{label}"));
}
