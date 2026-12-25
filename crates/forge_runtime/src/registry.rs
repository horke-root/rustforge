//! Список компонентов движка. Плагин добавляет свои так же, как встроенные модули.
use bevy::prelude::*;
use forge_core::{Field, Type};
use serde_json::{Map, Value};

pub type Apply = fn(&mut World, Entity, &P);

#[derive(Clone)]
pub struct Component {
    pub id: String,
    pub title: String,
    pub group: String,
    pub about: String,
    pub fields: Vec<Field>,
    pub apply: Apply,
    pub clear: fn(&mut World, Entity),
}

#[derive(Resource, Default)]
pub struct Registry {
    /// В этом порядке компоненты и ставятся: форма раньше столкновений.
    pub list: Vec<Component>,
}

impl Registry {
    pub fn get(&self, id: &str) -> Option<&Component> {
        self.list.iter().find(|c| c.id == id)
    }
}

/// Игра без окна: картинку, звук и частицы только помним, но не создаём.
#[derive(Resource)]
pub struct Dry;
pub fn dry(app: &App) -> bool {
    app.world().contains_resource::<Dry>()
}
/// Компонент, который без окна остаётся записью: сервер, проверка и нейросеть знают его поля.
pub fn add_seen(app: &mut App, id: &str, title: &str, group: &str, about: &str, fields: Vec<Field>, apply: Apply, clear: fn(&mut World, Entity)) {
    if dry(app) { add(app, id, title, group, about, fields, |_, _, _| {}, |_, _| {}) } else { add(app, id, title, group, about, fields, apply, clear) }
}

pub fn add(app: &mut App, id: &str, title: &str, group: &str, about: &str, fields: Vec<Field>, apply: Apply, clear: fn(&mut World, Entity)) {
    app.world_mut().get_resource_or_init::<Registry>().list.push(Component { id: id.into(), title: title.into(), group: group.into(), about: about.into(), fields, apply, clear });
}

// Короткая запись полей: их больше сотни, и читать их надо списком.
pub fn num(key: &str, title: &str, by: f64, min: f64, max: f64) -> Field {
    Field::new(key, Type::Float).title(title).range(min, max).by(by.into())
}
pub fn int(key: &str, title: &str, by: i64, min: i64, max: i64) -> Field {
    Field::new(key, Type::Int).title(title).range(min as f64, max as f64).by(by.into())
}
pub fn flag(key: &str, title: &str, by: bool) -> Field {
    Field::new(key, Type::Bool).title(title).by(by.into())
}
pub fn axes(key: &str, title: &str, by: [f64; 3]) -> Field {
    Field::new(key, Type::Vector).title(title).by(serde_json::json!(by))
}
pub fn color(key: &str, title: &str, by: &str) -> Field {
    Field::new(key, Type::Color).title(title).by(by.into())
}
pub fn text(key: &str, title: &str) -> Field {
    Field::new(key, Type::Text).title(title).by("".into())
}
pub fn asset(key: &str, title: &str, ext: &str) -> Field {
    Field::new(key, Type::Asset).title(title).ext(ext).by("".into())
}
pub fn choice(key: &str, title: &str, options: &[&str]) -> Field {
    Field::new(key, Type::Choice).title(title).options(options).by(options[0].into())
}

/// Значения компонента: чего нет в сцене, берётся из описания.
pub struct P<'a> {
    pub raw: &'a Value,
    pub fields: &'a [Field],
}
impl P<'_> {
    pub fn get(&self, key: &str) -> Value {
        self.raw.get(key).filter(|v| !v.is_null()).cloned().or_else(|| self.fields.iter().find(|f| f.key == key)?.default.clone()).unwrap_or_default()
    }
    pub fn f(&self, key: &str) -> f32 {
        let v = self.get(key).as_f64().unwrap_or(0.0) as f32;
        if v.is_finite() { v } else { 0.0 }
    }
    pub fn b(&self, key: &str) -> bool {
        self.get(key).as_bool().unwrap_or(false)
    }
    pub fn s(&self, key: &str) -> String {
        self.get(key).as_str().unwrap_or("").into()
    }
    pub fn v3(&self, key: &str) -> Vec3 {
        to_vec3(&self.get(key))
    }
    pub fn color(&self, key: &str) -> Color {
        to_color(&self.get(key))
    }
    pub fn map(&self, key: &str) -> Map<String, Value> {
        self.get(key).as_object().cloned().unwrap_or_default()
    }
}

pub fn to_vec3(v: &Value) -> Vec3 {
    // Одно число: одинаково по всем осям.
    if let Some(n) = v.as_f64() {
        return Vec3::splat(n as f32);
    }
    let at = |i: usize| v.get(i).and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.0) as f32;
    Vec3::new(at(0), at(1), at(2))
}
pub fn to_color(v: &Value) -> Color {
    match v {
        Value::String(s) => Srgba::hex(s).map(Color::Srgba).unwrap_or(Color::WHITE),
        Value::Array(a) => {
            let at = |i: usize, by: f32| a.get(i).and_then(Value::as_f64).map_or(by, |n| n as f32);
            Color::linear_rgba(at(0, 1.0), at(1, 1.0), at(2, 1.0), at(3, 1.0))
        }
        _ => Color::WHITE,
    }
}
