//! Узлы и связи: логика игры (превращается в Python) и шейдеры (превращаются в WESL). Поле одно, различаются только наборы узлов.
use forge_core::{lang::{say, tl}};
use crate::state::{Ed, GraphView, Tab};
use crate::theme::colors;
use bevy_egui::egui::{self, Align2, Color32, DragValue, FontId, Key, Pos2, Rect, Sense, Shape, Stroke, TextEdit, Ui, epaint::CubicBezierShape, pos2, vec2};
use forge_core::Op;
use forge_runtime::visual_graph::{self, Kind};
use forge_runtime::visual_shader;
use serde_json::{Value, json};
use std::collections::HashMap;

const W: f32 = 170.0;
const LINE: f32 = 22.0;
fn tint(group: &str) -> Color32 {
    match group { "События" => Color32::from_rgb(176, 66, 60), "Порядок" => Color32::from_rgb(110, 110, 120), "Действия" => Color32::from_rgb(52, 104, 178), "Память" => Color32::from_rgb(150, 104, 40), "Результат" => Color32::from_rgb(176, 66, 60), "Откуда взять" => Color32::from_rgb(52, 104, 178), "Узоры" => Color32::from_rgb(150, 104, 40), "Счёт" | "Числа" => Color32::from_rgb(48, 128, 92), _ => Color32::from_rgb(112, 76, 156) }
}
fn has_order(k: &Kind) -> bool {
    // Порядок входит во всё, что что-то делает; события начинают сами, значения порядка не имеют.
    k.types.is_empty() && k.group != "События" && !(k.outs.len() == 1 && !k.outs[0].0.starts_with('!')) 
}

pub fn panel(ui: &mut Ui, w: &mut bevy::prelude::World, ed: &mut Ed, file: &str) {
    let shader = visual_shader::is(file);
    let kinds = if shader { visual_shader::KINDS } else { visual_graph::KINDS };
    let kind = |id: &str| kinds.iter().find(|k| k.id == id);
    let build = |g: &Value| if shader { visual_shader::to_wesl(g) } else { visual_graph::to_python(g) };
    let g = match ed.ws.doc(file) { Ok(d) => d.to_value(), Err(e) => { ui.label(say(e)); return } };
    let mut v = ed.graphs.remove(file).unwrap_or_default();
    let nodes: Vec<Value> = g["nodes"].as_array().cloned().unwrap_or_default();
    let links: Vec<[String; 4]> = g["links"].as_array().into_iter().flatten().filter_map(|l| { let a = l.as_array()?; let s = |i: usize| a.get(i).and_then(Value::as_str).map(String::from); Some([s(0)?, s(1)?, s(2)?, s(3)?]) }).collect();
    let mut ops: Vec<Op> = vec![];
    ui.horizontal(|ui| {
        ui.weak(say(file));
        match build(&g) { Ok(_) => { ui.colored_label(colors(ui).good, if shader { tl("✔ собран") } else { tl("✔ готов к запуску") }); } Err(e) => { ui.colored_label(colors(ui).bad, format!("✖ {e}")); } }
        if ui.button(tl("Показать код")).clicked() { ed.codes.entry(file.into()).or_default(); ed.filters.insert("graph", file.into()); ed.open(Tab::Code(file.into())) }
        ui.weak(tl("Правая кнопка: новый узел. Тянуть от гнезда к гнезду: связь. Delete: убрать."));
    });
    let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let c = colors(ui);
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, c.canvas);
    if r.dragged_by(egui::PointerButton::Middle) || r.dragged_by(egui::PointerButton::Secondary) || (r.dragged_by(egui::PointerButton::Primary) && v.wire.is_none()) { v.pan += r.drag_delta() }
    if r.hovered() { v.pan += ui.input(|i| i.smooth_scroll_delta) }
    let zero = rect.min + vec2(60.0, 60.0) + v.pan;
    for i in 0..(rect.width() / 24.0) as i32 + 2 { for j in 0..(rect.height() / 24.0) as i32 + 2 { p.circle_filled(rect.min + vec2(i as f32 * 24.0 + v.pan.x.rem_euclid(24.0), j as f32 * 24.0 + v.pan.y.rem_euclid(24.0)), 1.0, c.line); } }
    let mouse = ui.input(|i| i.pointer.latest_pos()).unwrap_or(rect.center());

    // Гнёзда всех узлов: сначала места, потом связи под узлами, потом сами узлы.
    let mut ports: HashMap<(String, String, bool), Pos2> = HashMap::new();
    let mut boxes = vec![];
    for (i, n) in nodes.iter().enumerate() {
        let id = n["id"].as_str().unwrap_or("").to_string();
        let k = kind(n["kind"].as_str().unwrap_or(""));
        let a = |j: usize| n["at"][j].as_f64().unwrap_or(0.0) as f32;
        let at = zero + vec2(a(0), a(1));
        let (ins, outs) = k.map_or((0, 0), |k| (k.ins.len(), k.outs.len()));
        let h = 28.0 + (ins.max(outs)) as f32 * LINE + 6.0;
        if let Some(k) = k {
            if has_order(k) { ports.insert((id.clone(), "do".into(), false), at + vec2(0.0, 13.0)); }
            for (j, x) in k.ins.iter().enumerate().filter(|(j, _)| k.types.as_bytes().get(*j) != Some(&b't')) { ports.insert((id.clone(), x.0.into(), false), at + vec2(0.0, 28.0 + (j as f32 + 0.5) * LINE)); }
            for (j, x) in k.outs.iter().enumerate() { ports.insert((id.clone(), x.0.trim_start_matches('!').into(), true), at + vec2(W, 28.0 + (j as f32 + 0.5) * LINE)); }
        }
        boxes.push((i, id, k, Rect::from_min_size(at, vec2(W, h))));
    }
    let wire = |a: Pos2, b: Pos2, order: bool| { let d = vec2(((b.x - a.x).abs() * 0.5).clamp(30.0, 160.0), 0.0); p.add(Shape::CubicBezier(CubicBezierShape::from_points_stroke([a, a + d, b - d, b], false, Color32::TRANSPARENT, Stroke::new(if order { 3.0 } else { 2.0 }, if order { c.text.gamma_multiply(0.75) } else { c.accent })))); };
    for l in &links {
        if let (Some(a), Some(b)) = (ports.get(&(l[0].clone(), l[1].clone(), true)), ports.get(&(l[2].clone(), l[3].clone(), false))) { wire(*a, *b, l[3] == "do") }
    }
    let near = |out: Option<bool>| ports.iter().filter(|x| out.is_none_or(|o| x.0.2 == o) && x.1.distance(mouse) < 11.0).min_by(|a, b| a.1.distance(mouse).total_cmp(&b.1.distance(mouse))).map(|x| x.0.clone());

    for (i, id, k, area) in &boxes {
        if !rect.intersects(*area) { continue }
        let on = v.picked.contains(id);
        let n = &nodes[*i];
        let head = Rect::from_min_size(area.min, vec2(W, 26.0));
        let b = ui.interact(*area, ui.id().with((tl("узел"), file, id)), Sense::click_and_drag());
        p.rect(*area, 6.0, c.node, Stroke::new(if on { 2.0 } else { 1.0 }, if on { c.accent } else { c.line }), egui::StrokeKind::Outside);
        p.rect_filled(head, egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, k.map_or(c.bad, |k| tint(k.group)));
        p.text(head.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, say(k.map_or(n["kind"].as_str().unwrap_or("?"), |k| k.title)), FontId::proportional(13.0), Color32::WHITE);
        if b.clicked() { if !ui.input(|i| i.modifiers.ctrl) { v.picked.clear() } v.picked.insert(id.clone()); }
        if b.drag_started() && !on { v.picked = [id.clone()].into() }
        if b.dragged() && v.wire.is_none() {
            let d = b.drag_delta();
            for (j, x) in nodes.iter().enumerate().filter(|(_, x)| v.picked.contains(x["id"].as_str().unwrap_or(""))) {
                let a = |k: usize, d: f32| ((x["at"][k].as_f64().unwrap_or(0.0) + d as f64) * 10.0).round() / 10.0;
                ops.push(Op::set(file, &format!("/nodes/{j}/at"), json!([a(0, d.x), a(1, d.y)])));
            }
        }
        let Some(k) = k else { continue };
        for (j, x) in k.ins.iter().enumerate() {
            let y = area.top() + 28.0 + j as f32 * LINE;
            let linked = links.iter().any(|l| l[2] == *id && l[3] == x.0);
            let mut left = area.left() + 12.0;
            if !x.1.is_empty() { let t = p.text(pos2(left, y + LINE / 2.0), Align2::LEFT_CENTER, say(x.1), FontId::proportional(11.5), c.text); left = t.right() + 6.0 }
            if !linked {
                let spot = Rect::from_min_max(pos2(left, y + 1.0), pos2(area.right() - if k.outs.len() > j { 34.0 } else { 8.0 }, y + LINE - 2.0));
                let now = n["values"].get(x.0).cloned();
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(spot).id_salt((file, id, x.0)));
                inner.set_clip_rect(rect);
                if let Some(new) = small(&mut inner, now.as_ref(), x.2, spot.width()) { ops.push(Op::set(file, &format!("/nodes/{i}/values/{}", x.0), new)) }
            }
        }
        for (j, x) in k.outs.iter().enumerate() { p.text(pos2(area.right() - 12.0, area.top() + 28.0 + (j as f32 + 0.5) * LINE), Align2::RIGHT_CENTER, say(x.1), FontId::proportional(11.5), c.text); }
    }
    let hot = near(None);
    for (k, at) in &ports {
        let order = k.1 == "do" || boxes.iter().find(|b| b.1 == k.0).and_then(|b| b.2).is_some_and(|x| x.outs.iter().any(|o| o.0.strip_prefix('!') == Some(k.1.as_str())));
        let size = if hot.as_ref() == Some(k) { 7.0 } else { 5.0 };
        if order { p.add(Shape::convex_polygon(vec![*at + vec2(-size * 0.7, -size), *at + vec2(size, 0.0), *at + vec2(-size * 0.7, size)], c.text, Stroke::new(1.0, c.node))); } else { p.circle(*at, size, c.accent, Stroke::new(1.0, c.node)); }
    }

    // Связи: нажатие на гнездо начинает, отпускание на другом заканчивает.
    let (down, up) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released()));
    if down && rect.contains(mouse) && let Some(k) = hot.clone() {
        v.wire = Some(k.clone());
        // Взялись за занятый вход: отцепляем.
        if !k.2 && let Some(j) = links.iter().position(|l| l[2] == k.0 && l[3] == k.1) { ops.push(Op::remove(file, &format!("/links/{j}"))); v.wire = Some((links[j][0].clone(), links[j][1].clone(), true)) }
    }
    if let Some(from) = v.wire.clone() {
        if let Some(a) = ports.get(&from) { if from.2 { wire(*a, mouse, false) } else { wire(mouse, *a, false) } }
        if up {
            if let Some(to) = near(Some(!from.2)) && to.0 != from.0 {
                let (a, b) = if from.2 { (from.clone(), to) } else { (to, from.clone()) };
                let order = |id: &str, port: &str| port == "do" || boxes.iter().find(|x| x.1 == id).and_then(|x| x.2).is_some_and(|x| x.outs.iter().any(|o| o.0.strip_prefix('!') == Some(port)));
                if order(&a.0, &a.1) == order(&b.0, &b.1) {
                    // Во вход значения и из выхода порядка идёт одна связь: старая уходит.
                    let old: Vec<usize> = links.iter().enumerate().filter(|(_, l)| if b.1 == "do" { l[0] == a.0 && l[1] == a.1 } else { l[2] == b.0 && l[3] == b.1 }).map(|x| x.0).collect();
                    old.iter().rev().for_each(|j| ops.push(Op::remove(file, &format!("/links/{j}"))));
                    ops.push(Op::set(file, "/links/-", json!([a.0, a.1, b.0, b.1])));
                } else { ed.say(tl("Порядок соединяют с порядком, значение со значением")) }
            }
            v.wire = None;
        }
    }
    if shader && let Some(t) = crate::shader_ball::show(w, ed, file, &g) {
        let side = 200.0f32.min(rect.width() * 0.4);
        let spot = Rect::from_min_size(pos2(rect.right() - side - 10.0, rect.bottom() - side - 10.0), vec2(side, side));
        p.rect(spot.expand(1.0), 6.0, c.node, Stroke::new(1.0, c.line), egui::StrokeKind::Outside);
        p.image(t, spot, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    if r.clicked() { v.picked.clear() }
    if !v.picked.is_empty() && !ui.ctx().egui_wants_keyboard_input() && rect.contains(mouse) && ui.input(|i| i.key_pressed(Key::Delete)) { remove(file, &v, &nodes, &links, &mut ops); v.picked.clear() }
    if r.secondary_clicked() { v.menu = Some(mouse) ; v.find.clear() }
    r.context_menu(|ui| {
        ui.set_width(220.0);
        ui.add(TextEdit::singleline(&mut v.find).hint_text(tl("🔍 узел"))).request_focus();
        let q = forge_core::Query::new(&v.find);
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            let mut group = "";
            for k in kinds.iter().filter(|k| q.is_empty() || q.score(&format!("{} {} {}", k.title, k.id, k.group)) > 0) {
                if k.group != group { group = k.group; ui.weak(say(group)); }
                if ui.button(say(k.title)).clicked() {
                    let at = v.menu.unwrap_or(mouse) - zero;
                    let id = (1..).map(|n| if n == 1 { k.id.to_string() } else { format!("{}-{n}", k.id) }).find(|i| nodes.iter().all(|n| n["id"] != **i)).unwrap();
                    ops.push(Op::set(file, "/nodes/-", json!({ "id": id, "kind": k.id, "at": [at.x.round(), at.y.round()] })));
                    v.picked = [id].into();
                    ui.close();
                }
            }
        });
    });
    ed.graphs.insert(file.into(), v);
    ed.edit(tl("Граф"), ops);
}
fn remove(file: &str, v: &GraphView, nodes: &[Value], links: &[[String; 4]], ops: &mut Vec<Op>) {
    for (j, _) in links.iter().enumerate().rev().filter(|(_, l)| v.picked.contains(&l[0]) || v.picked.contains(&l[2])) { ops.push(Op::remove(file, &format!("/links/{j}"))) }
    for (j, _) in nodes.iter().enumerate().rev().filter(|(_, n)| v.picked.contains(n["id"].as_str().unwrap_or(""))) { ops.push(Op::remove(file, &format!("/nodes/{j}"))) }
}
/// Значение прямо в узле: число, текст, да или нет, вектор.
fn small(ui: &mut Ui, now: Option<&Value>, by: &str, w: f32) -> Option<Value> {
    let text_type = by.starts_with('"');
    ui.spacing_mut().interact_size.y = 18.0;
    // Цвет: образец, по нажатию палитра.
    if let Some(by) = by.strip_prefix("color(").filter(|_| now.is_none_or(|v| v.is_string())) {
        let mut c = Color32::from_hex(now.and_then(Value::as_str).unwrap_or(by.trim_end_matches(')'))).unwrap_or(Color32::GRAY);
        ui.spacing_mut().interact_size.x = w.min(60.0);
        return egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque).changed().then(|| json!(format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())));
    }
    if by == "?" { ui.weak(tl("само")); return None }
    match now {
        Some(Value::Bool(b)) => { let mut b = *b; return ui.checkbox(&mut b, "").changed().then(|| json!(b)) }
        None if by == "true" || by == "false" => { let mut b = by == "true"; return ui.checkbox(&mut b, "").changed().then(|| json!(b)) }
        Some(Value::Array(a)) => return ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let mut a: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
            let n = a.len().max(1) as f32;
            a.iter_mut().fold(false, |h, x| h | ui.add_sized([w / n - 3.0, 17.0], DragValue::new(x).speed(0.05).max_decimals(2)).changed()).then(|| json!(a))
        }).inner,
        _ => {}
    }
    if let Some(v) = by.strip_prefix("vec(").filter(|_| now.is_none()) {
        let a: Vec<f64> = v.trim_end_matches(')').split(',').filter_map(|x| x.trim().parse().ok()).collect();
        return small(ui, Some(&json!(a)), "", w).filter(|n| *n != json!(a));
    }
    let number = now.and_then(Value::as_f64).or_else(|| if now.is_none() { by.parse().ok() } else { None });
    if let Some(mut n) = number.filter(|_| !text_type) { return ui.add_sized([w.min(70.0), 17.0], DragValue::new(&mut n).speed(0.05).max_decimals(3)).changed().then(|| json!(n)) }
    let mut s = now.map_or_else(|| by.trim_matches('"').to_string(), |v| v.as_str().map_or_else(|| v.to_string(), Into::into));
    ui.add_sized([w, 17.0], TextEdit::singleline(&mut s).margin(vec2(3.0, 1.0)).font(FontId::proportional(11.5))).changed().then(|| json!(s))
}
