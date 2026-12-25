//! Экономика и живой сервер для игр на Forge.
//!
//! Скрипт говорит, откуда взялись деньги и куда ушли (flow), что измерять (gauge) и какие числа можно крутить (knob).
//! Дальше движок сам: ведёт историю, показывает её редактору, меняет числа на ходу и прогоняет ту же игру быстрее времени.
use crate::host::Calls;
#[cfg(not(target_arch = "wasm32"))]
use crate::Parts;
use crate::{Game, Level, Step, log};
use bevy::prelude::*;
use forge_core::Project;
use forge_live::diary::{Diary, Rules, look};
use forge_live::economy::Books;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Resource)]
pub struct Economy(pub Books);
/// Личные записи игроков и правила отчёта: кто сколько заработал за активную минуту.
#[derive(Resource)]
pub struct People(pub Diary, pub Rules);
impl People {
    pub fn look(&self, whole: bool) -> Value {
        look(&self.0.days.values().cloned().collect::<Vec<_>>(), self.0.today, &self.1, &self.0.strange, whole)
    }
}
/// Мир играется понарошку: сеть и соседей снаружи трогать нельзя.
#[derive(Resource)]
pub struct Trial;

pub fn plugin(app: &mut App) {
    let set = app.world().resource::<Game>().project.settings.get("economy").cloned().unwrap_or_default();
    let mut b = Books::new(set["money"].as_str().unwrap_or("money"), set["step"].as_f64().unwrap_or(60.0));
    if let Ok(l) = serde_json::from_value(set["limits"].clone()) { b.limits = l }
    for (k, v) in set["knobs"].as_object().into_iter().flatten() { if let Some(v) = v.as_f64() { b.preset.insert(k.clone(), v); } }
    let read = |what: &str, r: Result<(), serde_json::Error>| if let Err(e) = r { log::push("error", "экономика", format!("settings.economy.{what}: {e}")) };
    let mut people = People(Diary::new(&b.money), Rules::default());
    if set["roles"].is_object() { read("roles", serde_json::from_value(set["roles"].clone()).map(|r| people.0.roles = r)) }
    if set["rules"].is_object() { read("rules", serde_json::from_value(set["rules"].clone()).map(|r| people.1 = r)) }
    app.insert_resource(Economy(b)).insert_resource(people);
    let mut c = app.world_mut().resource_mut::<Calls>();
    c.add("flow", "что, причина, сколько, игрок?", "Учёт экономики: деньги или вещи появились в игре (число больше нуля) или исчезли из неё (меньше). Передача между игроками сюда не пишется. С именем игрока запись попадает и в его личный заработок.", |w, a| {
        let n = a.get(2).as_f64().ok_or("нужно число")?;
        w.resource_mut::<Economy>().0.flow(a.s(0)?, a.s(1)?, n)?;
        if n != 0.0 && let Ok(p) = a.s(3) { w.resource_mut::<People>().0.moved(p, a.s(0)?, a.s(1)?, n) }
        Ok(Value::Null)
    });
    c.add("deal", "игрок, вещь, сколько, сумма, причина, с_игроком?", "Сделка: купил (сколько больше нуля) или продал (меньше) за эту сумму. Движок помнит, почём вещь досталась, и при продаже считает заработком только разницу. Без с_игроком вторая сторона это сама игра, и деньги созданы или уничтожены.", |w, a| {
        let (n, sum) = (a.get(2).as_f64().ok_or("нужно число")?, a.get(3).as_f64().filter(|s| s.is_finite() && *s >= 0.0).ok_or("сумма: число не меньше нуля")?);
        let game = a.get(5) != &json!(true);
        if game {
            let money = w.resource::<Economy>().0.money.clone();
            let mut b = w.resource_mut::<Economy>();
            b.0.flow(a.s(1)?, a.s(4)?, n)?;
            b.0.flow(&money, a.s(4)?, if n > 0.0 { -sum } else { sum })?;
        }
        w.resource_mut::<People>().0.deal(a.s(0)?, a.s(1)?, n, sum, a.s(4)?, game);
        Ok(Value::Null)
    });
    c.add("improve", "игрок, вещь, сумма, причина", "Вложение в вещь, которая у игрока уже есть: ремонт или улучшение. Войдёт в её цену, а не в расходы.", |w, a| {
        let sum = a.get(2).as_f64().filter(|s| s.is_finite() && *s >= 0.0).ok_or("сумма: число не меньше нуля")?;
        let money = w.resource::<Economy>().0.money.clone();
        w.resource_mut::<Economy>().0.flow(&money, a.s(3)?, -sum)?;
        w.resource_mut::<People>().0.improve(a.s(0)?, a.s(1)?, sum, a.s(3)?);
        Ok(Value::Null)
    });
    c.add("active", "игрок, занятие, секунд", "Активное время: доход считается за минуту дела, а не за время в игре. По долям занятий игрок попадает в стиль.", |w, a| {
        w.resource_mut::<People>().0.active(a.s(0)?, a.s(1)?, a.get(2).as_f64().filter(|s| (0.0..=1800.0).contains(s)).ok_or("секунд: от 0 до 1800")?);
        Ok(Value::Null)
    });
    c.add("gauge", "id, название, группа, значение", "Измерение для окна «Экономика»: пишется в историю раз в минуту игры. Цены: группа «Цены», в долях от обычной. Деньги на одного игрока: id money.each, по нему считается инфляция.", |w, a| {
        w.resource_mut::<Economy>().0.gauge(a.s(0)?, a.s(1)?, a.s(2)?, a.get(3).as_f64().ok_or("нужно число")?).map(|_| Value::Null)
    });
    c.add("knob", "имя, обычное, от, до", "Число баланса, которое крутят из редактора на живом сервере и в симуляции. Возвращает нынешнее значение, поэтому зовите её там, где число нужно.", |w, a| {
        let n = |i: usize| a.get(i).as_f64().ok_or(format!("значение {}: нужно число", i + 1));
        Ok(json!(w.resource_mut::<Economy>().0.knob(a.s(0)?, n(1)?, n(2)?, n(3)?)))
    });
    app.init_resource::<Clock>();
    app.add_systems(Update, (|t: Res<Time>, mut c: ResMut<Clock>, mut e: ResMut<Economy>, mut p: ResMut<People>| { c.0 += t.delta_secs_f64(); p.0.now(c.0); e.0.tick(c.0) }).in_set(Step::Show).run_if(crate::runs));
}
/// Время игры: в паузе стоит.
#[derive(Resource, Default)]
struct Clock(f64);

/// Один вариант: та же сцена без окна, быстрее настоящего времени.
pub fn play(root: &Path, project: &Project, scene: &str, hours: f64, step: f64, variant: &Value, done: &mut dyn FnMut(f64) -> bool) -> Result<Value, String> {
    let mut p = project.clone();
    // Симуляция не должна спрашивать модели, грузить чужие DLL и снова открывать дверь.
    for m in ["ai", "live"] { p.modules.insert(m.into(), json!(false)); }
    if !p.module("economy") { return Err("модуль economy выключен: считать нечем".into()) }
    let mut app = crate::headless(root, &p);
    app.insert_resource(Trial).insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(std::time::Duration::from_secs_f64(step)));
    app.finish();
    app.cleanup();
    for (k, v) in variant["knobs"].as_object().into_iter().flatten() { if let Some(v) = v.as_f64() { app.world_mut().resource_mut::<Economy>().0.preset.insert(k.clone(), v); } }
    app.world_mut().resource_mut::<Level>().next = Some(scene.into());
    let (all, from) = ((hours * 3600.0 / step) as u64, log::last());
    for n in 0..all {
        app.update();
        if n % 200 == 0 && !done(n as f64 / all as f64) { return Err("остановлено".into()) }
        if app.should_exit().is_some() { break }
    }
    let b = &app.world().resource::<Economy>().0;
    let mut notes = b.notes();
    // Журнал общий с живым миром, поэтому ошибка в нём это повод посмотреть, а не отказ.
    if let (Some(l), Some(n)) = (log::since(from).into_iter().find(|l| l.level == "error"), notes.as_array_mut()) { n.insert(0, json!({ "level": "warn", "text": format!("За это время в журнале была ошибка. {}: {}", l.from, l.text) })) }
    Ok(json!({ "name": variant["name"], "hours": hours, "history": b.history(), "flows": b.flows(), "analytics": app.world().resource::<People>().look(true), "ways": [], "notes": notes }))
}

#[cfg(not(target_arch = "wasm32"))]
pub mod live {
    //! Ответы редактору. Включается только у сервера и только с ключом FORGE_LIVE_KEY.
    use super::*;
    use forge_live::door::Door;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    #[derive(Resource)]
    struct Post(Door);
    #[derive(Resource, Default)]
    struct Jobs(Vec<Arc<Job>>);
    struct Job {
        done: Vec<Mutex<f64>>,
        out: Vec<Mutex<Option<Result<Value, String>>>>,
        stop: AtomicBool,
        from: std::time::Instant,
    }

    pub fn plugin(app: &mut App) {
        let Ok(key) = std::env::var("FORGE_LIVE_KEY") else { return };
        let port = std::env::var("FORGE_LIVE_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or_else(|| app.world().resource::<Game>().project.settings.get("live").and_then(|l| l["port"].as_u64()).unwrap_or(7801) as u16);
        open(app, port, &key);
    }
    pub fn open(app: &mut App, port: u16, key: &str) {
        match Door::open(port, key) {
            Ok(d) => { log::push("info", "редактор", format!("может подключиться: http://{}/forge", d.at)); app.insert_resource(Post(d)).init_resource::<Jobs>().add_systems(Last, answer); }
            Err(e) => log::push("error", "редактор", e),
        }
    }
    fn answer(w: &mut World) {
        for (q, back) in w.resource::<Post>().0.calls() { let _ = back.send(reply(w, &q)); }
    }
    const LIMIT: usize = 9;

    fn reply(w: &mut World, q: &Value) -> Result<Value, String> {
        let s = |k: &str| q[k].as_str().ok_or(format!("нужно поле {k}"));
        let has = w.contains_resource::<Economy>();
        let books = |w: &mut World| -> Result<(), String> { w.contains_resource::<Economy>().then_some(()).ok_or("модуль economy выключен".into()) };
        Ok(match s("op")? {
            "hello" => {
                let g = w.resource::<Game>().clone();
                let knobs: Vec<Value> = w.get_resource::<Economy>().map(|e| e.0.knobs.iter().map(|k| json!({ "key": k.key, "value": k.value, "default": k.default, "min": k.min, "max": k.max })).collect()).unwrap_or_default();
                let col = |k: &str, t: &str, kind: &str, edit: bool| json!({ "key": k, "title": t, "type": kind, "edit": edit });
                json!({ "protocol": forge_live::PROTOCOL, "name": g.project.name, "version": env!("CARGO_PKG_VERSION"), "status": status(w),
                    "tables": [{ "id": "entities", "title": "Сущности", "group": "Мир", "columns": [col("name", "Имя", "text", false), col("x", "x", "float", true), col("y", "y", "float", true), col("z", "z", "float", true), col("parts", "Компоненты", "text", false)] }],
                    "actions": [
                        { "id": "send", "title": "Сообщение скрипту", "about": "Вызывает у скрипта сущности функцию с этим именем и отдаёт ей данные.", "danger": false, "fields": [col("to", "Сущность", "text", false), col("name", "Функция", "text", false), col("data", "Данные, JSON", "long", false)] },
                        { "id": "remove", "title": "Убрать сущность", "about": "Вернуть нельзя.", "danger": true, "fields": [col("id", "Номер", "text", false)] }],
                    "knobs": knobs, "economy": has, "simulate": if has { json!({ "maxHours": 240, "maxVariants": LIMIT, "strategies": [], "content": false }) } else { Value::Null } })
            }
            "status" => status(w),
            "rows" => {
                if s("table")? != "entities" { return Err("такой таблицы нет".into()) }
                let (find, limit) = (q["filter"].as_str().unwrap_or("").to_lowercase(), q["limit"].as_u64().unwrap_or(200).clamp(1, 500) as usize);
                let (mut rows, mut total) = (vec![], 0);
                for (e, n, t, p) in w.query::<(Entity, Option<&Name>, &Transform, &Parts)>().iter(w) {
                    let name = n.map_or("", |n| n.as_str());
                    if !find.is_empty() && !name.to_lowercase().contains(&find) { continue }
                    total += 1;
                    let r = |v: f32| ((v * 1e3).round() / 1e3) as f64;
                    if rows.len() < limit { rows.push(json!({ "id": e.to_bits().to_string(), "name": name, "x": r(t.translation.x), "y": r(t.translation.y), "z": r(t.translation.z), "parts": p.0.keys().cloned().collect::<Vec<_>>().join(", ") })) }
                }
                json!({ "rows": rows, "total": total })
            }
            "set" => {
                let e = entity(w, s("id")?)?;
                let v = q["value"].as_f64().filter(|v| v.abs() < 1e7).ok_or("нужно число")? as f32;
                let axis = match s("key")? { "x" => 0, "y" => 1, "z" => 2, k => return Err(format!("поле «{k}» не правят")) };
                w.get_mut::<Transform>(e).ok_or("у сущности нет места")?.translation[axis] = v;
                audit(format!("{} = {v}", s("key")?))
            }
            "act" => {
                let a = &q["args"];
                let f = |k: &str| a[k].as_str().ok_or(format!("не заполнено: {k}"));
                match s("action")? {
                    "send" => {
                        let data: Value = if f("data")?.trim().is_empty() { json!({}) } else { serde_json::from_str(f("data")?).map_err(|e| format!("данные: {e}"))? };
                        crate::host::call(w, "send", &[json!(f("to")?), json!(f("name")?), data], None)?;
                        audit(format!("сообщение {}: {}", f("to")?, f("name")?))
                    }
                    "remove" => { let e = entity(w, f("id")?)?; w.entity_mut(e).despawn(); audit(format!("убрана сущность {}", f("id")?)) }
                    x => return Err(format!("действия «{x}» нет")),
                }
            }
            "tune" => { books(w)?; let (k, v) = (s("key")?, q["value"].as_f64().ok_or("нужно число")?); w.resource_mut::<Economy>().0.tune(k, v)?; audit(format!("настройка {k} = {v}")) }
            "log" => log::since(q["since"].as_u64().unwrap_or(0)).into_iter().map(|l| json!({ "n": l.n, "at": "", "text": format!("{}: {}", l.from, l.text) })).collect(),
            "economy" => { books(w)?; let b = &w.resource::<Economy>().0; json!({ "history": b.history(), "flows": b.flows(), "notes": b.notes(), "analytics": w.resource::<People>().look(false) }) }
            "simulate" => { books(w)?; json!(start(w, q)?) }
            "job" => {
                let id: usize = s("id")?.parse().map_err(|_| "такой симуляции нет")?;
                let j = w.resource::<Jobs>().0.get(id).cloned().ok_or("такой симуляции нет")?;
                let ready = j.out.iter().filter(|o| o.lock().unwrap().is_some()).count();
                let mut v = json!({ "state": "run", "done": j.done.iter().map(|d| *d.lock().unwrap()).sum::<f64>() / j.done.len() as f64, "seconds": j.from.elapsed().as_secs() });
                if ready == j.out.len() {
                    let all: Result<Vec<Value>, String> = j.out.iter().map(|o| o.lock().unwrap().clone().unwrap()).collect();
                    match all { _ if j.stop.load(Ordering::SeqCst) => v["state"] = json!("stop"), Ok(l) => { v["state"] = json!("done"); v["variants"] = json!(l) } Err(e) => { v["state"] = json!("fail"); v["error"] = json!(e) } }
                }
                v
            }
            "cancel" => { if let Some(j) = s("id")?.parse::<usize>().ok().and_then(|i| w.resource::<Jobs>().0.get(i).cloned()) { j.stop.store(true, Ordering::SeqCst) } json!(true) }
            op => return Err(format!("команды «{op}» нет")),
        })
    }
    fn audit(t: String) -> Value {
        log::push("info", "редактор", t.clone());
        json!(t)
    }
    fn entity(w: &World, id: &str) -> Result<Entity, String> {
        id.parse().ok().and_then(Entity::try_from_bits).filter(|e| w.get::<Parts>(*e).is_some()).ok_or("такой сущности уже нет".into())
    }
    fn status(w: &mut World) -> Value {
        let n = w.query::<&Parts>().iter(w).count();
        json!({ "Сущностей": n, "Сцена": w.resource::<Level>().file, "Работает, ч": (w.resource::<Time<Real>>().elapsed_secs_f64() / 36.0).round() / 100.0, "Кадр, мс": (w.resource::<Time<Real>>().delta_secs_f64() * 1e4).round() / 10.0 })
    }
    fn start(w: &mut World, q: &Value) -> Result<String, String> {
        if w.resource::<Jobs>().0.iter().any(|j| j.out.iter().any(|o| o.lock().unwrap().is_none())) { return Err("прошлая симуляция ещё идёт".into()) }
        if q["from"] == "live" { return Err("копию живого мира этот сервер пока не делает: выберите новый мир".into()) }
        let hours = q["hours"].as_f64().filter(|h| *h > 0.0 && *h <= 240.0).ok_or("часов: от 0 до 240")?;
        let g = w.resource::<Game>().clone();
        let set = g.project.settings.get("economy").cloned().unwrap_or_default();
        let step = q["step"].as_f64().or(set["simulationStep"].as_f64()).unwrap_or(0.05).clamp(0.005, 10.0);
        let scene = set["scene"].as_str().map_or_else(|| w.resource::<Level>().file.clone(), Into::into);
        let mut list = q["variants"].as_array().cloned().unwrap_or_default();
        if list.is_empty() { list.push(json!({ "name": "Как сейчас" })) }
        if list.len() > LIMIT { return Err(format!("вариантов не больше {LIMIT}")) }
        // «Как сейчас» это числа, которые крутили на живом сервере.
        let now: serde_json::Map<String, Value> = w.resource::<Economy>().0.knobs.iter().map(|k| (k.key.clone(), json!(k.value))).collect();
        let j = Arc::new(Job { done: list.iter().map(|_| Mutex::new(0.0)).collect(), out: list.iter().map(|_| Mutex::new(None)).collect(), stop: AtomicBool::new(false), from: std::time::Instant::now() });
        let id = w.resource::<Jobs>().0.len();
        w.resource_mut::<Jobs>().0.push(j.clone());
        // Живому миру остаётся не меньше половины ядер.
        let many = (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).clamp(1, list.len());
        let queue = Arc::new(Mutex::new((0..list.len()).collect::<std::collections::VecDeque<_>>()));
        for v in &mut list { let mut k = now.clone(); k.extend(v["knobs"].as_object().cloned().unwrap_or_default()); v["knobs"] = Value::Object(k) }
        let list = Arc::new(list);
        for _ in 0..many {
            let (j, queue, list, g, scene) = (j.clone(), queue.clone(), list.clone(), g.clone(), scene.clone());
            std::thread::spawn(move || loop {
                let Some(n) = queue.lock().unwrap().pop_front() else { return };
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| play(&g.root, &g.project, &scene, hours, step, &list[n], &mut |d| { *j.done[n].lock().unwrap() = d; !j.stop.load(Ordering::SeqCst) }))).unwrap_or(Err("симуляция упала".into()));
                *j.done[n].lock().unwrap() = 1.0;
                *j.out[n].lock().unwrap() = Some(r);
            });
        }
        Ok(id.to_string())
    }
}

