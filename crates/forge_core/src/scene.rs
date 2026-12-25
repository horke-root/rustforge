//! Сцена: список сущностей, у каждой id, имя, родитель и набор компонентов.
//! Плоский список, а не дерево: перенос в другого родителя меняет одну строку, и Git сливает правки двух людей.

use crate::doc::join;
use crate::workspace::{Op, Workspace};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

pub const FORMAT: &str = "forge.scene/1";
const PREFAB_DEPTH: usize = 8;

pub fn blank() -> Value {
    json!({ "format": FORMAT, "entities": [
        { "id": "camera", "name": "Камера", "components": { "transform": { "position": [0, 3, 8], "rotation": [-15, 0, 0] }, "camera": {} } },
        { "id": "sun", "name": "Солнце", "components": { "transform": { "rotation": [-50, 35, 0] }, "light": { "kind": "sun" } } }
    ] })
}

/// Сущность, готовая к показу: заготовки уже раскрыты.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    pub on: bool,
    pub components: Map<String, Value>,
    /// Номер в файле сцены; у содержимого заготовки его нет.
    pub index: Option<usize>,
}

pub fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Читает сцену и раскрывает заготовки. load даёт содержимое файла заготовки.
pub fn expand(scene: &Value, load: &mut dyn FnMut(&str) -> Option<Value>) -> (Vec<Entity>, Vec<String>) {
    let (mut out, mut bad) = (vec![], vec![]);
    unfold(scene, "", None, load, 0, &mut out, &mut bad);
    // Неизвестный или закольцованный родитель не должен прятать сущность.
    let ids: HashMap<String, Option<String>> = out.iter().map(|e| (e.id.clone(), e.parent.clone())).collect();
    for e in &mut out {
        let (mut at, mut seen) = (e.parent.clone(), HashSet::from([e.id.clone()]));
        while let Some(p) = at {
            if !ids.contains_key(&p) || !seen.insert(p.clone()) {
                bad.push(format!("{}: родитель «{p}» не найден или стоит по кругу", e.name));
                e.parent = None;
                break;
            }
            at = ids[&p].clone();
        }
    }
    (out, bad)
}

fn unfold(scene: &Value, prefix: &str, root: Option<&str>, load: &mut dyn FnMut(&str) -> Option<Value>, depth: usize, out: &mut Vec<Entity>, bad: &mut Vec<String>) {
    let mut seen = HashSet::new();
    for (i, e) in scene.get("entities").and_then(Value::as_array).into_iter().flatten().enumerate() {
        let id = text(e, "id");
        if id.is_empty() || !seen.insert(id.to_string()) {
            bad.push(format!("сущность {i}: пустой или повторный id «{id}»"));
            continue;
        }
        let full = format!("{prefix}{id}");
        let parent = text(e, "parent");
        let mut components = e.get("components").and_then(Value::as_object).cloned().unwrap_or_default();
        let prefab = text(e, "prefab");
        if !prefab.is_empty() {
            match (depth < PREFAB_DEPTH).then(|| load(prefab)).flatten() {
                Some(inner) => {
                    let inside = format!("{full}/");
                    // Корень заготовки сливается с самой сущностью: её компоненты поверх.
                    let at = out.len();
                    unfold(&inner, &inside, Some(&full), load, depth + 1, out, bad);
                    if let Some(first) = out.get(at).filter(|f| f.parent.as_deref() == Some(&full)).cloned() {
                        for (k, v) in first.components {
                            let own = components.remove(&k);
                            components.insert(k, merge(v, own));
                        }
                        for x in &mut out[at..] {
                            if x.parent.as_deref() == Some(&first.id) {
                                x.parent = Some(full.clone());
                            }
                        }
                        out.remove(at);
                    }
                }
                None => bad.push(format!("{}: заготовка «{prefab}» не открылась", text(e, "name"))),
            }
        }
        out.push(Entity {
            id: full,
            name: if text(e, "name").is_empty() { id.into() } else { text(e, "name").into() },
            parent: if parent.is_empty() { root.map(Into::into) } else { Some(format!("{prefix}{parent}")) },
            on: e.get("on") != Some(&Value::Bool(false)),
            components,
            index: prefix.is_empty().then_some(i),
        });
    }
}

/// Свои поля поверх полей заготовки.
fn merge(base: Value, over: Option<Value>) -> Value {
    match (base, over) {
        (Value::Object(mut a), Some(Value::Object(b))) => {
            a.extend(b);
            Value::Object(a)
        }
        (a, b) => b.unwrap_or(a),
    }
}

// --- Правки сцены. Каждая даёт список операций: их можно отменить одним шагом. ---

fn list(ws: &mut Workspace, file: &str) -> Result<Vec<Value>, String> {
    Ok(ws.doc(file)?.get("/entities").and_then(|v| v.as_array().cloned()).ok_or("это не сцена")?)
}
pub fn index(ws: &mut Workspace, file: &str, id: &str) -> Result<usize, String> {
    list(ws, file)?.iter().position(|e| text(e, "id") == id).ok_or(format!("сущности «{id}» нет"))
}
pub fn path(index: usize) -> String {
    format!("/entities/{index}")
}
fn free_id(taken: &HashSet<String>, name: &str) -> String {
    let base: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let base = if base.trim_matches('-').is_empty() { "entity".into() } else { base };
    (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|id| !taken.contains(id)).unwrap()
}
fn ids(all: &[Value]) -> HashSet<String> {
    all.iter().map(|e| text(e, "id").to_string()).collect()
}
/// Сущность вместе со всеми потомками: номера в файле.
fn family(all: &[Value], id: &str) -> Vec<usize> {
    let mut found: HashSet<&str> = HashSet::from([id]);
    loop {
        let n = found.len();
        for e in all {
            if found.contains(text(e, "parent")) {
                found.insert(text(e, "id"));
            }
        }
        if n == found.len() {
            break;
        }
    }
    (0..all.len()).filter(|i| found.contains(text(&all[*i], "id"))).collect()
}

pub fn add(ws: &mut Workspace, file: &str, name: &str, parent: &str, components: Value) -> Result<String, String> {
    let all = list(ws, file)?;
    let id = free_id(&ids(&all), name);
    let mut e = json!({ "id": id, "name": name });
    if !parent.is_empty() {
        e["parent"] = json!(parent);
    }
    e["components"] = components;
    ws.edit(&format!("Создать «{name}»"), vec![Op::set(file, "/entities/-", e)])?;
    Ok(id)
}

pub fn remove(ws: &mut Workspace, file: &str, id: &str) -> Result<(), String> {
    let all = list(ws, file)?;
    index(ws, file, id)?;
    let ops = family(&all, id).into_iter().rev().map(|i| Op::remove(file, &path(i))).collect();
    ws.edit("Удалить сущность", ops)
}

pub fn duplicate(ws: &mut Workspace, file: &str, id: &str) -> Result<String, String> {
    let all = list(ws, file)?;
    index(ws, file, id)?;
    let (mut taken, mut names) = (ids(&all), HashMap::new());
    let kin = family(&all, id);
    for i in &kin {
        let old = text(&all[*i], "id");
        let new = free_id(&taken, old.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('-'));
        taken.insert(new.clone());
        names.insert(old.to_string(), new);
    }
    let ops = kin.iter().map(|i| {
        let mut e = all[*i].clone();
        e["id"] = json!(names[text(&e, "id")]);
        if let Some(p) = names.get(text(&e, "parent")) {
            e["parent"] = json!(p);
        }
        Op::set(file, "/entities/-", e)
    });
    let ops = ops.collect();
    ws.edit("Копировать сущность", ops)?;
    Ok(names[id].clone())
}

pub fn reparent(ws: &mut Workspace, file: &str, id: &str, parent: &str) -> Result<(), String> {
    let all = list(ws, file)?;
    let i = index(ws, file, id)?;
    if family(&all, id).iter().any(|k| text(&all[*k], "id") == parent) {
        return Err("сущность нельзя вложить в саму себя".into());
    }
    let p = join(&path(i), "parent");
    if parent.is_empty() {
        return if all[i].get("parent").is_some() { ws.edit("Вынести в корень", vec![Op::remove(file, &p)]) } else { Ok(()) };
    }
    index(ws, file, parent)?;
    ws.edit("Сменить родителя", vec![Op::set(file, &p, json!(parent))])
}
