//! Описание полей: по нему редактор сам строит удобные меню, а проверка ищет ошибки.
//! Описание необязательно: чего не описали, движок угадывает по значению.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Type {
    #[default]
    Any,
    Bool,
    Int,
    Float,
    Text,
    /// Многострочный текст.
    Long,
    /// Доли от 0 до 1 списком или строка «#RRGGBB»: как уже записано в файле.
    Color,
    Vector,
    /// Одно из options.
    Choice,
    /// id из другой таблицы (refer).
    Ref,
    /// Путь к файлу или имя модели (ext: расширения).
    Asset,
    List,
    Map,
    Object,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Field {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub help: String,
    #[serde(rename = "type")]
    pub kind: Type,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unit: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Таблица, на которую ссылается значение или ключи словаря.
    #[serde(rename = "ref", skip_serializing_if = "String::is_empty")]
    pub refer: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ext: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// Поля объекта; у списка и словаря: описание одного элемента (первое поле).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
}

impl Field {
    pub fn new(key: &str, kind: Type) -> Field {
        Field { key: key.into(), kind, ..Default::default() }
    }
    pub fn title(mut self, t: &str) -> Field {
        self.title = t.into();
        self
    }
    pub fn help(mut self, t: &str) -> Field {
        self.help = t.into();
        self
    }
    pub fn range(mut self, a: f64, b: f64) -> Field {
        (self.min, self.max) = (Some(a), Some(b));
        self
    }
    pub fn by(mut self, v: Value) -> Field {
        self.default = Some(v);
        self
    }
    pub fn options(mut self, o: &[&str]) -> Field {
        self.options = o.iter().map(|s| s.to_string()).collect();
        self
    }
    pub fn ext(mut self, e: &str) -> Field {
        self.ext = e.into();
        self
    }
    pub fn name(&self) -> &str {
        if self.title.is_empty() { &self.key } else { &self.title }
    }
    pub fn field(&self, key: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.key == key)
    }

    /// Описание поля, которого никто не описал: по его значению.
    pub fn infer(key: &str, v: &Value) -> Field {
        let kind = match v {
            Value::Null => Type::Any,
            Value::Bool(_) => Type::Bool,
            Value::Number(n) => if n.is_f64() { Type::Float } else { Type::Int },
            Value::String(s) if is_hex(s) => Type::Color,
            Value::String(s) if s.contains('\n') || s.chars().count() > 80 => Type::Long,
            Value::String(_) => Type::Text,
            Value::Array(a) if (2..=4).contains(&a.len()) && a.iter().all(Value::is_number) => {
                let low = key.to_lowercase();
                if a.len() > 2 && (low.contains("color") || low.contains("цвет")) { Type::Color } else { Type::Vector }
            }
            Value::Array(_) => Type::List,
            Value::Object(_) => Type::Object,
        };
        Field::new(key, kind)
    }

    /// Чем заполнить новое поле.
    pub fn blank(&self) -> Value {
        if let Some(v) = &self.default {
            return v.clone();
        }
        match self.kind {
            Type::Bool => json!(false),
            Type::Int => json!(self.min.unwrap_or(0.0).max(0.0) as i64),
            Type::Float => json!(self.min.unwrap_or(0.0).max(0.0)),
            Type::Vector => json!([0, 0, 0]),
            Type::Color => json!([1, 1, 1]),
            Type::List => json!([]),
            Type::Map => json!({}),
            Type::Object => Value::Object(self.fields.iter().filter(|f| f.required || f.default.is_some()).map(|f| (f.key.clone(), f.blank())).collect()),
            Type::Choice => json!(self.options.first().cloned().unwrap_or_default()),
            Type::Any => Value::Null,
            _ => json!(""),
        }
    }

    /// Чем значение не нравится; пусто: всё хорошо. Ссылки и файлы проверяет Workspace.
    pub fn check(&self, v: &Value) -> Option<String> {
        let ok = match self.kind {
            Type::Any => true,
            Type::Bool => v.is_boolean(),
            Type::Int => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
            Type::Float => v.is_number(),
            Type::Text | Type::Long | Type::Ref | Type::Asset => v.is_string(),
            Type::Choice => v.as_str().is_some_and(|s| self.options.iter().any(|o| o == s)),
            Type::Color => v.as_str().is_some_and(is_hex) || numbers(v, 3..=4),
            Type::Vector => numbers(v, 2..=4),
            Type::List => v.is_array(),
            Type::Map | Type::Object => v.is_object(),
        };
        if !ok {
            return Some(match self.kind {
                Type::Choice => format!("нужно одно из: {}", self.options.join(", ")),
                k => format!("ожидалось {}", k.about()),
            });
        }
        // У списка и словаря пределы это число записей.
        if let Some(n) = v.as_array().map(Vec::len).or(v.as_object().map(|m| m.len())) && matches!(self.kind, Type::List | Type::Map) {
            if self.min.is_some_and(|m| (n as f64) < m) { return Some(format!("записей {n}, нужно не меньше {}", self.min?)) }
            if self.max.is_some_and(|m| n as f64 > m) { return Some(format!("записей {n}, нужно не больше {}", self.max?)) }
            return None;
        }
        let n = v.as_f64()?;
        if self.min.is_some_and(|m| n < m) || self.max.is_some_and(|m| n > m) {
            return Some(format!("{n} вне пределов {}…{}", self.min.map_or("".into(), |m| m.to_string()), self.max.map_or("".into(), |m| m.to_string())));
        }
        None
    }
}

impl Type {
    pub fn about(self) -> &'static str {
        match self {
            Type::Any => "что угодно",
            Type::Bool => "да или нет",
            Type::Int => "целое число",
            Type::Float => "число",
            Type::Text | Type::Long => "текст",
            Type::Color => "цвет",
            Type::Vector => "вектор",
            Type::Choice => "вариант из списка",
            Type::Ref => "ссылка",
            Type::Asset => "файл",
            Type::List => "список",
            Type::Map => "словарь",
            Type::Object => "набор полей",
        }
    }
}

pub fn is_hex(s: &str) -> bool {
    matches!(s.len(), 7 | 9) && s.starts_with('#') && s[1..].bytes().all(|c| c.is_ascii_hexdigit())
}
fn numbers(v: &Value, len: std::ops::RangeInclusive<usize>) -> bool {
    v.as_array().is_some_and(|a| len.contains(&a.len()) && a.iter().all(Value::is_number))
}
