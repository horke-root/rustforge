//! Документ JSON, который помнит, как он написан.
//!
//! Правка меняет в тексте только своё место: отступы, комментарии и порядок остального не трогаются.
//! Поэтому в Git видно ровно то, что поменяли, а файлы, написанные руками, остаются такими же.

use serde_json::{Map, Value};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Null,
    Bool,
    Number,
    String,
    Array,
    Object,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    pub span: Range<usize>,
    /// У массива ключ пустой, у объекта: имя поля.
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub key: String,
    pub key_span: Range<usize>,
    pub node: Node,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DocError {
    pub line: usize,
    pub column: usize,
    pub what: String,
}
impl std::fmt::Display for DocError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "строка {}, знак {}: {}", self.line, self.column, self.what)
    }
}
impl std::error::Error for DocError {}

/// Замена куска текста. Её достаточно, чтобы вернуть правку назад и повторить.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    pub at: usize,
    pub old: String,
    pub new: String,
}

#[derive(Clone, Debug)]
pub struct Doc {
    text: String,
    root: Node,
}

const MAX_DEPTH: usize = 128;

impl Doc {
    pub fn parse(text: impl Into<String>) -> Result<Doc, DocError> {
        let text = text.into();
        let mut p = Parser { s: text.as_bytes(), i: 0, text: &text };
        if text.starts_with('\u{feff}') {
            p.i = 3;
        }
        p.space()?;
        let root = p.value(0)?;
        p.space()?;
        if p.i < p.s.len() {
            return Err(p.err("лишнее после конца"));
        }
        Ok(Doc { root, text })
    }

    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn root(&self) -> &Node {
        &self.root
    }

    pub fn node(&self, path: &str) -> Option<&Node> {
        let mut n = &self.root;
        for key in split(path) {
            n = &n.items[find(n, &key)?].node;
        }
        Some(n)
    }
    pub fn has(&self, path: &str) -> bool {
        self.node(path).is_some()
    }
    pub fn get(&self, path: &str) -> Option<Value> {
        self.node(path).map(|n| self.value(n))
    }
    pub fn to_value(&self) -> Value {
        self.value(&self.root)
    }
    pub fn value(&self, n: &Node) -> Value {
        match n.kind {
            Kind::Array => Value::Array(n.items.iter().map(|i| self.value(&i.node)).collect()),
            Kind::Object => Value::Object(n.items.iter().map(|i| (i.key.clone(), self.value(&i.node))).collect::<Map<_, _>>()),
            _ => serde_json::from_str(&self.text[n.span.clone()]).unwrap_or(Value::Null),
        }
    }
    /// Строка файла, где лежит значение: чтобы открыть код на нужном месте.
    pub fn line(&self, path: &str) -> usize {
        self.node(path).map_or(1, |n| self.text[..n.span.start].matches('\n').count() + 1)
    }

    fn splice(&mut self, range: Range<usize>, new: &str) -> Result<Patch, String> {
        let patch = Patch { at: range.start, old: self.text[range.clone()].to_string(), new: new.to_string() };
        self.patch(&patch)?;
        Ok(patch)
    }

    pub fn patch(&mut self, p: &Patch) -> Result<(), String> {
        let end = p.at + p.old.len();
        if self.text.get(p.at..end) != Some(p.old.as_str()) {
            return Err("файл изменился: правку нельзя применить на старое место".into());
        }
        let mut text = String::with_capacity(self.text.len() + p.new.len());
        text.push_str(&self.text[..p.at]);
        text.push_str(&p.new);
        text.push_str(&self.text[end..]);
        *self = Doc::parse(text).map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn revert(&mut self, p: &Patch) -> Result<(), String> {
        self.patch(&Patch { at: p.at, old: p.new.clone(), new: p.old.clone() })
    }

    /// Ставит значение. Нет такого поля: добавляет его; нет промежуточных объектов: создаёт.
    pub fn set(&mut self, path: &str, v: &Value) -> Result<Patch, String> {
        if let Some(n) = self.node(path) {
            let (span, old) = (n.span.clone(), self.value(n));
            // Объект правим по полям, если поменялось одно: остальное сохранит вид.
            if let (Value::Object(a), Value::Object(b)) = (&old, v) {
                let same_keys = a.len() == b.len() && a.keys().all(|k| b.contains_key(k));
                let changed: Vec<_> = a.iter().filter(|(k, x)| b.get(*k) != Some(x)).map(|(k, _)| k.clone()).collect();
                if same_keys && changed.len() == 1 {
                    return self.set(&join(path, &changed[0]), &b[&changed[0]]);
                }
            }
            let flat = !self.text[span.clone()].contains('\n');
            let text = write(v, &self.indent_at(span.start), flat);
            return self.splice(span, &text);
        }
        let (parent, key) = parent(path).ok_or("пустой путь")?;
        match self.node(parent) {
            Some(n) if n.kind == Kind::Array => {
                let at = if key == "-" { n.items.len() } else { key.parse().map_err(|_| format!("«{key}» не номер в списке"))? };
                if at > n.items.len() {
                    return Err(format!("в списке {} элементов, номера {at} нет", n.items.len()));
                }
                self.insert(parent, at, "", v)
            }
            Some(n) if n.kind == Kind::Object => {
                let at = n.items.len();
                self.insert(parent, at, &key, v)
            }
            Some(_) => Err(format!("{parent}: здесь одно значение, поля в него не добавить")),
            None => {
                let mut m = Map::new();
                m.insert(key, v.clone());
                self.set(parent, &Value::Object(m))
            }
        }
    }

    /// Вставка в список или объект на место at, в том же стиле, что у соседей.
    pub fn insert(&mut self, path: &str, at: usize, key: &str, v: &Value) -> Result<Patch, String> {
        let n = self.node(path).ok_or_else(|| format!("нет {path}"))?;
        if !matches!(n.kind, Kind::Array | Kind::Object) {
            return Err(format!("{path}: не список и не объект"));
        }
        if n.kind == Kind::Object && find(n, key).is_some() {
            return Err(format!("поле «{key}» уже есть"));
        }
        let at = at.min(n.items.len());
        let name = if n.kind == Kind::Object { format!("{}: ", Value::from(key)) } else { String::new() };
        if n.items.is_empty() {
            let base = self.indent_at(n.span.start);
            let (open, close) = if n.kind == Kind::Array { ('[', ']') } else { ('{', '}') };
            let inner = format!("{base}  ");
            let body = write(v, &inner, true);
            // Содержимое корня и длинное содержимое начинаем с новой строки.
            let text = if path.is_empty() || body.len() > 100 { format!("{open}\n{inner}{name}{body}\n{base}{close}") } else { format!("{open} {name}{body} {close}") };
            let span = n.span.clone();
            return self.splice(span, &text);
        }
        let start = |i: &Item| if i.key_span.is_empty() { i.node.span.start } else { i.key_span.start };
        let near = &n.items[at.min(n.items.len() - 1)];
        let first = start(near);
        // Соседи стоят каждый на своей строке: новый тоже встаёт на свою.
        let own_line = self.text[..first].rfind('\n').is_some_and(|l| self.text[l + 1..first].trim().is_empty());
        let indent = if own_line { self.indent_at(first) } else { String::new() };
        let flat = !self.text[near.node.span.clone()].contains('\n') || !own_line;
        let gap = if own_line { format!("\n{indent}") } else { " ".to_string() };
        let body = format!("{name}{}", write(v, &indent, flat));
        if at < n.items.len() {
            self.splice(first..first, &format!("{body},{gap}"))
        } else {
            let end = n.items.last().unwrap().node.span.end;
            // Запятая после последнего могла уже стоять.
            let tail = self.text[end..n.span.end].trim_start();
            let comma = if tail.starts_with(',') { "" } else { "," };
            let end = if comma.is_empty() { end + self.text[end..].find(',').unwrap() + 1 } else { end };
            self.splice(end..end, &format!("{comma}{gap}{body}"))
        }
    }

    pub fn remove(&mut self, path: &str) -> Result<Patch, String> {
        let (up, key) = parent(path).ok_or("корень удалить нельзя")?;
        let n = self.node(up).ok_or_else(|| format!("нет {up}"))?;
        let i = find(n, &key).ok_or_else(|| format!("нет {path}"))?;
        let start = |i: &Item| if i.key_span.is_empty() { i.node.span.start } else { i.key_span.start };
        let range = if n.items.len() == 1 {
            n.span.start + 1..n.span.end - 1
        } else if i + 1 < n.items.len() {
            start(&n.items[i])..start(&n.items[i + 1])
        } else {
            n.items[i - 1].node.span.end..n.items[i].node.span.end
        };
        self.splice(range, "")
    }

    pub fn rename(&mut self, path: &str, key: &str) -> Result<Patch, String> {
        let (up, old) = parent(path).ok_or("у корня нет имени")?;
        let n = self.node(up).ok_or_else(|| format!("нет {up}"))?;
        let i = find(n, &old).ok_or_else(|| format!("нет {path}"))?;
        if n.kind != Kind::Object {
            return Err("у элемента списка нет имени".into());
        }
        if old != key && find(n, key).is_some() {
            return Err(format!("поле «{key}» уже есть"));
        }
        let span = n.items[i].key_span.clone();
        self.splice(span, &Value::from(key).to_string())
    }

    /// Переставляет элемент внутри его списка.
    pub fn shift(&mut self, path: &str, to: usize) -> Result<Patch, String> {
        let (up, key) = parent(path).ok_or("корень не переставить")?;
        let (up, before) = (up.to_string(), self.text.clone());
        let v = self.get(path).ok_or_else(|| format!("нет {path}"))?;
        let name = if self.node(&up).unwrap().kind == Kind::Object { key.clone() } else { String::new() };
        self.remove(path)?;
        if let Err(e) = self.insert(&up, to, &name, &v) {
            *self = Doc::parse(before).unwrap();
            return Err(e);
        }
        Ok(diff(&before, &self.text))
    }

    fn indent_at(&self, at: usize) -> String {
        let line = self.text[..at].rfind('\n').map_or(0, |i| i + 1);
        self.text[line..].chars().take_while(|c| *c == ' ' || *c == '\t').collect()
    }

    /// Все простые значения вместе с путями.
    pub fn leaves(&self, visit: &mut dyn FnMut(&str, &Node)) {
        fn go(n: &Node, path: &mut String, visit: &mut dyn FnMut(&str, &Node)) {
            if n.items.is_empty() {
                visit(path, n);
                return;
            }
            for (i, item) in n.items.iter().enumerate() {
                let len = path.len();
                path.push('/');
                if n.kind == Kind::Array { path.push_str(&i.to_string()) } else { path.push_str(&escape(&item.key)) }
                go(&item.node, path, visit);
                path.truncate(len);
            }
        }
        go(&self.root, &mut String::new(), visit);
    }
}

/// Самая короткая замена, превращающая один текст в другой.
pub fn diff(a: &str, b: &str) -> Patch {
    let mut head = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    while !a.is_char_boundary(head) || !b.is_char_boundary(head) {
        head -= 1;
    }
    let room = a.len().min(b.len()) - head;
    let mut tail = a.bytes().rev().zip(b.bytes().rev()).take(room).take_while(|(x, y)| x == y).count();
    while !a.is_char_boundary(a.len() - tail) || !b.is_char_boundary(b.len() - tail) {
        tail -= 1;
    }
    Patch { at: head, old: a[head..a.len() - tail].into(), new: b[head..b.len() - tail].into() }
}

// --- Пути: JSON Pointer, «/0/cost/iron» ---

pub fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}
pub fn split(path: &str) -> Vec<String> {
    path.split('/').skip(1).map(|s| s.replace("~1", "/").replace("~0", "~")).collect()
}
pub fn join(path: &str, key: &str) -> String {
    format!("{path}/{}", escape(key))
}
pub fn parent(path: &str) -> Option<(&str, String)> {
    let i = path.rfind('/')?;
    Some((&path[..i], path[i + 1..].replace("~1", "/").replace("~0", "~")))
}
fn find(n: &Node, key: &str) -> Option<usize> {
    match n.kind {
        Kind::Array => key.parse().ok().filter(|i| *i < n.items.len()),
        Kind::Object => n.items.iter().position(|i| i.key == key),
        _ => None,
    }
}

/// Пишет значение так, как пишут руками: короткое в строку, длинное по полям.
pub fn write(v: &Value, indent: &str, flat: bool) -> String {
    let short = line(v);
    if flat || short.chars().count() + indent.len() <= 110 {
        return short;
    }
    let inner = format!("{indent}  ");
    match v {
        Value::Array(a) => format!("[\n{}\n{indent}]", a.iter().map(|x| format!("{inner}{}", write(x, &inner, false))).collect::<Vec<_>>().join(",\n")),
        Value::Object(m) => format!("{{\n{}\n{indent}}}", m.iter().map(|(k, x)| format!("{inner}{}: {}", Value::from(k.as_str()), write(x, &inner, false))).collect::<Vec<_>>().join(",\n")),
        _ => short,
    }
}
fn line(v: &Value) -> String {
    match v {
        Value::Array(a) => format!("[{}]", a.iter().map(line).collect::<Vec<_>>().join(", ")),
        Value::Object(m) if m.is_empty() => "{}".into(),
        Value::Object(m) => format!("{{ {} }}", m.iter().map(|(k, x)| format!("{}: {}", Value::from(k.as_str()), line(x))).collect::<Vec<_>>().join(", ")),
        // 5.0 пишем как 5: так числа выглядят в файлах, написанных руками.
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
            Some(f) if n.is_f64() => {
                // Ползунки дают f32: лишние знаки вида 0.30000001192 отрезаем.
                let short = f as f32;
                if (short as f64 - f).abs() < 1e-9 { format!("{short}") } else { n.to_string() }
            }
            _ => n.to_string(),
        },
        _ => v.to_string(),
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    text: &'a str,
}
impl Parser<'_> {
    fn err(&self, what: &str) -> DocError {
        let mut at = self.i.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        let before = &self.text[..at];
        DocError { line: before.matches('\n').count() + 1, column: before.rsplit('\n').next().unwrap_or("").chars().count() + 1, what: what.into() }
    }
    fn space(&mut self) -> Result<(), DocError> {
        while let Some(c) = self.s.get(self.i) {
            match c {
                b' ' | b'\t' | b'\r' | b'\n' => self.i += 1,
                b'/' if self.s.get(self.i + 1) == Some(&b'/') => while self.s.get(self.i).is_some_and(|c| *c != b'\n') { self.i += 1 },
                b'/' if self.s.get(self.i + 1) == Some(&b'*') => match self.text[self.i + 2..].find("*/") {
                    Some(n) => self.i += n + 4,
                    None => return Err(self.err("комментарий не закрыт")),
                },
                _ => break,
            }
        }
        Ok(())
    }
    fn value(&mut self, depth: usize) -> Result<Node, DocError> {
        if depth > MAX_DEPTH {
            return Err(self.err("слишком глубокая вложенность"));
        }
        let start = self.i;
        let mut items = vec![];
        let kind = match self.s.get(self.i) {
            Some(b'{' | b'[') => {
                let object = self.s[self.i] == b'{';
                let close = if object { b'}' } else { b']' };
                self.i += 1;
                loop {
                    self.space()?;
                    if self.s.get(self.i) == Some(&close) {
                        self.i += 1;
                        break;
                    }
                    let (mut key, mut key_span) = (String::new(), 0..0);
                    if object {
                        let at = self.i;
                        key = self.string()?;
                        key_span = at..self.i;
                        self.space()?;
                        if self.s.get(self.i) != Some(&b':') {
                            return Err(self.err("нужно двоеточие"));
                        }
                        self.i += 1;
                        self.space()?;
                    }
                    items.push(Item { key, key_span, node: self.value(depth + 1)? });
                    self.space()?;
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(c) if *c == close => {}
                        _ => return Err(self.err("нужна запятая или закрывающая скобка")),
                    }
                }
                if object { Kind::Object } else { Kind::Array }
            }
            Some(b'"') => {
                self.string()?;
                Kind::String
            }
            Some(_) => {
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'+' | b'.')) {
                    self.i += 1;
                }
                match serde_json::from_str::<Value>(&self.text[start..self.i]) {
                    Ok(Value::Null) => Kind::Null,
                    Ok(Value::Bool(_)) => Kind::Bool,
                    Ok(Value::Number(_)) => Kind::Number,
                    _ => {
                        self.i = start;
                        return Err(self.err("непонятное значение"));
                    }
                }
            }
            None => return Err(self.err("файл оборвался")),
        };
        Ok(Node { kind, span: start..self.i, items })
    }
    fn string(&mut self) -> Result<String, DocError> {
        let start = self.i;
        if self.s.get(self.i) != Some(&b'"') {
            return Err(self.err("нужна строка в кавычках"));
        }
        self.i += 1;
        loop {
            match self.s.get(self.i) {
                Some(b'\\') => self.i += 2,
                Some(b'"') => {
                    self.i += 1;
                    break;
                }
                Some(_) => self.i += 1,
                None => {
                    self.i = start;
                    return Err(self.err("строка не закрыта"));
                }
            }
        }
        self.text.get(start..self.i).and_then(|t| serde_json::from_str(t).ok()).ok_or_else(|| {
            self.i = start;
            self.err("ошибка внутри строки")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SHIPS: &str = "[\n  // разведка\n  { \"id\": \"scout\", \"hp\": 120,\n    \"cost\": { \"iron\": 80, \"titanium\": 10 } },\n  { \"id\": \"miner\", \"hp\": 220, \"cost\": {} }\n]\n";

    #[test]
    fn edit_touches_only_its_place() {
        let mut d = Doc::parse(SHIPS).unwrap();
        let p = d.set("/0/hp", &json!(150)).unwrap();
        assert_eq!(d.text(), SHIPS.replace("120", "150"));
        d.revert(&p).unwrap();
        assert_eq!(d.text(), SHIPS);
        d.set("/1/cost/iron", &json!(5)).unwrap();
        assert!(d.text().contains("\"cost\": { \"iron\": 5 }"), "{}", d.text());
        d.set("/0/cost/ice", &json!(1.5)).unwrap();
        assert!(d.text().contains("\"titanium\": 10, \"ice\": 1.5 }"));
        d.set("/1/new/deep", &json!(true)).unwrap();
        assert_eq!(d.get("/1/new/deep"), Some(json!(true)));
        assert!(d.text().contains("// разведка"));
    }

    #[test]
    fn insert_remove_shift_rename_keep_valid_json() {
        let mut d = Doc::parse(SHIPS).unwrap();
        d.insert("", 1, "", &json!({"id": "hauler"})).unwrap();
        assert_eq!(d.get("/1/id"), Some(json!("hauler")));
        assert!(d.text().contains("\n  { \"id\": \"hauler\" },\n"), "{}", d.text());
        d.set("/-", &json!({"id": "last"})).unwrap();
        assert_eq!(d.get("/3/id"), Some(json!("last")));
        let p = d.shift("/3", 0).unwrap();
        assert_eq!(d.get("/0/id"), Some(json!("last")));
        d.revert(&p).unwrap();
        assert_eq!(d.get("/3/id"), Some(json!("last")));
        for _ in 0..4 {
            d.remove("/0").unwrap();
        }
        assert_eq!(d.to_value(), json!([]));
        d.set("/-", &json!(1)).unwrap();
        let mut o = Doc::parse("{\"a\": 1, \"b\": 2}").unwrap();
        o.rename("/a", "x/y").unwrap();
        assert_eq!(o.get("/x~1y"), Some(json!(1)));
        assert!(o.rename("/b", "x/y").is_err());
        o.remove("/b").unwrap();
        assert_eq!(o.text(), "{\"x/y\": 1}");
    }

    #[test]
    fn bad_files_give_a_place_not_a_panic() {
        assert_eq!(Doc::parse("{\n \"a\": }").unwrap_err().line, 2);
        for bad in ["", "[", "{\"a\"", "\"\\", "[1 2]", "tru", "/* x", "{a:1}", "\"\\uD800\"", "[1]]"] {
            assert!(Doc::parse(bad).is_err(), "{bad}");
        }
        assert!(Doc::parse("[".repeat(100_000)).is_err());
        assert!(Doc::parse("[1, 2, ] // хвост").is_ok());
    }

    /// Случайные правки: документ всегда остаётся верным, а отмена возвращает исходный текст до байта.
    #[test]
    fn random_edits_undo_to_the_same_bytes() {
        let mut seed = 7u64;
        let mut rnd = move |n: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % n.max(1) };
        for round in 0..200 {
            let mut d = Doc::parse(SHIPS).unwrap();
            let mut done = vec![];
            for _ in 0..25 {
                let mut paths = vec![];
                d.leaves(&mut |p, _| paths.push(p.to_string()));
                let mut path = paths[rnd(paths.len())].clone();
                if rnd(3) == 0 && let Some((up, _)) = parent(&path) { path = up.to_string(); }
                let v = [json!(1), json!("й\"/~\n"), json!({"a": [1, 2]}), json!([]), json!({}), json!(-0.5)][rnd(6)].clone();
                let r = match rnd(5) {
                    0 => d.remove(&path),
                    1 => d.insert(&path, rnd(4), &format!("k{}", rnd(9)), &v),
                    2 => d.shift(&path, rnd(4)),
                    3 => d.rename(&path, "имя"),
                    _ => d.set(&path, &v),
                };
                done.extend(r.ok());
                assert!(Doc::parse(d.text()).is_ok(), "круг {round}: {}", d.text());
            }
            for p in done.iter().rev() { d.revert(p).unwrap(); }
            assert_eq!(d.text(), SHIPS);
        }
    }
}
