//! Окно «Экономика»: что происходит с деньгами на живом сервере и что будет, если поменять правила.
//! Считает сам сервер, по своим настоящим правилам и на копии мира. Здесь только вопросы и графики.
use forge_core::{lang::{say, tl}, tf};
use crate::live::{self, Want, number};
use crate::state::Ed;
use crate::theme::{colors, series};
use bevy_egui::egui::{self, Button, CollapsingHeader, ComboBox, DragValue, Grid, RichText, ScrollArea, Slider, Ui};
use egui_plot::{HoverPosition, Legend, Line, Plot, PlotPoints, Points};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub struct State {
    pub trial: bool,
    group: String,
    asset: String,
    measure: String,
    hours: f64,
    from_live: bool,
    seed: i64,
    repeat: i64,
    counts: BTreeMap<String, i64>,
    edits: bool,
    knob: String,
    range: [f64; 2],
    steps: usize,
    /// Число и значения, для которых посчитан последний результат.
    pub swept: Option<(String, Vec<(usize, f64)>)>,
    pub asked: Option<(String, Vec<(usize, f64)>)>,
    target: f64,
}
impl Default for State {
    fn default() -> Self {
        State { trial: false, group: String::new(), asset: String::new(), measure: "money.each".into(), hours: 3.0, from_live: false, seed: 7, repeat: 3, counts: BTreeMap::new(), edits: false, knob: String::new(), range: [0.0, 1.0], steps: 5, swept: None, asked: None, target: 0.0 }
    }
}

pub fn panel(ui: &mut Ui, ed: &mut Ed) {
    if !live::bar(ui, ed) { return }
    if ed.live.hello["economy"] != true { ui.label(tl("Этот сервер учёта экономики не ведёт.")); return }
    ui.horizontal(|ui| {
        ui.selectable_value(&mut ed.economy.trial, false, tl("Сейчас на сервере"));
        if ed.live.hello["simulate"].is_object() { ui.selectable_value(&mut ed.economy.trial, true, tl("🔬 Что будет, если")); }
    });
    ui.separator();
    if ed.economy.trial { trial(ui, ed) } else {
        if ed.live.due("economy", 5.0) { ed.live.send(Want::Economy, json!({ "op": "economy" })) }
        let now = std::mem::take(&mut ed.live.economy);
        if now.is_object() { ScrollArea::vertical().auto_shrink(false).show(ui, |ui| report(ui, ed, std::slice::from_ref(&now))); } else { ui.spinner(); }
        if ed.live.economy.is_null() { ed.live.economy = now }
    }
}

/// Две точки и больше: иначе линии нет, есть только пустое поле.
fn drawn(curves: &[Curve]) -> bool {
    curves.iter().any(|c| c.2.len() > 1)
}

fn trial(ui: &mut Ui, ed: &mut Ed) {
    let about = ed.live.hello["simulate"].clone();
    egui::Panel::left(tl("опыт")).resizable(true).default_size(310.0).show(ui, |ui| ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let max = about["maxHours"].as_f64().unwrap_or(24.0);
        let s = &mut ed.economy;
        ui.strong(tl("Сколько играем"));
        ui.add(Slider::new(&mut s.hours, 0.5..=max).logarithmic(true).suffix(tl(" ч")).max_decimals(1));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut s.from_live, false, tl("новый мир"));
            ui.selectable_value(&mut s.from_live, true, tl("копия живого")).on_hover_text(tl("Сервер снимет копию со своего мира. Сам мир не изменится."));
        });
        ui.horizontal(|ui| { ui.weak(tl("зерно случая")); ui.add(DragValue::new(&mut s.seed).range(0..=1_000_000)).on_hover_text(tl("Одно зерно: один и тот же случай во всех вариантах")); });
        if let Some(most) = about["maxRepeat"].as_i64().filter(|n| *n > 1) {
            ui.horizontal(|ui| { ui.weak(tl("повторов")); ui.add(DragValue::new(&mut s.repeat).range(1..=most)).on_hover_text(tl("Каждый вариант играется столько раз с разным случаем, в таблице среднее. По одному прогону легко принять случай за правило.")); });
        }
        let ways = about["strategies"].as_array().cloned().unwrap_or_default();
        if !ways.is_empty() {
            ui.add_space(6.0);
            ui.strong(tl("Кто играет"));
            Grid::new(tl("игроки")).num_columns(2).show(ui, |ui| for w in &ways {
                let id = w["id"].as_str().unwrap_or("");
                ui.label(say(w["title"].as_str().unwrap_or(id))).on_hover_text(say(w["about"].as_str().unwrap_or("")));
                ui.add(DragValue::new(s.counts.entry(id.into()).or_insert(w["count"].as_i64().unwrap_or(1))).range(0..=500));
                ui.end_row();
            });
        }
        ui.add_space(6.0);
        ui.strong(tl("Что сравнить"));
        ui.weak(tl("Как сейчас на сервере: считается всегда"));
        let folder = live::servers(ed).get(ed.live.server).map(|s| s.content.clone()).unwrap_or_default();
        if about["content"] != false && !folder.is_empty() {
            ui.checkbox(&mut ed.economy.edits, tl("Данные из редактора")).on_hover_text(tf!("Таблицы из папки {folder}, в том числе ещё не сохранённые правки"));
        }
        let knobs = ed.live.hello["knobs"].as_array().cloned().unwrap_or_default();
        let s = &mut ed.economy;
        ComboBox::from_id_salt(tl("число")).width(230.0).selected_text(say(if s.knob.is_empty() { tl("и перебрать число…") } else { &s.knob })).show_ui(ui, |ui| {
            if ui.selectable_label(s.knob.is_empty(), tl("не перебирать")).clicked() { s.knob.clear() }
            for k in &knobs { let key = k["key"].as_str().unwrap_or(""); if ui.selectable_label(s.knob == key, say(key)).clicked() { s.knob = key.into(); let v = k["value"].as_f64().unwrap_or(0.0); let (a, b) = (k["min"].as_f64().unwrap_or(0.0), k["max"].as_f64().unwrap_or(1.0)); s.range = if v > 0.0 { [(v * 0.5).max(a), (v * 2.0).min(b)] } else { [a, b] } } }
        });
        if let Some(k) = knobs.iter().find(|k| k["key"] == s.knob.as_str()) {
            let (a, b) = (k["min"].as_f64().unwrap_or(0.0), k["max"].as_f64().unwrap_or(1.0));
            ui.horizontal(|ui| { let speed = (b - a) / 400.0; ui.weak(tl("от")); ui.add(DragValue::new(&mut s.range[0]).speed(speed).range(a..=b).max_decimals(3)); ui.weak(tl("до")); ui.add(DragValue::new(&mut s.range[1]).speed(speed).range(a..=b).max_decimals(3)); ui.weak(tl("шагов")); ui.add(DragValue::new(&mut s.steps).range(2..=6)); });
        }
        ui.add_space(8.0);
        if ed.live.job.is_empty() {
            if ui.add(Button::new(RichText::new(tl("▶ Посчитать")).strong()).min_size(egui::vec2(230.0, 28.0))).clicked() { let r = start(ed, &folder); ed.check(r); }
            if let Some(t) = ed.live.progress["seconds"].as_f64() { ui.weak(tf!("прошлый расчёт занял {} с", number(t))); }
        } else {
            ui.add(egui::ProgressBar::new(ed.live.progress["done"].as_f64().unwrap_or(0.0) as f32).show_percentage().desired_width(230.0));
            if ui.button(tl("⏹ Хватит")).clicked() { let q = json!({ "op": "cancel", "id": ed.live.job }); ed.live.send(Want::Done(tl("Остановлено").into()), q) }
        }
        ui.add_space(8.0);
        ui.weak(tl("Считает сервер, по своим правилам. Живой мир при этом не меняется."));
    }));
    let all = std::mem::take(&mut ed.live.result);
    egui::CentralPanel::default().show(ui, |ui| if all.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| { ui.heading(tl("Опытов пока не было")); ui.label(tl("Выберите слева, что поменять, и нажмите «Посчитать». Несколько часов игры сервер проходит за секунды.")); });
    } else {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| { compare(ui, &all); sweep(ui, ed, &all); report(ui, ed, &all) });
    });
    if ed.live.result.is_empty() { ed.live.result = all }
}

fn start(ed: &mut Ed, folder: &str) -> Result<(), String> {
    let mut list = vec![json!({ "name": tl("Как сейчас") })];
    if ed.economy.edits && !folder.is_empty() {
        let mut files = serde_json::Map::new();
        for f in ed.ws.project.data.iter().map(|c| c.file.clone()).collect::<BTreeSet<_>>() {
            if let Some(name) = f.strip_prefix(&format!("{folder}/")) && !name.contains('/') { files.insert(name.into(), ed.ws.doc(&f)?.to_value()); }
        }
        list.push(json!({ "name": tl("Данные из редактора"), "content": files }));
    }
    let s = &ed.economy;
    let mut points = vec![];
    if !s.knob.is_empty() {
        for i in 0..s.steps {
            let v = s.range[0] + (s.range[1] - s.range[0]) * i as f64 / (s.steps - 1) as f64;
            let v = (v * 1e3).round() / 1e3;
            points.push((list.len(), v));
            list.push(json!({ "name": format!("{} = {}", s.knob, number(v)), "knobs": { s.knob.clone(): v } }));
        }
    }
    let q = json!({ "op": "simulate", "hours": s.hours, "seed": s.seed, "repeat": s.repeat, "from": if s.from_live { "live" } else { "new" }, "players": s.counts, "variants": list });
    ed.economy.swept = None;
    ed.economy.asked = (!points.is_empty()).then(|| (ed.economy.knob.clone(), points));
    ed.live.result.clear();
    ed.live.send(Want::Start, q);
    Ok(())
}

fn last(v: &Value, id: &str) -> Option<f64> {
    v["history"]["lines"].as_array()?.iter().find(|l| l["id"] == id)?["values"].as_array()?.iter().rev().find_map(Value::as_f64)
}
/// Сколько из созданных денег игра забрала назад, в процентах.
fn sink(v: &Value, asset: &str) -> Option<f64> {
    let (i, o) = v["flows"].as_array()?.iter().filter(|f| f["asset"] == asset).fold((0.0, 0.0), |s, f| (s.0 + f["in"].as_f64().unwrap_or(0.0), s.1 + f["out"].as_f64().unwrap_or(0.0)));
    (i > 0.0).then_some(o / i * 100.0)
}
fn money(all: &[Value]) -> String {
    let flows = all[0]["flows"].as_array();
    flows.into_iter().flatten().map(|f| &f["asset"]).find(|a| matches!(a.as_str(), Some("credits" | "money"))).or_else(|| flows?.first().map(|f| &f["asset"])).and_then(Value::as_str).unwrap_or("").into()
}

/// Варианты рядом: строка это показатель, столбец это вариант. Разница считается от «как сейчас».
fn compare(ui: &mut Ui, all: &[Value]) {
    let cash = money(all);
    let mut rows: Vec<(String, String, Vec<Option<f64>>)> = vec![];
    for w in all[0]["ways"].as_array().into_iter().flatten() {
        rows.push((format!("way.{}", w["id"].as_str().unwrap_or("")), tf!("{}: доход в час", w["title"].as_str().unwrap_or("")), all.iter().map(|v| v["ways"].as_array()?.iter().find(|x| x["id"] == w["id"])?["income"].as_f64()).collect()));
    }
    for (id, t) in [("money.each", tl("Денег на игрока")), ("worth.each", tl("Состояние игрока")), ("gap", tl("Неравенство, от 0 до 1"))] {
        let r: Vec<_> = all.iter().map(|v| last(v, id)).collect();
        if r.iter().any(Option::is_some) { rows.push((id.into(), t.into(), r)) }
    }
    rows.push(("sink".into(), tl("Игра забирает обратно, %").into(), all.iter().map(|v| sink(v, &cash)).collect()));
    ScrollArea::horizontal().id_salt(tl("сравнение")).show(ui, |ui| Grid::new(tl("сравнение-таблица")).striped(true).spacing([22.0, 7.0]).show(ui, |ui| {
        let runs = all[0]["runs"].as_u64().unwrap_or(1);
        ui.weak(tf!("за {} ч{}", number(all[0]["hours"].as_f64().unwrap_or(0.0)), if runs > 1 { tf!(", среднее {runs} прогонов") } else { String::new() }));
        for (i, v) in all.iter().enumerate() { ui.horizontal(|ui| { if all.len() > 1 { let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover()); ui.painter().circle_filled(r.center(), 4.5, series(ui, i)); } ui.strong(say(v["name"].as_str().unwrap_or(""))); }); }
        ui.end_row();
        for (id, t, r) in &rows {
            ui.label(say(t));
            let noise = |i: usize| all[i]["noise"][id].as_f64().unwrap_or(0.0);
            for (i, v) in r.iter().enumerate() {
                match (v, r[0]) {
                    (Some(v), Some(a)) if i > 0 && a.abs() > 1e-9 && (v / a - 1.0).abs() >= 0.005 => { ui.horizontal(|ui| { ui.label(say(number(*v))); let n = noise(0).max(noise(i)); let d = format!("{:+.0}%", (v / a - 1.0) * 100.0); if (v - a).abs() <= n { ui.weak(say(format!("≈ {d}"))).on_hover_text(tf!("Меньше случайного разброса: прогоны одного варианта сами расходятся на ±{}", number(n))); } else { ui.label(RichText::new(say(d)).strong()); } }); }
                    (Some(v), _) => { ui.label(say(number(*v))); }
                    _ => { ui.weak("—"); }
                }
            }
            ui.end_row();
        }
    }));
    let goals: Vec<&Value> = all[0]["ways"].as_array().into_iter().flatten().filter(|w| w["goals"].as_array().is_some_and(|g| !g.is_empty())).collect();
    if !goals.is_empty() {
        CollapsingHeader::new(tl("Когда игроки доходят до целей, часов от начала")).show(ui, |ui| ScrollArea::horizontal().id_salt(tl("цели")).show(ui, |ui| Grid::new(tl("цели-таблица")).striped(true).spacing([22.0, 6.0]).show(ui, |ui| for w in goals {
            for (n, g) in w["goals"].as_array().into_iter().flatten().enumerate() {
                ui.label(say(format!("{}: {}", w["title"].as_str().unwrap_or(""), g["title"].as_str().unwrap_or(""))));
                for v in all {
                    let x = v["ways"].as_array().into_iter().flatten().find(|x| x["id"] == w["id"]).map(|x| &x["goals"][n]);
                    let share = x.and_then(|x| x["share"].as_f64()).unwrap_or(0.0);
                    match x.and_then(|x| x["hours"].as_f64()) { Some(h) => { ui.label(say(if share < 0.999 { tf!("{}  ({:.0}% игроков)", number(h), share * 100.0) } else { number(h) })); } None => { ui.weak(tl("не дошли")); } }
                }
                ui.end_row();
            }
        })));
    }
    ui.add_space(8.0);
}

/// Как показатель зависит от числа и какое число даёт нужный результат.
fn sweep(ui: &mut Ui, ed: &mut Ed, all: &[Value]) {
    if ed.economy.swept.is_none() { ed.economy.swept = ed.economy.asked.take() }
    let Some((knob, points)) = ed.economy.swept.clone() else { return };
    let ways: Vec<(String, String)> = all[0]["ways"].as_array().into_iter().flatten().map(|w| (format!("way.{}", w["id"].as_str().unwrap_or("")), tf!("Доход: {}", w["title"].as_str().unwrap_or("")))).collect();
    let lines: Vec<(String, String)> = all[0]["history"]["lines"].as_array().into_iter().flatten().map(|l| (l["id"].as_str().unwrap_or("").into(), format!("{}: {}", l["group"].as_str().unwrap_or(""), l["title"].as_str().unwrap_or("")))).collect();
    let mut list = vec![("sink".to_string(), tl("Игра забирает обратно, %").to_string())];
    list.extend(ways);
    list.extend(lines);
    let s = &mut ed.economy;
    if !list.iter().any(|l| l.0 == s.measure) { s.measure = "sink".into() }
    let title = list.iter().find(|l| l.0 == s.measure).map_or("", |l| &l.1).to_string();
    let cash = money(all);
    let read = |v: &Value| match s.measure.as_str() { "sink" => sink(v, &cash), m => match m.strip_prefix("way.") { Some(w) => v["ways"].as_array()?.iter().find(|x| x["id"] == w)?["income"].as_f64(), None => last(v, m) } };
    let mut dots: Vec<[f64; 2]> = points.iter().filter_map(|(i, x)| Some([*x, read(all.get(*i)?)?])).collect();
    dots.sort_by(|a, b| a[0].total_cmp(&b[0]));
    ui.separator();
    ui.horizontal(|ui| {
        ui.strong(tf!("Как на {knob} отзывается"));
        ComboBox::from_id_salt(tl("показатель")).width(260.0).selected_text(say(&title)).show_ui(ui, |ui| for (id, t) in &list { ui.selectable_value(&mut s.measure, id.clone(), say(t)); });
    });
    let c = series(ui, 0);
    let label = title.clone();
    Plot::new(tl("зависимость")).height(190.0).allow_scroll(false).allow_drag(false).allow_zoom(false).x_axis_label(knob.clone()).label_formatter(move |p| match p { HoverPosition::NearDataPoint { position: p, .. } => Some(tf!("{label}\n{} при {}", number(p.y), number(p.x))), _ => None })
        .show(ui, |p| { p.line(Line::new(title.clone(), PlotPoints::from(dots.clone())).color(c).width(2.0)); p.points(Points::new(title.clone(), PlotPoints::from(dots.clone())).color(c).radius(4.5)); });
    let mut set = None;
    ui.horizontal(|ui| {
        ui.label(tl("Хочу, чтобы стало"));
        let span = dots.iter().map(|d| d[1].abs()).fold(1.0, f64::max);
        ui.add(DragValue::new(&mut s.target).speed(span / 200.0).max_decimals(2));
        // Между посчитанными точками считаем прямой: этого хватает, чтобы выбрать следующий опыт.
        let hit = dots.windows(2).find_map(|w| { let (a, b) = (w[0], w[1]); let d = b[1] - a[1]; ((s.target - a[1]) * (s.target - b[1]) <= 0.0 && d.abs() > 1e-12).then(|| a[0] + (b[0] - a[0]) * (s.target - a[1]) / d) });
        match hit {
            Some(x) => {
                let x = (x * 1e3).round() / 1e3;
                ui.strong(tf!("поставьте примерно {}", number(x)));
                // Большая правка сразу меняет поведение игроков, и по старым данным уже ничего не предсказать.
                let was = ed.live.hello["knobs"].as_array().into_iter().flatten().find(|k| k["key"] == knob.as_str()).and_then(|k| k["value"].as_f64()).unwrap_or(0.0);
                let step = if was > 0.0 { (x.clamp(was * 0.8, was * 1.25) * 1e4).round() / 1e4 } else { x };
                if (step - x).abs() > 1e-9 && ui.button(tf!("Сделать шаг: {}", step.to_string().replace('.', crate::live::point()))).on_hover_text(tl("За один раз не больше чем в 1,25 раза. Потом подождите неделю-две и измерьте снова.")).clicked() { set = Some(step) }
                if ui.button(say(if step == x { tl("Поставить на сервере") } else { tl("Сразу всё") })).clicked() { set = Some(x) }
            }
            None => { ui.weak(tl("в этих пределах не выходит")); }
        }
    });
    ui.add_space(8.0);
    if let Some(v) = set { ed.live.send(Want::Done(format!("{knob} = {}", number(v))), json!({ "op": "tune", "key": knob, "value": v })) }
}

/// Выводы, ход измерений и куда ушли деньги. Один и тот же вид для живого мира и для опытов.
fn report(ui: &mut Ui, ed: &mut Ed, all: &[Value]) {
    let k = colors(ui);
    for (i, v) in all.iter().enumerate() {
        let mut notes = v["notes"].as_array().cloned().unwrap_or_default();
        notes.extend(v["analytics"]["notes"].as_array().into_iter().flatten().cloned());
        notes.sort_by_key(|n| match n["level"].as_str() { Some("bad") => 0, Some("warn") => 1, _ => 2 });
        let bad = notes.iter().filter(|n| n["level"] != "good").count();
        let text = |ui: &mut Ui| { if notes.is_empty() { ui.weak(tl("Пока нечего сказать: мир слишком молод.")); } for n in &notes { let (m, c) = match n["level"].as_str() { Some("bad") => ("✖", k.bad), Some("warn") => ("⚠", k.warn), _ => ("✔", k.good) }; ui.horizontal(|ui| { ui.colored_label(c, m); ui.add(egui::Label::new(say(n["text"].as_str().unwrap_or(""))).wrap()); }); } };
        if all.len() == 1 { ui.strong(tl("Выводы")); text(ui) } else { CollapsingHeader::new(tf!("Выводы: {}{}", v["name"].as_str().unwrap_or(""), if bad > 0 { format!("  ⚠ {bad}") } else { String::new() })).id_salt((tl("выводы"), i)).default_open(i == 0).show(ui, text); }
    }
    ui.add_space(8.0);
    ui.separator();
    people(ui, ed, all);
    let lines = all[0]["history"]["lines"].as_array().cloned().unwrap_or_default();
    let mut groups: Vec<&str> = vec![];
    for l in &lines { let g = l["group"].as_str().unwrap_or(""); if !groups.contains(&g) { groups.push(g) } }
    let s = &mut ed.economy;
    if !groups.contains(&s.group.as_str()) { s.group = groups.first().map_or(String::new(), |g| g.to_string()) }
    ui.horizontal_wrapped(|ui| for g in &groups { ui.selectable_value(&mut s.group, g.to_string(), say(*g)); });
    let here: Vec<&Value> = lines.iter().filter(|l| l["group"] == s.group.as_str()).collect();
    let points = |v: &Value, id: &Value| -> Vec<[f64; 2]> { let at = v["history"]["at"].as_array(); let l = v["history"]["lines"].as_array().into_iter().flatten().find(|l| l["id"] == *id); match (at, l) { (Some(at), Some(l)) => at.iter().zip(l["values"].as_array().into_iter().flatten()).filter_map(|(a, b)| Some([a.as_f64()?, b.as_f64()?])).collect(), _ => vec![] } };
    // Один мир: все линии группы на одном поле. Несколько: по полю на показатель, цвет это вариант.
    if all.len() == 1 {
        let one = series(ui, 0);
        if s.group == "Деньги" || here.len() < 2 || here.len() > 8 { small(ui, &here, &|l| vec![(l["title"].as_str().unwrap_or("").into(), one, points(&all[0], &l["id"]))]); }
        else { chart(ui, &s.group.clone(), 260.0, here.iter().enumerate().map(|(i, l)| (l["title"].as_str().unwrap_or("").to_string(), series(ui, i), points(&all[0], &l["id"]))).collect()) }
    } else {
        let shades: Vec<_> = (0..all.len()).map(|i| series(ui, i)).collect();
        small(ui, &here, &|l| all.iter().enumerate().map(|(i, v)| (v["name"].as_str().unwrap_or("").to_string(), shades[i], points(v, &l["id"]))).collect());
    }
    ui.add_space(8.0);
    ui.separator();
    flows(ui, ed, all);
}
/// Чистый доход за активную минуту по стилям: возврат вложенного не доход, медиана по игрокам.
fn people(ui: &mut Ui, ed: &Ed, all: &[Value]) {
    let k = colors(ui);
    let mut ids: Vec<(String, String)> = vec![];
    for s in all.iter().flat_map(|v| v["analytics"]["styles"].as_array().into_iter().flatten()) { let id = s["id"].as_str().unwrap_or("").to_string(); if !ids.iter().any(|x| x.0 == id) { ids.push((id, s["title"].as_str().unwrap_or("").into())) } }
    if ids.is_empty() { return }
    let now = &all[0]["analytics"];
    let live = &ed.live.economy["analytics"];
    let trial = all[0]["runs"].is_number();
    let of = |v: &Value, id: &str| v["styles"].as_array().and_then(|s| s.iter().find(|s| s["id"] == id)).cloned().unwrap_or(Value::Null);
    ui.horizontal(|ui| {
        ui.strong(tl("Чистый доход за активную минуту")).on_hover_text(tl("Заработанное минус себестоимость проданного и обслуживание, на минуту, когда у игрока идёт дело. Одно число на игрока, затем медиана."));
        if !trial { ui.weak(say(if now["full"] == true { tl("за полные дни") } else { tl("сегодня, день ещё не закончен") })); }
    });
    ScrollArea::horizontal().id_salt(tl("люди")).show(ui, |ui| Grid::new(tl("люди-таблица")).striped(true).spacing([22.0, 6.0]).show(ui, |ui| {
        ui.weak(tl("стиль по времени"));
        for v in all { ui.strong(say(v["name"].as_str().unwrap_or(tl("сейчас")))); }
        if trial { ui.weak(tl("на живом сервере")).on_hover_text(tl("Симуляция хороша для вопроса «насколько изменится». Сколько на самом деле, показывают только живые игроки.")); } else { ui.weak(tl("к эталону")); ui.weak(tl("игроков")); ui.weak(tl("минут")); }
        ui.end_row();
        let mark = |ui: &mut Ui, s: &Value| { let i = s["index"].as_f64(); match s["verdict"].as_str() { Some("low") => ui.colored_label(k.bad, format!("⬇ {}", number(i.unwrap_or(0.0)))).on_hover_text(tl("отстаёт: ниже коридора")), Some("high") => ui.colored_label(k.bad, format!("⬆ {}", number(i.unwrap_or(0.0)))).on_hover_text(tl("слишком выгодно: выше коридора")), Some("few") => ui.weak(tl("мало данных")).on_hover_text(tl("Меньше пяти игроков: вывод был бы случайным")), Some("base") => ui.weak(tl("эталон")).on_hover_text(tl("Самый людный стиль: с ним сравнивают остальные")), _ => ui.colored_label(k.good, format!("✔ {}", number(i.unwrap_or(0.0)))) }; };
        for (id, title) in &ids {
            ui.label(say(title));
            for v in all { let s = of(&v["analytics"], id); match s["net"].as_f64() { Some(n) => { ui.horizontal(|ui| { ui.label(say(number(n))); if trial { mark(ui, &s) } }); } None => { ui.weak("—"); } } }
            let s = of(if trial { live } else { now }, id);
            if trial {
                match (s["net"].as_f64(), of(now, id)["net"].as_f64()) { (Some(f), Some(p)) if p > 0.0 && s["verdict"] != "few" => { ui.label(tf!("{}, это {} прогноза", number(f), number(f / p))); } (Some(f), _) => { ui.weak(tf!("{}, игроков мало", number(f))); } _ => { ui.weak(tl("ещё не играли")); } }
            } else { mark(ui, &s); ui.label(say(number(s["players"].as_f64().unwrap_or(0.0)))); ui.label(say(number(s["minutes"].as_f64().unwrap_or(0.0)))); }
            ui.end_row();
        }
    }));
    ui.add_space(8.0);
    ui.separator();
}
type Curve = (String, egui::Color32, Vec<[f64; 2]>);

fn small(ui: &mut Ui, lines: &[&Value], of: &dyn Fn(&Value) -> Vec<Curve>) {
    let n = ((ui.available_width() / 380.0) as usize).clamp(1, 3);
    for part in lines.chunks(n) {
        ui.columns(n, |c| for (i, l) in part.iter().enumerate() {
            let t = l["title"].as_str().unwrap_or("");
            c[i].strong(say(t));
            chart(&mut c[i], t, 170.0, of(l));
        });
    }
}
fn chart(ui: &mut Ui, id: &str, height: f32, curves: Vec<Curve>) {
    if !drawn(&curves) { ui.weak(tl("Точек пока мало: измерения снимаются раз в минуту игры.")); return }
    let mut p = Plot::new((tl("ход"), id)).height(height).allow_scroll(false).allow_zoom(false).allow_drag(false).include_y(0.0).y_axis_formatter(|m, _| brief(m.value)).x_axis_formatter(|m, _| tf!("{} ч", number(m.value)))
        .label_formatter(|p| match p { HoverPosition::NearDataPoint { plot_name, position: p, .. } => Some(tf!("{plot_name}\n{} на {} ч", number(p.y), number(p.x))), _ => None });
    // Одной линии подпись не нужна: о ней говорит заголовок.
    if curves.len() > 1 { p = p.legend(Legend::default().position(egui_plot::Corner::LeftTop)) }
    p.show(ui, |p| for (name, c, pts) in curves { p.line(Line::new(say(name), PlotPoints::from(pts)).color(c).width(2.0)) });
}
fn brief(v: f64) -> String {
    match v.abs() { a if a >= 1e9 => tf!("{} млрд", number(v / 1e8 / 10.0)), a if a >= 1e6 => tf!("{} млн", number((v / 1e5).round() / 10.0)), a if a >= 1e4 => tf!("{} тыс", number((v / 100.0).round() / 10.0)), _ => number(v) }
}

fn flows(ui: &mut Ui, ed: &mut Ed, all: &[Value]) {
    let rows = all[0]["flows"].as_array().cloned().unwrap_or_default();
    let mut assets: Vec<(String, String)> = vec![];
    for f in &rows { let a = f["asset"].as_str().unwrap_or(""); if !assets.iter().any(|x| x.0 == a) { assets.push((a.into(), f["title"].as_str().unwrap_or(a).into())) } }
    if assets.is_empty() { return }
    let s = &mut ed.economy;
    if !assets.iter().any(|a| a.0 == s.asset) { s.asset = money(all) }
    ui.horizontal(|ui| {
        ui.strong(tl("Откуда берётся и куда уходит"));
        ComboBox::from_id_salt(tl("что")).selected_text(say(assets.iter().find(|a| a.0 == s.asset).map_or("", |a| &a.1))).show_ui(ui, |ui| for (id, t) in &assets { ui.selectable_value(&mut s.asset, id.clone(), say(t)); });
    });
    let mut reasons: Vec<String> = vec![];
    for f in all.iter().flat_map(|v| v["flows"].as_array().into_iter().flatten()).filter(|f| f["asset"] == s.asset.as_str()) { let r = f["reason"].as_str().unwrap_or("").to_string(); if !reasons.contains(&r) { reasons.push(r) } }
    let get = |v: &Value, r: &str| v["flows"].as_array().into_iter().flatten().find(|f| f["asset"] == s.asset.as_str() && f["reason"] == r).map_or(0.0, |f| f["in"].as_f64().unwrap_or(0.0) - f["out"].as_f64().unwrap_or(0.0));
    reasons.sort_by(|a, b| get(&all[0], b).total_cmp(&get(&all[0], a)));
    ScrollArea::horizontal().id_salt(tl("потоки")).show(ui, |ui| Grid::new(tl("потоки-таблица")).striped(true).spacing([22.0, 6.0]).show(ui, |ui| {
        ui.weak(tl("причина"));
        for v in all { ui.strong(say(if all.len() == 1 { tl("за всё время") } else { v["name"].as_str().unwrap_or("") })); }
        ui.end_row();
        for r in &reasons {
            ui.label(say(r));
            for v in all { let n = get(v, r); ui.label(say(format!("{}{}", if n > 0.0 { "+" } else { "" }, number(n)))); }
            ui.end_row();
        }
        ui.strong(tl("Итого"));
        for v in all { ui.strong(say(number(reasons.iter().map(|r| get(v, r)).sum()))); }
        ui.end_row();
    }));
}

