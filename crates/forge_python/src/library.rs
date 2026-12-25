//! Встроенные функции, методы, модули math и random. Наружу отсюда хода нет.
use crate::parser::Op;
use crate::value::*;
use crate::vm::{Vm, cut};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

const TYPES: [&str; 12] = ["int", "float", "str", "bool", "list", "tuple", "dict", "set", "range", "type", "object", "vec"];
type Act = fn(&mut Vm, &Args) -> R;
type Table = HashMap<(&'static str, &'static str), &'static Native>;

/// Ключ: тип или модуль и имя. У простых функций первая часть пуста.
static ALL: LazyLock<Table> = LazyLock::new(|| {
    let mut t = Table::new();
    let mut add = |name: &'static str, act: Act, names: &'static [&'static str]| { let key = if name == "object.__init__" { ("", name) } else { name.split_once('.').unwrap_or(("", name)) }; t.insert(key, Box::leak(Box::new(Native { name, act, names }))); };
    basic(&mut add);
    texts(&mut add);
    lists(&mut add);
    numbers(&mut add);
    vectors(&mut add);
    t
});
pub fn function(name: &str) -> Option<&'static Native> { find("", name) }
fn find(of: &str, name: &str) -> Option<&'static Native> { ALL.get(&(of, name)).copied() }
pub fn method(of: &str, name: &str) -> Option<&'static Native> { find(of, name).filter(|_| !matches!(of, "" | "math" | "random")) }
/// Имена всего встроенного: для подсветки и подсказок редактора.
pub fn names() -> Vec<&'static str> { let mut l: Vec<_> = ALL.values().map(|n| n.name).filter(|n| !n.contains("__")).collect(); l.sort(); l }

pub fn errors() -> HashMap<&'static str, Rc<Class>> {
    let root = Class::new("Exception", None, true);
    let init = Value::Native(ALL[&("Exception", "__init__")]);
    root.of.borrow_mut().insert("__init__".into(), init);
    let mut d = HashMap::from([("Exception", root.clone()), ("BaseException", root)]);
    for (name, of) in [("ArithmeticError", "Exception"), ("LookupError", "Exception"), ("ValueError", "Exception"), ("TypeError", "Exception"), ("AttributeError", "Exception"), ("NameError", "Exception"), ("RuntimeError", "Exception"), ("AssertionError", "Exception"), ("ImportError", "Exception"), ("SyntaxError", "Exception"), ("StopIteration", "Exception"), ("OSError", "Exception"),
        ("ZeroDivisionError", "ArithmeticError"), ("OverflowError", "ArithmeticError"), ("KeyError", "LookupError"), ("IndexError", "LookupError"), ("UnboundLocalError", "NameError"), ("NotImplementedError", "RuntimeError"), ("ModuleNotFoundError", "ImportError")] {
        let c = Class::new(name, Some(d[of].clone()), true);
        d.insert(name, c);
    }
    d
}
pub fn modules() -> HashMap<&'static str, Rc<Module>> {
    let mut all = HashMap::new();
    for of in ["math", "random"] {
        let mut m = Globals::default();
        let mut put = |k: &str, v: Value| { m.insert(k.into(), Rc::new(Slot(RefCell::new(Some(v))))); };
        for ((o, k), n) in ALL.iter() { if *o == of { put(k, Value::Native(n)) } }
        if of == "math" { for (k, v) in [("pi", std::f64::consts::PI), ("tau", std::f64::consts::TAU), ("e", std::f64::consts::E), ("inf", f64::INFINITY), ("nan", f64::NAN)] { put(k, v.into()) } }
        all.insert(of, Rc::new(Module { name: of.into(), of: RefCell::new(m), open: false }));
    }
    all
}

// --- Помощники ---

impl Vm {
    pub fn str_arg(&self, a: &Args, i: usize, f: &str) -> R<Rc<str>> { if let Some(Value::Str(s)) = a.list.get(i) { Ok(s.clone()) } else { Err(self.fail("TypeError", format!("{f}: нужна строка, а здесь {}", a.at(i).kind()))) } }
    fn wrong<X>(&self, f: &str, a: &Args) -> R<X> { Err(self.fail("TypeError", format!("{f}: не тот тип, {}", a.at(0).kind()))) }

    /// Своя сортировка слиянием: сравнение может быть кодом программы и может ошибиться.
    fn sort(&mut self, items: Vec<Value>, key: Option<Value>, back: bool) -> R<Vec<Value>> {
        self.charge(items.len() * 96)?;
        let mut x = Vec::with_capacity(items.len());
        for v in items { let k = match &key { Some(k) if !k.is_none() => self.invoke(k, Args::of(vec![v.clone()]), None)?, _ => v.clone() }; x.push((k, v)) }
        let mut w = 1;
        while w < x.len() {
            let mut y = Vec::with_capacity(x.len());
            for lo in (0..x.len()).step_by(2 * w) {
                let (mid, hi) = ((lo + w).min(x.len()), (lo + 2 * w).min(x.len()));
                let (mut i, mut j) = (lo, mid);
                while i < mid || j < hi {
                    let left = i < mid && (j >= hi || !if back { self.less(&x[i].0, &x[j].0, false)? } else { self.less(&x[j].0, &x[i].0, false)? });
                    y.push(if left { i += 1; x[i - 1].clone() } else { j += 1; x[j - 1].clone() });
                }
            }
            x = y;
            w *= 2;
        }
        Ok(x.into_iter().map(|p| p.1).collect())
    }
    fn best(&mut self, a: &Args, max: bool) -> R {
        let key = a.name("key").filter(|k| !k.is_none());
        let of = if a.len() == 1 { a.at(0) } else { self.tuple(a.list.clone())? };
        let w = self.over(&of)?;
        let Some(mut best) = self.step(&w)? else { return a.name("default").ok_or_else(|| self.fail("ValueError", if max { "max: список пуст" } else { "min: список пуст" })) };
        let by = |vm: &mut Vm, v: &Value| match &key { Some(k) => vm.invoke(k, Args::of(vec![v.clone()]), None), None => Ok(v.clone()) };
        let mut top = by(self, &best)?;
        while let Some(x) = self.step(&w)? { let k = by(self, &x)?; if if max { self.less(&top, &k, false)? } else { self.less(&k, &top, false)? } { (best, top) = (x, k) } }
        Ok(best)
    }
    fn to_int(&self, v: &Value, radix: Option<Value>) -> R {
        if let Value::Str(s) = v {
            let t = s.trim().replace('_', "");
            let by = match radix { Some(r) => self.whole(&r, "int")?, None => 10 };
            if ![2, 8, 10, 16].contains(&by) { return Err(self.fail("ValueError", "int: основание 2, 8, 10 или 16")) }
            return i64::from_str_radix(&t, by as u32).map(Value::Int).map_err(|_| self.fail("ValueError", format!("int: «{}» это не целое число", cut(s))));
        }
        let Value::Float(n) = v else { return self.whole(v, "int").map(Value::Int) };
        if !n.is_finite() { return Err(self.fail("ValueError", "int: это не число")) }
        if n.abs() < 9.2e18 { Ok(Value::Int(*n as i64)) } else { Err(self.big()) }
    }
    fn round(&self, v: &Value, digits: Option<Value>) -> R {
        let d = match digits.filter(|d| !d.is_none()) { Some(d) => Some(self.whole(&d, "round")?), None => None };
        if let Some(n) = v.int() {
            let Some(d) = d.filter(|d| *d < 0) else { return Ok(Value::Int(n)) };
            if d < -18 { return Ok(Value::Int(0)) }
            let by = 10i128.pow(-d as u32);
            let (q, m) = ((n as i128).div_euclid(by), (n as i128).rem_euclid(by));
            let q = if m * 2 > by || m * 2 == by && q % 2 != 0 { q + 1 } else { q };
            return i64::try_from(q * by).map(Value::Int).map_err(|_| self.big());
        }
        let n = self.number(v, "round")?;
        let Some(d) = d else { return if !n.is_finite() { Err(self.fail("ValueError", "round: это не число")) } else if n.abs() < 9.2e18 { Ok(Value::Int(n.round_ties_even() as i64)) } else { Err(self.big()) } };
        if d > 20 || !n.is_finite() { return Ok(n.into()) }
        if d >= 0 { return Ok(format!("{n:.*}", d as usize).parse::<f64>().unwrap_or(n).into()) }
        let p = 10f64.powi(-d.max(-300) as i32);
        Ok(((n / p).round_ties_even() * p).into())
    }
    fn is_a(&self, v: &Value, what: &Value) -> R<bool> {
        match what {
            Value::Tuple(t) => { for x in &t.items { if self.is_a(v, x)? { return Ok(true) } } Ok(false) }
            Value::Class(c) => Ok(matches!(v, Value::Instance(i) if i.class.is(c))),
            Value::Native(n) if TYPES.contains(&n.name) => Ok(n.name == "object" || !matches!(v, Value::Instance(_)) && v.kind() == n.name || n.name == "int" && matches!(v, Value::Bool(_))),
            _ => Err(self.fail("TypeError", "isinstance: вторым нужен тип, например int или str")),
        }
    }
    fn dice(&mut self) -> u64 { self.seed = self.seed.wrapping_add(0x9e37_79b9_7f4a_7c15); let z = (self.seed ^ self.seed >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9); let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb); z ^ z >> 31 }
    fn chance(&mut self) -> f64 { (self.dice() >> 11) as f64 / (1u64 << 53) as f64 }
    fn between(&mut self, lo: i64, hi: i64) -> R<i64> { if lo > hi { return Err(self.fail("ValueError", "random: неверные границы")) } let n = (hi as i128 - lo as i128 + 1) as u128; Ok((lo as i128 + (self.dice() as u128 % n) as i128) as i64) }
}

type Add<'a> = &'a mut dyn FnMut(&'static str, Act, &'static [&'static str]);
/// Сделать список и вернуть его обход: map, zip и другие здесь не ленивые.
fn walk(m: &mut Vm, l: Vec<Value>) -> R { let l = m.list(l)?; Ok(Value::Iter(m.over(&l)?)) }
fn pair(m: &mut Vm, x: &Value) -> R<(Value, Value)> { match <[Value; 2]>::try_from(m.spread(x)?) { Ok([k, v]) => Ok((k, v)), Err(_) => Err(m.fail("ValueError", "нужны пары (ключ, значение)")) } }

fn basic(add: Add) {
    add("object.__init__", |_, _| Ok(Value::None), &[]);
    add("Exception.__init__", |m, a| { if let Some(Value::Instance(i)) = a.list.first() { let t = m.tuple(a.list[1..].to_vec())?; i.has.borrow_mut().insert("args".into(), t); } Ok(Value::None) }, &[]);
    add("print", |m, a| {
        let sep = match a.name("sep") { Some(Value::Str(s)) => s, _ => " ".into() };
        let mut b = String::new();
        for (i, v) in a.list.iter().enumerate() { if i > 0 { b += &sep } b += &m.show(v, false)? }
        m.host.print(&b);
        Ok(Value::None)
    }, &["sep", "end"]);
    add("len", |m, a| {
        let v = a.at(0);
        Ok(match &v {
            Value::Str(s) => { m.burn(s.len() / 64)?; if s.is_ascii() { s.len() } else { s.chars().count() } }
            Value::List(l) => l.borrow().len(), Value::Tuple(t) => t.items.len(), Value::Dict(d) => d.map.borrow().len(), Value::Set(s) => s.borrow().len(), Value::Range(r) => range_len(r), Value::Vec(_) => 3,
            _ => return match m.magic(&v, "__len__", vec![])? { Some(n) => Ok(n), None => Err(m.fail("TypeError", format!("длины у {} нет", v.kind()))) },
        }.into())
    }, &[]);
    add("range", |m, a| {
        if !(1..=3).contains(&a.len()) { return Err(m.fail("TypeError", "range: от одного до трёх чисел")) }
        let mut n = [0, 0, 1];
        for (i, v) in a.list.iter().enumerate() { n[i] = m.whole(v, "range")?; if n[i].unsigned_abs() > 1 << 60 { return Err(m.big()) } }
        if a.len() == 1 { n = [0, n[0], 1] }
        if n[2] == 0 { return Err(m.fail("ValueError", "range: шаг не может быть нулём")) }
        Ok(Value::Range(Rc::new(n)))
    }, &[]);
    add("str", |m, a| if a.is_empty() { Ok("".into()) } else { let s = m.show(&a.at(0), false)?; m.text(s) }, &[]);
    add("repr", |m, a| { let s = m.show(&a.at(0), true)?; m.text(s) }, &[]);
    add("int", |m, a| if a.is_empty() { Ok(Value::Int(0)) } else { m.to_int(&a.at(0), a.get("base", 1)) }, &["base"]);
    add("float", |m, a| {
        let v = a.at(0);
        let Some(s) = v.str() else { return if a.is_empty() { Ok(0.0.into()) } else { m.number(&v, "float").map(Value::Float) } };
        s.trim().replace('_', "").parse::<f64>().map(Value::Float).map_err(|_| m.fail("ValueError", format!("float: «{}» это не число", cut(s))))
    }, &[]);
    add("bool", |m, a| Ok(m.truth(&a.at(0))?.into()), &[]);
    add("list", |m, a| { let l = if a.is_empty() { vec![] } else { m.spread(&a.at(0))? }; m.list(l) }, &[]);
    add("tuple", |m, a| { let l = if a.is_empty() { vec![] } else { m.spread(&a.at(0))? }; m.tuple(l) }, &[]);
    add("set", |m, a| { let s = Set::default(); if !a.is_empty() { for x in m.spread(&a.at(0))? { m.add(&s, x)? } } Ok(Value::Set(Rc::new(s))) }, &[]);
    add("dict", |m, a| {
        let d = Dict::default();
        if let Value::Dict(f) = a.at(0) { let l: Vec<_> = f.map.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect(); for (k, v) in l { m.put(&d, k, v)? } }
        else if !a.is_empty() { for x in m.spread(&a.at(0))? { let (k, v) = pair(m, &x)?; m.put(&d, k, v)? } }
        for (k, v) in &a.named { m.put(&d, Value::Str(k.clone()), v.clone())? }
        Ok(Value::Dict(Rc::new(d)))
    }, &["*"]);
    add("object", |m, _| Err(m.fail("TypeError", "object() здесь не создают")), &[]);
    add("type", |_, a| { let v = a.at(0); Ok(match &v { Value::Instance(i) => Value::Class(i.class.clone()), v => function(v.kind()).map_or_else(|| v.kind().into(), Value::Native) }) }, &[]);
    add("isinstance", |m, a| Ok(m.is_a(&a.at(0), &a.at(1))?.into()), &[]);
    add("callable", |_, a| Ok(matches!(a.at(0), Value::Native(_) | Value::Func(_) | Value::Host(_) | Value::Bound(_) | Value::Class(_)).into()), &[]);
    add("hasattr", |m, a| { let n = m.str_arg(a, 1, "hasattr")?; match m.attr(&a.at(0), &n, None) { Ok(_) => Ok(true.into()), Err(e) if &*e.kind == "AttributeError" => Ok(false.into()), Err(e) => Err(e) } }, &[]);
    add("getattr", |m, a| { let n = m.str_arg(a, 1, "getattr")?; match m.attr(&a.at(0), &n, None) { Err(e) if a.len() > 2 && &*e.kind == "AttributeError" => Ok(a.at(2)), r => r } }, &[]);
    add("setattr", |m, a| { let n = m.str_arg(a, 1, "setattr")?; m.set_attr(&a.at(0), &n, a.at(2))?; Ok(Value::None) }, &[]);
    add("abs", |m, a| match a.at(0) { Value::Float(n) => Ok(n.abs().into()), v => m.whole(&v, "abs")?.checked_abs().map(Value::Int).ok_or_else(|| m.big()) }, &[]);
    add("round", |m, a| m.round(&a.at(0), a.get("ndigits", 1)), &["ndigits"]);
    add("pow", |m, a| m.math(Op::Pow, &a.at(0), &a.at(1)), &[]);
    add("divmod", |m, a| { let l = vec![m.math(Op::Floor, &a.at(0), &a.at(1))?, m.math(Op::Mod, &a.at(0), &a.at(1))?]; m.tuple(l) }, &[]);
    add("min", |m, a| m.best(a, false), &["key", "default"]);
    add("max", |m, a| m.best(a, true), &["key", "default"]);
    add("sum", |m, a| { let mut t = a.get("start", 1).unwrap_or(Value::Int(0)); if t.str().is_some() { return Err(m.fail("TypeError", "sum: строки складывает join")) } let w = m.over(&a.at(0))?; while let Some(x) = m.step(&w)? { t = m.math(Op::Add, &t, &x)? } Ok(t) }, &["start"]);
    add("any", |m, a| { let w = m.over(&a.at(0))?; while let Some(x) = m.step(&w)? { if m.truth(&x)? { return Ok(true.into()) } } Ok(false.into()) }, &[]);
    add("all", |m, a| { let w = m.over(&a.at(0))?; while let Some(x) = m.step(&w)? { if !m.truth(&x)? { return Ok(false.into()) } } Ok(true.into()) }, &[]);
    add("sorted", |m, a| { let l = m.spread(&a.at(0))?; let back = m.truth(&a.name("reverse").unwrap_or_default())?; let l = m.sort(l, a.name("key"), back)?; m.list(l) }, &["key", "reverse"]);
    add("reversed", |m, a| { let mut l = m.spread(&a.at(0))?; l.reverse(); walk(m, l) }, &[]);
    add("enumerate", |m, a| {
        let mut i = match a.get("start", 1) { Some(s) => m.whole(&s, "enumerate")?, None => 0 };
        let mut l = vec![];
        for x in m.spread(&a.at(0))? { l.push(m.tuple(vec![Value::Int(i), x])?); i = i.checked_add(1).ok_or_else(|| m.big())? }
        walk(m, l)
    }, &["start"]);
    add("zip", |m, a| {
        let mut all = vec![];
        for v in &a.list { all.push(m.over(v)?) }
        let mut l = vec![];
        'end: while !all.is_empty() { let mut row = Vec::with_capacity(all.len()); for w in &all { match m.step(w)? { Some(x) => row.push(x), None => break 'end } } l.push(m.tuple(row)?) }
        walk(m, l)
    }, &[]);
    add("map", |m, a| { let mut l = vec![]; let w = m.over(&a.at(1))?; while let Some(x) = m.step(&w)? { l.push(m.invoke(&a.at(0), Args::of(vec![x]), None)?); m.charge(24)? } walk(m, l) }, &[]);
    add("filter", |m, a| { let (f, mut l) = (a.at(0), vec![]); let w = m.over(&a.at(1))?; while let Some(x) = m.step(&w)? { let t = if f.is_none() { x.clone() } else { m.invoke(&f, Args::of(vec![x.clone()]), None)? }; if m.truth(&t)? { l.push(x) } } walk(m, l) }, &[]);
    add("iter", |m, a| Ok(Value::Iter(m.over(&a.at(0))?)), &[]);
    add("next", |m, a| { let Value::Iter(w) = a.at(0) else { return Err(m.fail("TypeError", "next: сначала iter(…)")) }; match m.step(&w)? { Some(x) => Ok(x), None if a.len() > 1 => Ok(a.at(1)), None => Err(m.fail("StopIteration", "значения кончились")) } }, &[]);
    add("chr", |m, a| u32::try_from(m.whole(&a.at(0), "chr")?).ok().and_then(char::from_u32).map(|c| c.to_string().into()).ok_or_else(|| m.fail("ValueError", "chr: нет такого знака")), &[]);
    add("ord", |m, a| { let s = m.str_arg(a, 0, "ord")?; let mut c = s.chars(); match (c.next(), c.next()) { (Some(c), None) => Ok(Value::Int(c as i64)), _ => Err(m.fail("TypeError", "ord: нужен один знак")) } }, &[]);
    add("format", |m, a| { let f = if a.len() > 1 { m.str_arg(a, 1, "format")? } else { "".into() }; let s = m.format(&a.at(0), &f)?; m.text(s) }, &[]);
}

fn texts(add: Add) {
    macro_rules! t { ($name:literal, $names:expr, |$m:ident, $s:ident, $a:ident| $act:expr) => { add($name, |$m, $a| { let $s = $m.str_arg($a, 0, $name)?; $m.burn($s.len() / 32)?; $act }, $names) }; ($name:literal, |$m:ident, $s:ident, $a:ident| $act:expr) => { t!($name, &[], |$m, $s, $a| $act) } }
    t!("str.lower", |m, s, _a| m.text(s.to_lowercase()));
    t!("str.upper", |m, s, _a| m.text(s.to_uppercase()));
    t!("str.casefold", |m, s, _a| m.text(s.to_lowercase()));
    t!("str.capitalize", |m, s, _a| { let mut c = s.chars(); let r = c.next().map_or(String::new(), |x| x.to_uppercase().collect::<String>() + &c.as_str().to_lowercase()); m.text(r) });
    t!("str.title", |m, s, _a| { let (mut r, mut was) = (String::new(), false); for c in s.chars() { if was { r.extend(c.to_lowercase()) } else { r.extend(c.to_uppercase()) } was = c.is_alphabetic() } m.text(r) });
    fn chars(m: &Vm, a: &Args) -> R<Option<Vec<char>>> { if a.at(1).is_none() { return Ok(None) } let t: Vec<char> = m.str_arg(a, 1, "strip")?.chars().collect(); if t.len() > 50 { return Err(m.fail("ValueError", "strip: до 50 знаков")) } Ok(Some(t)) }
    t!("str.strip", |m, s, a| { let r: String = match chars(m, a)? { Some(c) => s.trim_matches(&c[..]).into(), None => s.trim().into() }; m.text(r) });
    t!("str.lstrip", |m, s, a| { let r: String = match chars(m, a)? { Some(c) => s.trim_start_matches(&c[..]).into(), None => s.trim_start().into() }; m.text(r) });
    t!("str.rstrip", |m, s, a| { let r: String = match chars(m, a)? { Some(c) => s.trim_end_matches(&c[..]).into(), None => s.trim_end().into() }; m.text(r) });
    fn sides(m: &Vm, a: &Args, f: &str) -> R<Vec<Rc<str>>> { if let Value::Tuple(t) = a.at(1) { Ok(t.items.iter().filter_map(|x| if let Value::Str(s) = x { Some(s.clone()) } else { None }).collect()) } else { Ok(vec![m.str_arg(a, 1, f)?]) } }
    t!("str.startswith", |m, s, a| Ok(sides(m, a, "startswith")?.iter().any(|q| s.starts_with(&**q)).into()));
    t!("str.endswith", |m, s, a| Ok(sides(m, a, "endswith")?.iter().any(|q| s.ends_with(&**q)).into()));
    fn find(m: &Vm, s: &str, a: &Args, back: bool) -> R<Option<i64>> {
        let q = m.str_arg(a, 1, "find")?;
        let from = if a.at(2).is_none() { 0 } else { let n = m.whole(&a.at(2), "find")?; (if n < 0 { n.saturating_add(s.chars().count() as i64) } else { n }).max(0) as usize };
        let start = s.char_indices().nth(from).map_or(s.len(), |x| x.0);
        let hit = if back { s[start..].rfind(&*q) } else { s[start..].find(&*q) };
        Ok(hit.map(|i| s[..start + i].chars().count() as i64))
    }
    t!("str.find", |m, s, a| Ok(find(m, &s, a, false)?.unwrap_or(-1).into()));
    t!("str.rfind", |m, s, a| Ok(find(m, &s, a, true)?.unwrap_or(-1).into()));
    t!("str.index", |m, s, a| find(m, &s, a, false)?.map(Value::Int).ok_or_else(|| m.fail("ValueError", "такого текста в строке нет")));
    t!("str.count", |m, s, a| { let q = m.str_arg(a, 1, "count")?; Ok(s.matches(&*q).count().into()) });
    t!("str.replace", |m, s, a| {
        let (q, w) = (m.str_arg(a, 1, "replace")?, m.str_arg(a, 2, "replace")?);
        if q.is_empty() { return Err(m.fail("ValueError", "replace: что заменить, не может быть пустым")) }
        let n = match a.at(3) { Value::None => usize::MAX, v => usize::try_from(m.whole(&v, "replace")?).unwrap_or(usize::MAX) };
        m.charge(s.matches(&*q).count().min(n) * w.len())?;
        m.text(s.replacen(&*q, &w, n))
    });
    t!("str.split", &["sep", "maxsplit"], |m, s, a| {
        let max = match a.get("maxsplit", 2) { Some(n) => usize::try_from(m.whole(&n, "split")?).unwrap_or(usize::MAX), None => usize::MAX };
        let parts: Vec<String> = match a.get("sep", 1).unwrap_or_default() {
            Value::None => { let (mut l, mut rest) = (vec![], s.trim_start()); while !rest.is_empty() { if l.len() == max { l.push(rest.trim_end().to_string()); break } let i = rest.find(char::is_whitespace).unwrap_or(rest.len()); l.push(rest[..i].into()); rest = rest[i..].trim_start() } l }
            Value::Str(q) if !q.is_empty() => s.splitn(max.saturating_add(1), &*q).map(String::from).collect(),
            Value::Str(_) => return Err(m.fail("ValueError", "split: разделитель пуст")),
            _ => return Err(m.fail("TypeError", "split: разделитель это строка")),
        };
        let mut l = Vec::with_capacity(parts.len());
        for p in parts { l.push(m.text(p)?) }
        m.list(l)
    });
    t!("str.partition", |m, s, a| { let q = m.str_arg(a, 1, "partition")?; if q.is_empty() { return Err(m.fail("ValueError", "partition: разделитель пуст")) } let (x, y, z) = s.split_once(&*q).map_or((&*s, "", ""), |p| (p.0, &*q, p.1)); let l = vec![m.text(x)?, m.text(y)?, m.text(z)?]; m.tuple(l) });
    t!("str.splitlines", |m, s, _a| { let mut l = vec![]; for x in s.lines() { l.push(m.text(x)?) } m.list(l) });
    t!("str.join", |m, s, a| {
        let mut b = String::new();
        for (i, x) in m.spread(&a.at(1))?.iter().enumerate() {
            if i > 0 { b += &s }
            match x.str() { Some(x) => { m.charge(x.len() + s.len())?; b += x } None => return Err(m.fail("TypeError", format!("join: элемент {i} это {}, нужен str", x.kind()))) }
        }
        m.text(b)
    });
    t!("str.format", &["*"], |m, s, a| { let r = m.fill_text(&s, a)?; m.text(r) });
    fn wide(m: &mut Vm, s: &str, a: &Args) -> R<(usize, String)> {
        let n = m.whole(&a.at(1), "ширина")?.clamp(0, 1 << 20) as usize;
        let c = if a.len() > 2 { m.str_arg(a, 2, "заполнитель")? } else { " ".into() };
        if c.chars().count() != 1 { return Err(m.fail("TypeError", "заполнитель это один знак")) }
        m.charge(n * 4)?;
        Ok((n.saturating_sub(s.chars().count()), c.to_string()))
    }
    t!("str.ljust", |m, s, a| { let (n, c) = wide(m, &s, a)?; m.text(s.to_string() + &c.repeat(n)) });
    t!("str.rjust", |m, s, a| { let (n, c) = wide(m, &s, a)?; m.text(c.repeat(n) + &s) });
    t!("str.center", |m, s, a| { let (n, c) = wide(m, &s, a)?; m.text(c.repeat(n / 2) + &s + &c.repeat(n - n / 2)) });
    t!("str.zfill", |m, s, a| { let (n, _) = wide(m, &s, a)?; let at = s.starts_with(['-', '+']) as usize; m.text(s[..at].to_string() + &"0".repeat(n) + &s[at..]) });
    macro_rules! is { ($name:literal, $f:expr) => { t!($name, |_m, s, _a| Ok((!s.is_empty() && s.chars().all($f)).into())) } }
    is!("str.isdigit", char::is_numeric);
    is!("str.isnumeric", char::is_numeric);
    is!("str.isalpha", char::is_alphabetic);
    is!("str.isalnum", char::is_alphanumeric);
    is!("str.isspace", char::is_whitespace);
    t!("str.isupper", |_m, s, _a| Ok((s.chars().any(char::is_uppercase) && !s.chars().any(char::is_lowercase)).into()));
    t!("str.islower", |_m, s, _a| Ok((s.chars().any(char::is_lowercase) && !s.chars().any(char::is_uppercase)).into()));
}

fn lists(add: Add) {
    macro_rules! of { ($kind:ident, $name:literal, $names:expr, |$m:ident, $x:ident, $a:ident| $act:expr) => { add($name, |$m, $a| { let Value::$kind($x) = $a.at(0) else { return $m.wrong($name, $a) }; $act }, $names) }; ($kind:ident, $name:literal, |$m:ident, $x:ident, $a:ident| $act:expr) => { of!($kind, $name, &[], |$m, $x, $a| $act) } }
    const NO: Value = Value::None;
    of!(List, "list.append", |m, l, a| { m.push(&l, a.at(1))?; Ok(NO) });
    of!(List, "list.extend", |m, l, a| { m.extend(&l, &a.at(1))?; Ok(NO) });
    of!(List, "list.insert", |m, l, a| { let n = l.borrow().len(); let i = m.whole(&a.at(1), "insert")?; let i = (if i < 0 { i.saturating_add(n as i64) } else { i }).clamp(0, n as i64); m.burn(n / 32)?; m.charge(24)?; l.borrow_mut().insert(i as usize, a.at(2)); Ok(NO) });
    of!(List, "list.pop", |m, l, a| { let n = l.borrow().len(); if n == 0 { return Err(m.fail("IndexError", "pop: список пуст")) } let i = if a.len() > 1 { m.place(&a.at(1), n, "list")? } else { n - 1 }; m.burn((n - i) / 32)?; let v = l.borrow_mut().remove(i); Ok(v) });
    fn place(m: &mut Vm, a: &Args) -> R<Option<usize>> { let w = m.over(&a.at(0))?; let mut i = 0; while let Some(x) = m.step(&w)? { if m.same(&x, &a.at(1))? { return Ok(Some(i)) } i += 1 } Ok(None) }
    of!(List, "list.remove", |m, l, a| { let i = place(m, a)?.filter(|i| *i < l.borrow().len()); let Some(i) = i else { return Err(m.fail("ValueError", "remove: такого в списке нет")) }; let old = l.borrow_mut().remove(i); drop(old); Ok(NO) });
    of!(List, "list.clear", |_m, l, _a| { let old = std::mem::take(&mut *l.borrow_mut()); drop(old); Ok(NO) });
    of!(List, "list.copy", |m, _l, a| { let l = m.spread(&a.at(0))?; m.list(l) });
    of!(List, "list.reverse", |m, l, _a| { m.burn(l.borrow().len() / 16)?; l.borrow_mut().reverse(); Ok(NO) });
    of!(List, "list.sort", &["key", "reverse"], |m, l, a| { let all = m.spread(&a.at(0))?; let back = m.truth(&a.name("reverse").unwrap_or_default())?; let done = m.sort(all, a.name("key"), back)?; let old = std::mem::replace(&mut *l.borrow_mut(), done); drop(old); Ok(NO) });
    fn index(m: &mut Vm, a: &Args) -> R { place(m, a)?.map(Value::from).ok_or_else(|| m.fail("ValueError", "index: такого нет")) }
    fn count(m: &mut Vm, a: &Args) -> R { let w = m.over(&a.at(0))?; let mut n = 0; while let Some(x) = m.step(&w)? { if m.same(&x, &a.at(1))? { n += 1 } } Ok(Value::Int(n)) }
    add("list.index", index, &[]);
    add("tuple.index", index, &[]);
    add("list.count", count, &[]);
    add("tuple.count", count, &[]);

    of!(Dict, "dict.get", |m, d, a| { m.key(&a.at(1))?; let v = d.map.borrow().get(&a.at(1)).cloned(); Ok(v.unwrap_or(a.at(2))) });
    of!(Dict, "dict.setdefault", |m, d, a| { m.key(&a.at(1))?; let v = d.map.borrow().get(&a.at(1)).cloned(); if let Some(v) = v { return Ok(v) } m.put(&d, a.at(1), a.at(2))?; Ok(a.at(2)) });
    of!(Dict, "dict.pop", |m, d, a| { m.key(&a.at(1))?; m.burn(d.map.borrow().len() / 8)?; let v = d.map.borrow_mut().shift_remove(&a.at(1)); if let Some(v) = v { return Ok(v) } if a.len() > 2 { return Ok(a.at(2)) } let k = m.show(&a.at(1), true)?; Err(m.fail("KeyError", format!("в словаре нет {}", cut(&k)))) });
    of!(Dict, "dict.popitem", |m, d, _a| { let p = d.map.borrow_mut().pop(); match p { Some((k, v)) => m.tuple(vec![k, v]), None => Err(m.fail("KeyError", "словарь пуст")) } });
    of!(Dict, "dict.keys", |m, d, _a| { let l = d.map.borrow().keys().cloned().collect(); m.list(l) });
    of!(Dict, "dict.values", |m, d, _a| { let l = d.map.borrow().values().cloned().collect(); m.list(l) });
    of!(Dict, "dict.items", |m, d, _a| { let p: Vec<_> = d.map.borrow().iter().map(|(k, v)| vec![k.clone(), v.clone()]).collect(); let mut l = Vec::with_capacity(p.len()); for x in p { m.burn(1)?; l.push(m.tuple(x)?) } m.list(l) });
    of!(Dict, "dict.update", &["*"], |m, d, a| {
        let from = a.at(1);
        if let Value::Dict(f) = &from { if !Rc::ptr_eq(f, &d) { let l: Vec<_> = f.map.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect(); for (k, v) in l { m.put(&d, k, v)? } } }
        else if !from.is_none() { for x in m.spread(&from)? { let (k, v) = pair(m, &x)?; m.put(&d, k, v)? } }
        for (k, v) in &a.named { m.put(&d, Value::Str(k.clone()), v.clone())? }
        Ok(NO)
    });
    of!(Dict, "dict.clear", |_m, d, _a| { let old = std::mem::take(&mut *d.map.borrow_mut()); drop(old); Ok(NO) });
    of!(Dict, "dict.copy", |m, d, _a| { let n = d.map.borrow().len(); m.burn(n)?; m.charge(n * 72)?; let map = d.map.borrow().clone(); Ok(Value::Dict(Rc::new(Dict { map: RefCell::new(map), record: d.record }))) });

    fn other(m: &mut Vm, a: &Args) -> R { if let v @ Value::Set(_) = a.at(1) { return Ok(v) } let s = Set::default(); for x in m.spread(&a.at(1))? { m.add(&s, x)? } Ok(Value::Set(Rc::new(s))) }
    of!(Set, "set.add", |m, s, a| { m.add(&s, a.at(1))?; Ok(NO) });
    of!(Set, "set.discard", |m, s, a| { m.key(&a.at(1))?; s.borrow_mut().shift_remove(&a.at(1)); Ok(NO) });
    of!(Set, "set.remove", |m, s, a| { m.key(&a.at(1))?; if s.borrow_mut().shift_remove(&a.at(1)) { Ok(NO) } else { Err(m.fail("KeyError", "в множестве такого нет")) } });
    of!(Set, "set.clear", |_m, s, _a| { let old = std::mem::take(&mut *s.borrow_mut()); drop(old); Ok(NO) });
    of!(Set, "set.copy", |m, _s, a| m.math(Op::Or, &a.at(0), &Value::Set(Rc::default())));
    of!(Set, "set.update", |m, s, a| { for x in m.spread(&a.at(1))? { m.add(&s, x)? } Ok(NO) });
    of!(Set, "set.union", |m, _s, a| { let o = other(m, a)?; m.math(Op::Or, &a.at(0), &o) });
    of!(Set, "set.intersection", |m, _s, a| { let o = other(m, a)?; m.math(Op::And, &a.at(0), &o) });
    of!(Set, "set.difference", |m, _s, a| { let o = other(m, a)?; m.math(Op::Sub, &a.at(0), &o) });
    of!(Set, "set.symmetric_difference", |m, _s, a| { let o = other(m, a)?; m.math(Op::Xor, &a.at(0), &o) });
    of!(Set, "set.issubset", |m, _s, a| { let o = other(m, a)?; Ok(m.less(&a.at(0), &o, true)?.into()) });
    of!(Set, "set.issuperset", |m, _s, a| { let o = other(m, a)?; Ok(m.less(&o, &a.at(0), true)?.into()) });
    of!(Set, "set.isdisjoint", |m, s, a| { for x in m.spread(&a.at(1))? { m.key(&x)?; if s.borrow().contains(&x) { return Ok(false.into()) } } Ok(true.into()) });
}

fn numbers(add: Add) {
    macro_rules! one { ($name:literal, $f:expr) => { one!($name, $f, |_| true) }; ($name:literal, $f:expr, $ok:expr) => { add($name, |m, a| {
        let n = m.number(&a.at(0), $name)?;
        let ok: fn(f64) -> bool = $ok;
        if !ok(n) { return Err(m.fail("ValueError", format!("{}: число {} не подходит", $name, crate::text::float(n)))) }
        let f: fn(f64) -> f64 = $f;
        let r = f(n);
        if r.is_infinite() && n.is_finite() { Err(m.big()) } else { Ok(r.into()) }
    }, &[]) } }
    one!("math.sqrt", f64::sqrt, |n| n >= 0.0);
    one!("math.sin", f64::sin, f64::is_finite);
    one!("math.cos", f64::cos, f64::is_finite);
    one!("math.tan", f64::tan, f64::is_finite);
    one!("math.asin", f64::asin, |n| (-1.0..=1.0).contains(&n));
    one!("math.acos", f64::acos, |n| (-1.0..=1.0).contains(&n));
    one!("math.atan", f64::atan);
    one!("math.exp", f64::exp);
    one!("math.fabs", f64::abs);
    one!("math.log10", f64::log10, |n| n > 0.0);
    one!("math.log2", f64::log2, |n| n > 0.0);
    one!("math.degrees", f64::to_degrees);
    one!("math.radians", f64::to_radians);
    macro_rules! cut { ($name:literal, $f:expr) => { add($name, |m, a| { let Value::Float(n) = a.at(0) else { return m.whole(&a.at(0), $name).map(Value::Int) }; if !n.is_finite() { return Err(m.fail("ValueError", concat!($name, ": это не число"))) } if n.abs() < 9.2e18 { Ok(Value::Int($f(n) as i64)) } else { Err(m.big()) } }, &[]) } }
    cut!("math.floor", f64::floor);
    cut!("math.ceil", f64::ceil);
    cut!("math.trunc", f64::trunc);
    add("math.log", |m, a| { let n = m.number(&a.at(0), "math.log")?; let b = if a.len() > 1 { Some(m.number(&a.at(1), "math.log")?) } else { None }; if n <= 0.0 || b.is_some_and(|b| b <= 0.0 || b == 1.0) { return Err(m.fail("ValueError", "math.log: число должно быть больше нуля")) } Ok(b.map_or(n.ln(), |b| n.ln() / b.ln()).into()) }, &[]);
    add("math.atan2", |m, a| Ok(m.number(&a.at(0), "math.atan2")?.atan2(m.number(&a.at(1), "math.atan2")?).into()), &[]);
    add("math.pow", |m, a| { let (x, y) = (m.number(&a.at(0), "math.pow")?, m.number(&a.at(1), "math.pow")?); m.reals(Op::Pow, x, y) }, &[]);
    add("math.fmod", |m, a| { let (x, y) = (m.number(&a.at(0), "math.fmod")?, m.number(&a.at(1), "math.fmod")?); if y == 0.0 { Err(m.fail("ValueError", "math.fmod: деление на ноль")) } else { Ok((x % y).into()) } }, &[]);
    add("math.hypot", |m, a| { let mut s = 0.0; for x in &a.list { s += m.number(x, "math.hypot")?.powi(2) } Ok(s.sqrt().into()) }, &[]);
    add("math.isnan", |m, a| Ok(m.number(&a.at(0), "math.isnan")?.is_nan().into()), &[]);
    add("math.isinf", |m, a| Ok(m.number(&a.at(0), "math.isinf")?.is_infinite().into()), &[]);
    add("math.isfinite", |m, a| Ok(m.number(&a.at(0), "math.isfinite")?.is_finite().into()), &[]);

    add("random.seed", |m, a| { m.seed = m.whole(&a.at(0), "random.seed")? as u64; Ok(Value::None) }, &[]);
    add("random.random", |m, _| Ok(m.chance().into()), &[]);
    add("random.uniform", |m, a| { let (x, y) = (m.number(&a.at(0), "random.uniform")?, m.number(&a.at(1), "random.uniform")?); Ok((x + (y - x) * m.chance()).into()) }, &[]);
    add("random.randint", |m, a| { let (x, y) = (m.whole(&a.at(0), "random.randint")?, m.whole(&a.at(1), "random.randint")?); m.between(x, y).map(Value::Int) }, &[]);
    add("random.randrange", |m, a| { let x = m.whole(&a.at(0), "random.randrange")?; let (x, y) = if a.len() > 1 { (x, m.whole(&a.at(1), "random.randrange")?) } else { (0, x) }; m.between(x, y.saturating_sub(1)).map(Value::Int) }, &[]);
    add("random.choice", |m, a| { let l = m.spread(&a.at(0))?; if l.is_empty() { return Err(m.fail("IndexError", "random.choice: список пуст")) } let i = m.between(0, l.len() as i64 - 1)?; Ok(l[i as usize].clone()) }, &[]);
    fn mix(m: &mut Vm, l: &mut [Value]) -> R<()> { m.burn(l.len())?; for i in (1..l.len()).rev() { let j = m.between(0, i as i64)?; l.swap(i, j as usize) } Ok(()) }
    add("random.shuffle", |m, a| { let Value::List(l) = a.at(0) else { return m.wrong("random.shuffle", a) }; mix(m, &mut l.borrow_mut())?; Ok(Value::None) }, &[]);
    add("random.sample", |m, a| { let mut l = m.spread(&a.at(0))?; let n = m.whole(&a.at(1), "random.sample")?; if n < 0 || n as usize > l.len() { return Err(m.fail("ValueError", "random.sample: столько не набрать")) } mix(m, &mut l)?; l.truncate(n as usize); m.list(l) }, &[]);
}

impl Vm {
    /// Вектор из чего угодно похожего: вектора, списка, трёх чисел, ничего.
    pub fn vector(&mut self, l: &[Value]) -> R<[f64; 3]> {
        match l {
            [Value::Vec(v)] => Ok(**v),
            [v @ (Value::List(_) | Value::Tuple(_))] => { let l = self.spread(v)?; if l.iter().any(|x| x.num().is_none()) { return Err(self.fail("TypeError", "vec: в списке нужны числа")) } self.vector(&l) }
            l if l.len() > 3 => Err(self.fail("TypeError", "vec: до трёх чисел")),
            l => { let mut r = [0.0; 3]; for (r, x) in r.iter_mut().zip(l) { *r = self.number(x, "vec")? } Ok(r) }
        }
    }
}
fn vectors(add: Add) {
    const fn dot(a: &[f64; 3], b: &[f64; 3]) -> f64 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
    fn two(m: &mut Vm, a: &Args) -> R<([f64; 3], [f64; 3])> { Ok((m.vector(&a.list[..1])?, m.vector(a.list.get(1..2).unwrap_or(&[]))?)) }
    add("vec", |m, a| Ok(m.vector(&a.list)?.into()), &[]);
    add("vec.dot", |m, a| { let (x, y) = two(m, a)?; Ok(dot(&x, &y).into()) }, &[]);
    add("vec.cross", |m, a| { let (x, y) = two(m, a)?; Ok([x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]].into()) }, &[]);
    add("vec.length", |m, a| { let x = m.vector(&a.list)?; Ok(dot(&x, &x).sqrt().into()) }, &[]);
    add("vec.distance", |m, a| { let (x, y) = two(m, a)?; let d = [x[0] - y[0], x[1] - y[1], x[2] - y[2]]; Ok(dot(&d, &d).sqrt().into()) }, &[]);
    add("vec.normal", |m, a| { let x = m.vector(&a.list)?; let n = dot(&x, &x).sqrt(); Ok(if n > 0.0 { [x[0] / n, x[1] / n, x[2] / n] } else { [0.0; 3] }.into()) }, &[]);
    add("vec.lerp", |m, a| { let (x, y) = two(m, a)?; let k = m.number(&a.at(2), "lerp")?; Ok([0, 1, 2].map(|i| x[i] + (y[i] - x[i]) * k).into()) }, &[]);
}
