//! Сцена в памяти. Меняется только то, что поменялось в документе, поэтому правки видны сразу и игра не перезапускается.
use crate::registry::{P, Registry, add, axes, num, text, to_vec3, asset};
use crate::{Game, Mode, Step};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use forge_core::{Doc, scene};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

/// Имя сущности в файле сцены.
#[derive(Component, Clone, Debug)]
pub struct SceneId(pub String);

/// Компоненты сущности такими, какими их видит инспектор и скрипт.
#[derive(Component, Clone, Debug, Default)]
pub struct Parts(pub Map<String, Value>);

/// Живёт отдельно от сцены: камера редактора, его сетка.
#[derive(Component)]
pub struct Keep;

#[derive(Resource, Default)]
pub struct Level {
    pub file: String,
    pub map: HashMap<String, Entity>,
    pub problems: Vec<String>,
    /// Какую сцену открыть в следующем кадре.
    pub next: Option<String>,
    parents: HashMap<String, Option<String>>,
}

#[derive(SystemParam)]
pub struct Tree<'w, 's> {
    pub names: Query<'w, 's, (Entity, &'static Name)>,
    pub children: Query<'w, 's, &'static Children>,
}

pub fn plugin(app: &mut App) {
    add(app, "transform", "Положение", "Основа", "Где стоит, как повёрнут и какого размера.", vec![
        axes("position", "Место", [0.0; 3]),
        axes("rotation", "Поворот", [0.0; 3]).help("Градусы: наклон, поворот, крен."),
        axes("scale", "Размер", [1.0; 3]),
    ], |w, e, p| {
        let t = Transform { translation: p.v3("position"), rotation: turn(p.v3("rotation")), scale: p.v3("scale") };
        w.entity_mut(e).insert(t);
    }, |w, e| { w.entity_mut(e).insert(Transform::default()); });
    add(app, "stream", "Подгрузка части мира", "Мир", "Заготовка появляется, когда камера рядом, и исчезает вдали. Так собирают большие миры.", vec![
        asset("scene", "Заготовка", "json"),
        num("radius", "Расстояние", 200.0, 1.0, 100000.0),
    ], |w, e, p| { w.entity_mut(e).insert(Stream { scene: p.s("scene"), radius: p.f("radius"), on: false }); },
       |w, e| { w.entity_mut(e).remove::<Stream>(); });
    add(app, "tag", "Метка", "Основа", "Слова для поиска из скриптов.", vec![text("tags", "Метки").help("Через пробел.")], |_, _, _| {}, |_, _| {});
    app.add_systems(Update, (open_next, stream).chain().in_set(Step::Input));
}

pub fn turn(deg: Vec3) -> Quat {
    Quat::from_euler(EulerRot::YXZ, deg.y.to_radians(), deg.x.to_radians(), deg.z.to_radians())
}
pub fn angles(q: Quat) -> Vec3 {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

/// Ставит или меняет один компонент.
pub fn put(w: &mut World, e: Entity, id: &str, v: Value) -> Result<(), String> {
    let Some(def) = w.resource::<Registry>().get(id).cloned() else { return Err(format!("компонента «{id}» нет: модуль выключен или имя с ошибкой")) };
    if w.get_entity(e).is_err() {
        return Err("сущности уже нет".into());
    }
    (def.apply)(w, e, &P { raw: &v, fields: &def.fields });
    if let Some(mut p) = w.get_mut::<Parts>(e) {
        p.0.insert(id.into(), v);
    }
    Ok(())
}
pub fn drop_part(w: &mut World, e: Entity, id: &str) {
    if let Some(def) = w.resource::<Registry>().get(id).cloned() {
        (def.clear)(w, e);
    }
    if let Some(mut p) = w.get_mut::<Parts>(e) {
        p.0.remove(id);
    }
}

pub fn spawn(w: &mut World, name: &str, id: Option<&str>, parts: &Map<String, Value>) -> Entity {
    let mut e = w.spawn((Name::new(name.to_string()), Transform::default(), Visibility::default(), Parts::default()));
    if let Some(id) = id {
        e.insert(SceneId(id.into()));
    }
    let e = e.id();
    dress(w, e, parts);
    e
}
fn dress(w: &mut World, e: Entity, parts: &Map<String, Value>) -> Vec<String> {
    let order: Vec<String> = w.resource::<Registry>().list.iter().map(|c| c.id.clone()).collect();
    let mut bad = vec![];
    let old = w.get::<Parts>(e).cloned().unwrap_or_default().0;
    for id in old.keys().filter(|k| !parts.contains_key(*k)) {
        drop_part(w, e, id);
    }
    // Форма влияет на столкновения: сменилась форма, обновляем и их.
    let mut again = false;
    for id in &order {
        if let Some(v) = parts.get(id) {
            let changed = old.get(id) != Some(v);
            if changed || (again && matches!(id.as_str(), "collider" | "collider2d" | "material" | "lod")) {
                again |= matches!(id.as_str(), "mesh" | "model" | "sprite" | "transform");
                if let Err(e) = put(w, e, id, v.clone()) { bad.push(e) }
            }
        }
    }
    bad.extend(parts.keys().filter(|k| !order.contains(k)).map(|k| format!("компонент «{k}» неизвестен")));
    bad
}

/// Приводит мир к списку сущностей.
pub fn show(w: &mut World, all: &[scene::Entity]) {
    let mut level = w.remove_resource::<Level>().unwrap_or_default();
    let want: HashSet<&str> = all.iter().map(|e| e.id.as_str()).collect();
    let gone: Vec<String> = level.map.keys().filter(|k| !want.contains(k.as_str())).cloned().collect();
    for id in gone {
        level.remove(w, &id, &want);
    }
    for e in all {
        let id = *level.map.entry(e.id.clone()).or_insert_with(|| blank(w, e));
        if w.get_entity(id).is_err() {
            continue;
        }
        face(w, id, e);
        if w.get::<Parts>(id).is_none_or(|p| p.0 != e.components) {
            level.problems.extend(dress(w, id, &e.components).into_iter().map(|b| format!("{}: {b}", e.name)));
        }
    }
    for e in all {
        if level.parents.get(&e.id) == Some(&e.parent) {
            continue;
        }
        level.parents.insert(e.id.clone(), e.parent.clone());
        let Some(id) = level.map.get(&e.id).copied() else { continue };
        level.hang(w, id, &e.parent);
    }
    w.insert_resource(level);
}

fn blank(w: &mut World, e: &scene::Entity) -> Entity {
    w.spawn((SceneId(e.id.clone()), Name::new(e.name.clone()), Transform::default(), Visibility::default(), Parts::default())).id()
}
/// Имя и видимость.
fn face(w: &mut World, id: Entity, e: &scene::Entity) {
    if w.get::<Name>(id).is_none_or(|n| n.as_str() != e.name) {
        w.entity_mut(id).insert(Name::new(e.name.clone()));
    }
    let see = if e.on { Visibility::Inherited } else { Visibility::Hidden };
    if w.get::<Visibility>(id) != Some(&see) {
        w.entity_mut(id).insert(see);
    }
}
impl Level {
    fn remove(&mut self, w: &mut World, id: &str, want: &HashSet<&str>) {
        let Some(e) = self.map.remove(id) else { return };
        self.parents.remove(id);
        // Дети, которые остаются в сцене, не должны исчезнуть вместе с родителем.
        let stay: Vec<Entity> = w.get::<Children>(e).map(|c| c.iter().filter(|c| w.get::<SceneId>(*c).is_some_and(|s| want.contains(s.0.as_str()))).collect()).unwrap_or_default();
        for c in stay { w.entity_mut(c).remove::<ChildOf>(); }
        if let Ok(x) = w.get_entity_mut(e) { x.despawn() }
    }
    fn hang(&self, w: &mut World, id: Entity, parent: &Option<String>) {
        match parent.as_ref().and_then(|p| self.map.get(p)).copied().filter(|p| w.get_entity(*p).is_ok()) {
            Some(p) => { w.entity_mut(id).insert(ChildOf(p)); }
            None => { w.entity_mut(id).remove::<ChildOf>(); }
        }
    }
}

/// Правка сцены во время игры: меняется только то, чем new отличается от old. Остальное живёт своей жизнью,
/// и то, что игра сама убрала, назад не возвращается.
pub fn change(w: &mut World, old: &[scene::Entity], new: &[scene::Entity]) {
    let mut level = w.remove_resource::<Level>().unwrap_or_default();
    let want: HashSet<&str> = new.iter().map(|e| e.id.as_str()).collect();
    let was: HashMap<&str, &scene::Entity> = old.iter().map(|e| (e.id.as_str(), e)).collect();
    for e in old.iter().filter(|e| !want.contains(e.id.as_str())) { level.remove(w, &e.id, &want) }
    let mut moved = vec![];
    for e in new {
        let Some(old) = was.get(e.id.as_str()) else {
            let id = blank(w, e);
            level.map.insert(e.id.clone(), id);
            face(w, id, e);
            level.problems.extend(dress(w, id, &e.components).into_iter().map(|b| format!("{}: {b}", e.name)));
            moved.push((id, e));
            continue;
        };
        let Some(id) = level.map.get(&e.id).copied().filter(|x| w.get_entity(*x).is_ok()) else { continue };
        if old.name != e.name || old.on != e.on { face(w, id, e) }
        for (k, v) in e.components.iter().filter(|(k, v)| old.components.get(*k) != Some(v)) { let _ = put(w, id, k, v.clone()); }
        for k in old.components.keys().filter(|k| !e.components.contains_key(*k)) { drop_part(w, id, k) }
        if old.parent != e.parent { moved.push((id, e)) }
    }
    // Родитель может стоять в списке ниже ребёнка, поэтому вложенность в конце.
    for (id, e) in moved {
        level.parents.insert(e.id.clone(), e.parent.clone());
        level.hang(w, id, &e.parent);
    }
    w.insert_resource(level);
}

/// Полная очистка: при запуске и остановке игры, при смене сцены.
pub fn clear(w: &mut World) {
    let all: Vec<Entity> = w.query_filtered::<Entity, (With<Parts>, Without<Keep>)>().iter(w).collect();
    for e in all {
        if let Ok(x) = w.get_entity_mut(e) { x.despawn() }
    }
    let mut l = w.resource_mut::<Level>();
    l.map.clear();
    l.parents.clear();
    l.problems.clear();
}

pub fn read(root: &std::path::Path, file: &str) -> Option<Value> {
    Doc::parse(forge_core::disk::read(root, file).ok()?).ok().map(|d| d.to_value())
}

/// Открывает сцену с диска: так работает готовая игра.
pub fn load(w: &mut World, file: &str) -> Result<(), String> {
    let root = w.resource::<Game>().root.clone();
    let v = read(&root, file).ok_or(format!("сцена «{file}» не открылась"))?;
    let (all, bad) = scene::expand(&v, &mut |f| read(&root, f));
    clear(w);
    w.resource_mut::<Level>().file = file.into();
    show(w, &all);
    let mut l = w.resource_mut::<Level>();
    l.problems.extend(bad);
    for p in l.problems.clone() {
        crate::log::push("warn", "сцена", p);
    }
    Ok(())
}

/// Создаёт копию заготовки. Возвращает корень.
pub fn prefab(w: &mut World, file: &str, parts: &Map<String, Value>) -> Result<Entity, String> {
    let root = w.resource::<Game>().root.clone();
    let one = json!({ "entities": [{ "id": "p", "prefab": file, "components": parts }] });
    if read(&root, file).is_none() {
        return Err(format!("заготовка «{file}» не открылась"));
    }
    let (all, _) = scene::expand(&one, &mut |f| read(&root, f));
    let mut made: HashMap<&str, Entity> = HashMap::new();
    for e in &all {
        let name = if e.id == "p" { file.rsplit('/').next().unwrap().split('.').next().unwrap() } else { &e.name };
        made.insert(&e.id, spawn(w, name, None, &e.components));
    }
    for e in &all {
        if let Some(p) = e.parent.as_ref().and_then(|p| made.get(p.as_str())) {
            let p = *p;
            w.entity_mut(made[e.id.as_str()]).insert(ChildOf(p));
        }
    }
    made.get("p").copied().ok_or("заготовка пустая".into())
}

fn open_next(w: &mut World) {
    if let Some(f) = w.resource_mut::<Level>().next.take() && let Err(e) = load(w, &f) {
        crate::log::push("error", "сцена", e);
    }
}

#[derive(Component)]
struct Stream {
    scene: String,
    radius: f32,
    on: bool,
}
fn stream(w: &mut World) {
    if !w.resource::<Mode>().play {
        return;
    }
    let eyes: Vec<Vec3> = w.query_filtered::<&GlobalTransform, With<crate::visual::GameCamera>>().iter(w).map(|t| t.translation()).collect();
    let Some(eye) = eyes.first().copied() else { return };
    let mut todo = vec![];
    for (e, mut s, t) in w.query::<(Entity, &mut Stream, &GlobalTransform)>().iter_mut(w) {
        let d = t.translation().distance(eye);
        // Запас в пятую часть: на границе мир не мигает.
        if !s.on && d < s.radius || s.on && d > s.radius * 1.2 {
            s.on = !s.on;
            todo.push((e, s.on.then(|| s.scene.clone())));
        }
    }
    for (e, file) in todo {
        match file {
            Some(f) => match prefab(w, &f, &Map::new()) {
                Ok(p) => { w.entity_mut(p).insert(ChildOf(e)); }
                Err(x) => crate::log::push("error", "подгрузка", x),
            },
            None => { w.entity_mut(e).despawn_related::<Children>(); }
        }
    }
}

/// Записывает место сущности обратно в вид «как в сцене».
pub fn place(t: &Transform) -> Value {
    let r = |v: Vec3, k: f32| json!([(v.x * k).round() / k, (v.y * k).round() / k, (v.z * k).round() / k]);
    json!({ "position": r(t.translation, 1000.0), "rotation": r(angles(t.rotation), 100.0), "scale": r(t.scale, 1000.0) })
}
pub fn scale_of(v: &Value) -> Vec3 {
    v.get("scale").map_or(Vec3::ONE, to_vec3)
}

/// Место в мире прямо сейчас, не дожидаясь конца кадра.
pub fn world(w: &World, e: Entity) -> GlobalTransform {
    let own = w.get::<Transform>(e).copied().unwrap_or_default();
    match w.get::<ChildOf>(e) { Some(p) => world(w, p.parent()).mul_transform(own), None => own.into() }
}
