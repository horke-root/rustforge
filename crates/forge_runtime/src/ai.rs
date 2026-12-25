//! Модели внутри игры: вопросы из скриптов и самостоятельные агенты.
//!
//! Агент думает по кругу: скрипт рассказывает, что он видит (observe), модель выбирает одно из разрешённых действий,
//! скрипт его выполняет (act). Модель только предлагает: сделать может лишь то, что разрешил скрипт.
use crate::registry::*;
use crate::{Game, Step, script};
use bevy::prelude::*;
use forge_ai::{Ask, Desk, Local, Remote, Running, Turn};
use forge_core::{Field, Type};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Resource)]
pub struct Minds {
    pub desk: Desk,
    /// Чей вопрос: сущность, имя ответа.
    wait: HashMap<u64, (Option<Entity>, String)>,
    _local: Vec<Running>,
}

#[derive(Component)]
struct Mind {
    goal: String,
    model: String,
    every: f32,
    left: f32,
    busy: bool,
    actions: Vec<(String, String)>,
    past: Vec<String>,
}

pub fn plugin(app: &mut App) {
    let set = app.world().resource::<Game>().project.settings.get("ai").cloned().unwrap_or_default();
    let mut desk = Desk::new(set["parallel"].as_u64().unwrap_or(2) as usize);
    let mut local = vec![];
    for (name, v) in set["models"].as_object().into_iter().flatten() {
        // «local»: сами запускаем llama.cpp, на видеокарте или процессоре. Иначе адрес готового сервера.
        if v.get("local").is_some() {
            match serde_json::from_value::<Local>(v["local"].clone()).map_err(|e| e.to_string()).and_then(|l| l.start()) {
                Ok((run, r)) => { local.push(run); desk.models.insert(name.clone(), Arc::new(r)); }
                Err(e) => crate::log::push("warn", "ИИ", format!("{name}: {e}")),
            }
        } else {
            match serde_json::from_value::<Remote>(v.clone()) { Ok(r) => { desk.models.insert(name.clone(), Arc::new(r)); } Err(e) => crate::log::push("warn", "ИИ", format!("{name}: {e}")) }
        }
    }
    if desk.models.is_empty() {
        desk.models.insert("local".into(), Arc::new(Remote::default()));
    }
    app.insert_resource(Minds { desk, wait: HashMap::new(), _local: local });
    add(app, "mind", "Самостоятельный агент", "ИИ", "Модель сама решает, что делать. Скрипт на той же сущности описывает, что видно (observe), и выполняет выбранное (act).", vec![
        Field::new("goal", Type::Long).title("Цель и характер").by("Ты осторожный сторож. Береги базу.".into()),
        text("model", "Модель").help("Имя из настроек проекта. Пусто: первая."),
        num("every", "Думать раз в, секунд", 5.0, 0.2, 3600.0),
        Field { fields: vec![Field::new("", Type::Text)], ..Field::new("actions", Type::Map).title("Разрешённые действия").help("Имя и что оно делает.").by(json!({ "wait": "ничего не делать" })) },
    ], |w, e, p| {
        let actions = p.map("actions").into_iter().map(|(k, v)| (k, v.as_str().unwrap_or("").to_string())).collect();
        w.entity_mut(e).insert(Mind { goal: p.s("goal"), model: p.s("model"), every: p.f("every"), left: 0.5, busy: false, actions, past: vec![] });
    }, |w, e| { w.entity_mut(e).remove::<Mind>(); });
    app.world_mut().resource_mut::<crate::host::Calls>().add("ask_ai", "вопрос, имя_ответа?, настройки?", "Спрашивает модель и не ждёт. Ответ придёт скрипту функцией (по умолчанию answer) таблицей {text, error}. Настройки: model, system, tokens, temperature, schema, order.", |w, a| {
        let (q, name) = (a.s(0)?.to_string(), a.get(1).as_str().unwrap_or("answer").to_string());
        let o = a.get(2);
        let mut turns = vec![];
        if let Some(s) = o["system"].as_str() { turns.push(Turn::new("system", s)) }
        turns.push(Turn::new("user", q));
        let ask = Ask { turns, schema: o.get("schema").cloned(), max_tokens: o["tokens"].as_u64().unwrap_or(300) as u32, temperature: o["temperature"].as_f64().unwrap_or(0.7) as f32 };
        let me = a.me;
        let mut m = w.resource_mut::<Minds>();
        let id = m.desk.ask(o["model"].as_str().unwrap_or(""), ask, o["order"].as_i64().unwrap_or(1) as i32)?;
        m.wait.insert(id, (me, name));
        Ok(json!(id))
    });
    app.add_systems(Update, think.in_set(Step::Systems).run_if(crate::runs));
}

pub fn schema(actions: &[(String, String)]) -> Value {
    json!({ "type": "object", "properties": {
        "thought": { "type": "string", "maxLength": 200 },
        "action": { "type": "string", "enum": actions.iter().map(|a| &a.0).collect::<Vec<_>>() },
        "value": { "type": "string", "maxLength": 200 }
    }, "required": ["thought", "action", "value"], "additionalProperties": false })
}

fn think(w: &mut World) {
    for a in w.resource::<Minds>().desk.poll() {
        let Some((to, name)) = w.resource_mut::<Minds>().wait.remove(&a.id) else { continue };
        if name != "\0mind" {
            let v = match a.result { Ok(t) => json!({ "text": t, "error": null }), Err(e) => json!({ "text": null, "error": e }) };
            w.resource_mut::<crate::host::Mail>().0.push((to, name, v));
            continue;
        }
        let Some(e) = to else { continue };
        let Some(mut m) = w.get_mut::<Mind>(e) else { continue };
        m.busy = false;
        m.left = m.every;
        let v: Value = match a.result.and_then(|t| serde_json::from_str(&t).map_err(|_| format!("модель ответила не по форме: {t}"))) { Ok(v) => v, Err(x) => { crate::log::push("warn", "агент", x); continue } };
        let act = v["action"].as_str().unwrap_or("").to_string();
        // Схема уже ограничила ответ, но верить модели на слово нельзя.
        if !m.actions.iter().any(|x| x.0 == act) {
            crate::log::push("warn", "агент", format!("действие «{act}» не разрешено"));
            continue;
        }
        let r = script::ask(w, e, "act", &json!({ "action": act, "value": v["value"], "thought": v["thought"] }));
        let line = format!("{act} {}: {}", v["value"].as_str().unwrap_or(""), match r { Ok(Value::Null) => "сделано".into(), Ok(v) => v.to_string(), Err(x) => format!("ошибка {x}") });
        if let Some(mut m) = w.get_mut::<Mind>(e) { m.past.push(line); if m.past.len() > 8 { m.past.remove(0); } }
    }
    let dt = w.resource::<Time>().delta_secs();
    let mut todo = vec![];
    for (e, mut m) in w.query::<(Entity, &mut Mind)>().iter_mut(w) {
        if !m.busy {
            m.left -= dt;
            if m.left <= 0.0 { m.busy = true; todo.push(e) }
        }
    }
    for e in todo {
        let see = script::ask(w, e, "observe", &Value::Null).unwrap_or_default();
        let m = w.get::<Mind>(e).unwrap();
        let list = m.actions.iter().map(|a| format!("- {}: {}", a.0, a.1)).collect::<Vec<_>>().join("\n");
        let turns = vec![
            Turn::new("system", format!("{}\n\nВыбери одно действие. Доступны:\n{list}\nОтвечай только JSON.", m.goal)),
            Turn::new("user", format!("Что видно: {see}\nНедавно: {}", m.past.join("; "))),
        ];
        let (model, ask) = (m.model.clone(), Ask { turns, schema: Some(schema(&m.actions)), max_tokens: 300, temperature: 0.6 });
        let mut minds = w.resource_mut::<Minds>();
        match minds.desk.ask(&model, ask, 0) {
            Ok(id) => { minds.wait.insert(id, (Some(e), "\0mind".into())); }
            Err(x) => { crate::log::push("warn", "агент", x); if let Some(mut m) = w.get_mut::<Mind>(e) { m.busy = false; m.left = m.every } }
        }
    }
}
