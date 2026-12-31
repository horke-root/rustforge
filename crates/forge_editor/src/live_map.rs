//! Живая таблица картой: точки, связи и всё об одной точке. Что за точки, знает только сервер.
use crate::live::{Want, show};
use crate::state::Ed;
use crate::theme::colors;
use bevy_egui::egui::{self, Align2, Color32, FontId, RichText, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2};
use forge_core::{lang::{say, tl}, tf};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};

pub struct MapView {
    pub list: bool,
    /// Точек экрана на единицу карты; 0: ещё не вписывали.
    zoom: f32,
    mid: [f32; 2],
    pick: String,
    pub look: Value,
}
impl Default for MapView {
    fn default() -> Self { MapView { list: false, zoom: 0.0, mid: [0.0; 2], pick: String::new(), look: Value::Null } }
}

struct Dot<'a> { id: &'a str, at: [f32; 2], row: &'a Value }

fn dots<'a>(rows: &'a [Value], at: &str) -> Vec<Dot<'a>> {
    rows.iter().filter_map(|r| { let p = r[at].as_array()?; Some(Dot { id: r["id"].as_str()?, at: [p.first()?.as_f64()? as f32, p.get(1)?.as_f64()? as f32], row: r }) }).collect()
}
/// Середина и размах всех точек: по ним карта вписывается в окно.
fn frame(all: &[Dot]) -> ([f32; 2], [f32; 2]) {
    let edge = |i: usize| all.iter().fold((f32::MAX, f32::MIN), |(a, b), d| (a.min(d.at[i]), b.max(d.at[i])));
    let (x, y) = (edge(0), edge(1));
    ([(x.0 + x.1) / 2.0, (y.0 + y.1) / 2.0], [(x.1 - x.0).max(1.0), (y.1 - y.0).max(1.0)])
}
const TINTS: [Color32; 6] = [Color32::from_rgb(76, 146, 232), Color32::from_rgb(82, 176, 106), Color32::from_rgb(222, 152, 58), Color32::from_rgb(190, 96, 190), Color32::from_rgb(214, 88, 80), Color32::from_rgb(70, 178, 186)];

pub fn panel(ui: &mut Ui, ed: &mut Ed, t: &Value) {
    let f = |k: &str| t["map"][k].as_str().unwrap_or("").to_string();
    let (at, links, label, color) = (f("at"), f("links"), f("label"), f("color"));
    let rows = ed.live.rows["rows"].as_array().cloned().unwrap_or_default();
    let all = dots(&rows, &at);
    if all.is_empty() { ui.weak(tl("Точек пока нет.")); return }
    if !ed.live.map.pick.is_empty() {
        if ed.live.due("look", 2.0) { let q = json!({ "op": "look", "table": ed.live.table, "id": ed.live.map.pick }); ed.live.send(Want::Look, q) }
        egui::Panel::right(tl("точка-карты")).resizable(true).default_size(330.0).show(ui, |ui| {
            if ui.button(tl("✖ Закрыть")).clicked() { ed.live.map.pick.clear(); ed.live.map.look = Value::Null }
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| tree(ui, &ed.live.map.look, t, "look"));
        });
    }
    let kinds: Vec<String> = all.iter().map(|d| show(&d.row[&color])).filter(|s| !s.is_empty()).collect::<BTreeSet<_>>().into_iter().collect();
    let tint = |d: &Dot| kinds.iter().position(|k| *k == show(&d.row[&color])).map_or(TINTS[0], |i| TINTS[i % TINTS.len()]);
    ui.horizontal_wrapped(|ui| {
        if ui.button(tl("Вся карта")).clicked() { ed.live.map.zoom = 0.0 }
        for (i, k) in kinds.iter().enumerate() { ui.colored_label(TINTS[i % TINTS.len()], "●"); ui.label(say(k)); }
    });
    let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let (c, v) = (colors(ui), &mut ed.live.map);
    if v.zoom <= 0.0 {
        let (mid, size) = frame(&all);
        (v.mid, v.zoom) = (mid, ((rect.width() - 80.0) / size[0]).min((rect.height() - 60.0) / size[1]).clamp(2.0, 220.0));
    }
    if r.dragged() { v.mid[0] -= r.drag_delta().x / v.zoom; v.mid[1] += r.drag_delta().y / v.zoom }
    let wheel = ui.input(|i| i.smooth_scroll_delta.y);
    if r.hovered() && wheel != 0.0 { v.zoom = (v.zoom * (wheel * 0.004).exp()).clamp(2.0, 600.0) }
    let to = |a: [f32; 2]| rect.center() + vec2((a[0] - v.mid[0]) * v.zoom, -(a[1] - v.mid[1]) * v.zoom);
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, c.canvas);
    let by: HashMap<&str, [f32; 2]> = all.iter().map(|d| (d.id, d.at)).collect();
    for d in &all {
        for o in d.row[&links].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|o| d.id < *o) {
            if let Some(b) = by.get(o) { p.line_segment([to(d.at), to(*b)], Stroke::new(1.4, c.text.gamma_multiply(0.35))); }
        }
    }
    let mouse = r.hover_pos();
    let near = mouse.and_then(|m| all.iter().map(|d| (d, to(d.at).distance(m))).filter(|x| x.1 < 14.0).min_by(|a, b| a.1.total_cmp(&b.1))).map(|x| x.0);
    for d in &all {
        let at = to(d.at);
        if !rect.expand(20.0).contains(at) { continue }
        let on = v.pick == d.id;
        p.circle(at, if on { 8.0 } else { 6.0 }, tint(d), Stroke::new(if on { 2.0 } else { 1.0 }, if on { c.accent } else { c.node }));
        // Издалека подписи слились бы в кашу.
        if v.zoom > 70.0 || on || near.is_some_and(|n| n.id == d.id) { p.text(pos2(at.x, at.y + 10.0), Align2::CENTER_TOP, say(show(&d.row[&label])), FontId::proportional(12.0), c.text); }
    }
    let picked = near.map(|d| (d.id.to_string(), d.row.clone()));
    if r.clicked() && let Some((id, _)) = &picked { v.pick = id.clone(); v.look = Value::Null; ed.live.again("look") }
    if let Some((_, row)) = picked { r.on_hover_ui_at_pointer(|ui| for col in t["columns"].as_array().into_iter().flatten() { let x = show(&row[col["key"].as_str().unwrap_or("")]); if !x.is_empty() { ui.label(say(format!("{}: {x}", show(&col["title"])))); } }); }
}

/// Подробности сервер присылает как есть: списки раскрываются, известные поля подписаны именами столбцов.
fn tree(ui: &mut Ui, v: &Value, t: &Value, id: &str) {
    let Some(o) = v.as_object() else { ui.weak(tl("Спрашиваю сервер…")); return };
    let name = |k: &str| t["columns"].as_array().into_iter().flatten().find(|c| c["key"] == k).map_or_else(|| k.to_string(), |c| show(&c["title"]));
    ui.spacing_mut().item_spacing = Vec2::new(6.0, 3.0);
    for (k, x) in o {
        match x {
            Value::Array(a) if a.iter().all(|i| !i.is_number()) => { egui::CollapsingHeader::new(say(tf!("{} ({})", name(k), a.len()))).id_salt((id, k)).default_open(a.len() < 12).show(ui, |ui| for (i, y) in a.iter().enumerate() {
                if y.is_object() { ui.push_id(i, |ui| ui.group(|ui| tree(ui, y, t, k))); } else { ui.label(say(show(y))); }
            }); }
            Value::Null => {}
            _ => { let s = x.as_array().map_or_else(|| show(x), |a| a.iter().map(show).collect::<Vec<_>>().join("  ")); if !s.is_empty() { ui.horizontal_wrapped(|ui| { ui.weak(say(name(k))); ui.label(RichText::new(say(s)).strong()); }); } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn map_fits_every_point_and_skips_broken_rows() {
        let rows = vec![json!({ "id": "a", "map": [0, 0] }), json!({ "id": "b", "map": [4, -2] }), json!({ "id": "c" }), json!({ "id": "d", "map": ["x", 1] })];
        let all = dots(&rows, "map");
        assert_eq!(all.len(), 2);
        assert_eq!(frame(&all), ([2.0, -1.0], [4.0, 2.0]));
    }
}
