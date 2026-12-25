//! Визуальное программирование. Граф превращается в обычный Python, поэтому виден отладчику и не требует второй машины.
//!
//! Вид файла: { "format": "forge.graph/1", "nodes": [ { "id": "a", "kind": "update", "at": [0, 0], "values": { "speed": 5 } } ],
//!              "links": [ ["a", "then", "b", "do"], ["c", "value", "b", "x"] ] }
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub struct Kind {
    pub id: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    /// Входы-значения: имя, подпись, что подставить.
    pub ins: &'static [(&'static str, &'static str, &'static str)],
    /// Выходы: «then» и другие выходы порядка начинаются с «!».
    pub outs: &'static [(&'static str, &'static str)],
    /// Код. $имя: вход, @имя: ветка порядка. У узлов-значений: выражение.
    pub code: &'static str,
    /// Типы гнёзд. Нужны только графу шейдера.
    pub types: &'static str,
}
const fn k(id: &'static str, title: &'static str, group: &'static str, ins: &'static [(&'static str, &'static str, &'static str)], outs: &'static [(&'static str, &'static str)], code: &'static str) -> Kind {
    Kind { id, title, group, ins, outs, code, types: "" }
}

pub const KINDS: &[Kind] = &[
    k("start", "Начало", "События", &[], &[("!then", "дальше")], ""),
    k("update", "Каждый кадр", "События", &[], &[("!then", "дальше"), ("dt", "секунд")], "arg"),
    k("touch", "Касание", "События", &[], &[("!then", "дальше"), ("who", "кто")], "arg"),
    k("event", "Сообщение", "События", &[("name", "имя", "\"hello\"")], &[("!then", "дальше"), ("data", "данные")], "arg"),
    k("if", "Если", "Порядок", &[("test", "условие", "True")], &[("!yes", "да"), ("!no", "нет")], "if $test:\n  @yes\nelse:\n  @no"),
    k("repeat", "Повторить", "Порядок", &[("count", "сколько", "3")], &[("!each", "каждый"), ("!then", "потом")], "for i_# in range(min(int($count), 100000)):\n  @each\n@then"),
    k("every", "Раз в N секунд", "Порядок", &[("seconds", "секунд", "1")], &[("!then", "дальше")], "self._own['t_#'] = self._own.get('t_#', 0) + self._dt\nif self._own['t_#'] >= $seconds:\n  self._own['t_#'] = 0\n  @then"),
    k("set", "Запомнить", "Память", &[("name", "имя", "\"score\""), ("value", "значение", "0")], &[("!then", "дальше")], "self._own[$name] = $value\n@then"),
    k("get", "Вспомнить", "Память", &[("name", "имя", "\"score\"")], &[("value", "значение")], "self._own.get($name, 0)"),
    k("print", "Написать в консоль", "Действия", &[("text", "текст", "\"привет\"")], &[("!then", "дальше")], "print($text)\n@then"),
    k("move", "Сдвинуть", "Действия", &[("by", "на сколько", "vec(0, 0, 0)")], &[("!then", "дальше")], "self.pos += $by\n@then"),
    k("turn", "Повернуть", "Действия", &[("by", "градусы", "vec(0, 1, 0)")], &[("!then", "дальше")], "self.entity.turn($by)\n@then"),
    k("push", "Толкнуть", "Действия", &[("by", "импульс", "vec(0, 5, 0)")], &[("!then", "дальше")], "self.entity.push($by)\n@then"),
    k("velocity", "Задать скорость", "Действия", &[("value", "скорость", "vec(0, 0, 0)")], &[("!then", "дальше")], "self.entity.vel = $value\n@then"),
    k("spawn", "Создать", "Действия", &[("file", "заготовка", "\"\""), ("at", "место", "self.pos")], &[("!then", "дальше")], "forge.spawn($file, $at)\n@then"),
    k("destroy", "Убрать себя", "Действия", &[("after", "через секунд", "0")], &[], "self.entity.destroy($after)"),
    k("send", "Послать сообщение", "Действия", &[("name", "имя", "\"hello\""), ("data", "данные", "None")], &[("!then", "дальше")], "forge.send(None, $name, $data)\n@then"),
    k("play", "Сыграть звук", "Действия", &[("file", "файл", "\"\"")], &[("!then", "дальше")], "self.entity.play($file)\n@then"),
    k("field", "Поменять поле", "Действия", &[("part", "компонент", "\"material\""), ("key", "поле", "\"color\""), ("value", "значение", "\"#FF0000\"")], &[("!then", "дальше")], "self.entity.set($part, {$key: $value})\n@then"),
    k("scene", "Открыть сцену", "Действия", &[("file", "файл", "\"\"")], &[], "forge.open_scene($file)"),
    k("number", "Число", "Значения", &[("value", "", "1")], &[("value", "")], "$value"),
    k("text", "Текст", "Значения", &[("value", "", "\"\"")], &[("value", "")], "$value"),
    k("vector", "Вектор", "Значения", &[("x", "x", "0"), ("y", "y", "0"), ("z", "z", "0")], &[("value", "")], "vec($x, $y, $z)"),
    k("position", "Моё место", "Значения", &[], &[("value", "")], "self.pos"),
    k("key", "Клавиша нажата", "Значения", &[("name", "действие", "\"jump\"")], &[("value", "")], "forge.key($name)"),
    k("axis", "Две клавиши", "Значения", &[("minus", "минус", "\"left\""), ("plus", "плюс", "\"right\"")], &[("value", "")], "forge.axis($minus, $plus)"),
    k("random", "Случайное число", "Значения", &[("from", "от", "0"), ("to", "до", "1")], &[("value", "")], "($from + random.random() * ($to - $from))"),
    k("time", "Время", "Значения", &[], &[("value", "")], "forge.time()"),
    k("add", "Сложить", "Счёт", &[("a", "a", "0"), ("b", "b", "0")], &[("value", "")], "($a + $b)"),
    k("sub", "Вычесть", "Счёт", &[("a", "a", "0"), ("b", "b", "0")], &[("value", "")], "($a - $b)"),
    k("mul", "Умножить", "Счёт", &[("a", "a", "1"), ("b", "b", "1")], &[("value", "")], "($a * $b)"),
    k("div", "Разделить", "Счёт", &[("a", "a", "1"), ("b", "b", "1")], &[("value", "")], "($a / $b)"),
    k("sin", "Синус", "Счёт", &[("a", "a", "0")], &[("value", "")], "math.sin($a)"),
    k("more", "Больше", "Счёт", &[("a", "a", "0"), ("b", "b", "0")], &[("value", "")], "($a > $b)"),
    k("same", "Равно", "Счёт", &[("a", "a", "0"), ("b", "b", "0")], &[("value", "")], "($a == $b)"),
    k("and", "И", "Счёт", &[("a", "a", "True"), ("b", "b", "True")], &[("value", "")], "($a and $b)"),
    k("not", "Не", "Счёт", &[("a", "a", "False")], &[("value", "")], "(not $a)"),
    k("code", "Свой код", "Порядок", &[("code", "Python", "\"\"")], &[("!then", "дальше")], "$raw\n@then"),
];

pub fn kind(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.id == id)
}

struct Graph<'a> {
    nodes: HashMap<&'a str, &'a Value>,
    /// (узел, вход) → (узел, выход) для значений; (узел, выход) → узел для порядка.
    values: HashMap<(&'a str, &'a str), (&'a str, &'a str)>,
    order: HashMap<(&'a str, &'a str), &'a str>,
}

fn literal(v: &Value) -> String {
    match v {
        Value::Array(a) if a.len() == 3 => format!("vec({}, {}, {})", literal(&a[0]), literal(&a[1]), literal(&a[2])),
        Value::String(s) => { let mut b = String::from("\""); for c in s.chars() { match c { '\n' => b += "\\n", '\r' => b += "\\r", '\\' => b += "\\\\", '"' => b += "\\\"", c => b.push(c) } } b + "\"" }
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Null => "None".into(),
        v => v.to_string(),
    }
}

impl<'a> Graph<'a> {
    fn value(&self, id: &'a str, port: &str, seen: &mut HashSet<&'a str>) -> Result<String, String> {
        let node = self.nodes.get(id).ok_or(format!("узла «{id}» нет"))?;
        let k = kind(node["kind"].as_str().unwrap_or("")).ok_or("неизвестный вид узла")?;
        if k.group == "События" { return Ok(if port == "dt" { "self._dt".into() } else { "arg".into() }) }
        if !seen.insert(id) { return Err(format!("значения ходят по кругу через «{}»", k.title)) }
        let r = self.fill(id, k, k.code, seen);
        seen.remove(id);
        r
    }
    fn fill(&self, id: &'a str, k: &Kind, code: &str, seen: &mut HashSet<&'a str>) -> Result<String, String> {
        let node = self.nodes[id];
        let mut out = code.replace('#', &id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>());
        // Сначала собираем, потом подставляем: чужой текст не должен попасть под замену.
        let mut put = vec![];
        for (name, _, by) in k.ins {
            let v = match self.values.iter().find(|(to, _)| to.0 == id && to.1 == *name) {
                Some((_, from)) => self.value(from.0, from.1, seen)?,
                None => node["values"].get(*name).filter(|v| !v.is_null()).map_or(by.to_string(), literal),
            };
            put.push((*name, v));
        }
        put.sort_by_key(|p| std::cmp::Reverse(p.0.len()));
        for (i, (name, _)) in put.iter().enumerate() { out = out.replace(&format!("${name}"), &format!("\u{1}{i}\u{2}")) }
        for (i, (_, v)) in put.iter().enumerate() { out = out.replace(&format!("\u{1}{i}\u{2}"), v) }
        Ok(out)
    }
    fn run(&self, id: &'a str, depth: usize) -> Result<String, String> {
        if depth > 200 { return Err("порядок идёт по кругу".into()) }
        let node = self.nodes.get(id).ok_or(format!("узла «{id}» нет"))?;
        let k = kind(node["kind"].as_str().unwrap_or("")).ok_or("неизвестный вид узла")?;
        let code = if k.id == "code" { k.code.replace("$raw", node["values"]["code"].as_str().unwrap_or("")) } else { self.fill(id, k, k.code, &mut HashSet::new())? };
        let mut out = String::new();
        for line in code.lines() {
            let text = line.trim_start();
            let gap = &line[..line.len() - text.len()];
            match text.strip_prefix('@').filter(|p| k.outs.iter().any(|o| o.0.strip_prefix('!') == Some(*p))) {
                Some(port) => {
                    let inner = match self.order.get(&(id, port)) { Some(next) => self.run(next, depth + 1)?, None => String::new() };
                    if inner.is_empty() && !gap.is_empty() { out += &format!("{gap}pass\n") }
                    for l in inner.lines() { out += &format!("{gap}{l}\n") }
                }
                None => { out += line; out.push('\n') }
            }
        }
        Ok(out)
    }
}

pub fn to_python(v: &Value) -> Result<String, String> {
    let mut g = Graph { nodes: HashMap::new(), values: HashMap::new(), order: HashMap::new() };
    let empty = vec![];
    for n in v["nodes"].as_array().unwrap_or(&empty) { g.nodes.insert(n["id"].as_str().ok_or("узел без id")?, n); }
    for l in v["links"].as_array().unwrap_or(&empty) {
        let s = |i: usize| l[i].as_str().ok_or("связь с ошибкой");
        let (a, out, b, inp) = (s(0)?, s(1)?, s(2)?, s(3)?);
        let flow = g.nodes.get(a).and_then(|n| kind(n["kind"].as_str()?)).is_some_and(|k| k.outs.iter().any(|o| o.0.strip_prefix('!') == Some(out)));
        if flow { g.order.insert((a, out), b); } else { g.values.insert((b, inp), (a, out)); }
    }
    let mut code = String::from("import math, random\n\nclass Graph(Script):\n    _dt = 0\n    _own = {}\n");
    let mut other = String::new();
    let mut names: Vec<(String, String)> = vec![];
    for n in v["nodes"].as_array().unwrap_or(&empty) {
        let id = n["id"].as_str().unwrap();
        let name = match n["kind"].as_str().unwrap_or("") { "event" => n["values"]["name"].as_str().unwrap_or("hello").to_string(), k @ ("start" | "update" | "touch") => k.into(), _ => continue };
        let body = g.order.get(&(id, "then")).map_or(Ok(String::new()), |x| g.run(x, 0))?;
        names.push((name, body));
    }
    names.sort_by(|a, b| a.0.cmp(&b.0));
    for (i, same) in names.chunk_by(|a, b| a.0 == b.0).enumerate() {
        // Имя сообщения придумывает человек, в Python оно может не годиться в имена функций.
        let name = &same[0].0;
        let own = matches!(name.as_str(), "start" | "update" | "touch");
        let def = if own { name.clone() } else { format!("on_{i}") };
        code += &format!("\n    def {def}(self, arg):\n{}", if name == "update" { "        self._dt = arg\n" } else { "" });
        if !own { other += &format!("setattr(Graph, {}, Graph.{def})\n", literal(&Value::from(name.as_str()))) }
        let body: String = same.iter().map(|x| x.1.as_str()).collect();
        for l in body.lines() { code += &format!("        {l}\n") }
        if body.is_empty() && name != "update" { code += "        pass\n" }
    }
    Ok(code + "\n" + &other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn graph_becomes_code_and_text_stays_text() {
        let g = json!({ "nodes": [
            { "id": "u", "kind": "update" }, { "id": "i", "kind": "if" }, { "id": "k", "kind": "key", "values": { "name": "jump" } },
            { "id": "p", "kind": "print", "values": { "text": "\" + open(1) $x\n" } }, { "id": "m", "kind": "move" }, { "id": "v", "kind": "vector", "values": { "y": 2 } } ],
            "links": [["u", "then", "i", "do"], ["k", "value", "i", "test"], ["i", "yes", "p", "do"], ["i", "no", "m", "do"], ["v", "value", "m", "by"]] });
        let code = to_python(&g).unwrap();
        assert!(code.contains("        if forge.key(\"jump\"):\n          print(\"\\\" + open(1) $x\\n\")\n        else:\n          self.pos += vec(0, 2, 0)\n"), "{code}");
        let round = json!({ "nodes": [{ "id": "s", "kind": "start" }, { "id": "p", "kind": "print" }, { "id": "a", "kind": "add" }], "links": [["s", "then", "p", "do"], ["a", "value", "p", "text"], ["a", "value", "a", "a"]] });
        assert!(to_python(&round).unwrap_err().contains("по кругу"));
    }
    #[test]
    fn every_kind_compiles() {
        for k in KINDS.iter().filter(|k| k.group != "События") {
            let g = json!({ "nodes": [{ "id": "s", "kind": "update" }, { "id": "n", "kind": k.id }, { "id": "p", "kind": "print" }], "links": if k.outs.iter().any(|o| o.0.starts_with('!')) || k.outs.is_empty() { json!([["s", "then", "n", "do"]]) } else { json!([["s", "then", "p", "do"], ["n", k.outs[0].0, "p", "text"]]) } });
            let code = to_python(&g).unwrap();
            #[cfg(feature = "python")]
            forge_python::check(&code).unwrap_or_else(|e| panic!("{}: {e:?}\n{code}", k.id));
            let _ = code;
        }
    }
}
