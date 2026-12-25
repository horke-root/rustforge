//! Исполнение. Наружу программа выходит только через `Host`, и что там можно, решает хозяин.
//! Пределы: время одного вызова, память за вызов, глубина. Кончилось: ошибка, поймать которую программа не может.
use crate::library;
use crate::parser::{self, At, Body, Cmp, Code, Kind, Name, Node, Op, label};
use crate::value::*;
use indexmap::IndexSet;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

/// Всё, что программа знает о внешнем мире. Без хозяина она умеет только считать.
pub trait Host {
    fn print(&self, _text: &str) {}
    /// Поле объекта. None: такого поля нет, значит это действие и его позовёт call.
    fn get(&self, vm: &mut Vm, _id: u64, name: &str) -> R<Option<Value>> { Err(vm.fail("AttributeError", format!("поля «{name}» нет"))) }
    fn set(&self, vm: &mut Vm, _id: u64, name: &str, _v: &Value) -> R<()> { Err(vm.fail("AttributeError", format!("поле «{name}» нельзя задать"))) }
    fn call(&self, vm: &mut Vm, _id: u64, name: &str, _a: &Args) -> R { Err(vm.fail("AttributeError", format!("действия «{name}» нет"))) }
    /// Можно ли записать такое поле объекту: тогда «self.pos = …» в сценарии меняет саму сущность.
    fn field(&self, _name: &str) -> bool { false }
    /// Чего нет в открытом модуле: forge.key и другие действия.
    fn open(&self, vm: &mut Vm, module: &str, name: &str) -> R { Err(vm.fail("AttributeError", format!("в модуле {module} нет «{name}»"))) }
    /// «import помощник»: файл рядом с программой. Возвращает его путь и текст.
    fn file(&self, _from: &str, _name: &str) -> Option<Result<(String, String), String>> { None }
    fn show(&self, id: u64) -> String { format!("<{id}>") }
}
pub struct Alone;
impl Host for Alone {}

#[derive(Clone, Copy)]
pub struct Limits {
    /// Секунд на один вызов.
    pub time: f64,
    /// Байт на один вызов.
    pub memory: usize,
    pub calls: usize,
    pub stack: usize,
}
impl Default for Limits {
    fn default() -> Limits { if cfg!(target_arch = "wasm32") { Limits { time: 1.5, memory: 128 << 20, calls: 100, stack: 160 << 10 } } else { Limits { time: 1.5, memory: 512 << 20, calls: 200, stack: 400 << 10 } } }
}

/// Программа остановилась на строке: что видно отладчику.
pub struct Stop { pub file: Rc<str>, pub line: u32, pub vars: Vec<(String, serde_json::Value)>, pub stack: Vec<String> }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Go { On, Next, Abort }

pub type Points = Rc<RefCell<Option<HashMap<String, HashSet<u32>>>>>;
pub struct Vm {
    pub host: Rc<dyn Host>,
    pub limits: Limits,
    /// Часы в секундах. Свои у каждой системы: в браузере обычных нет.
    pub clock: fn() -> f64,
    pub given: HashMap<Rc<str>, Value>,
    pub(crate) errors: HashMap<&'static str, Rc<Class>>,
    std: HashMap<&'static str, Rc<Module>>,
    files: HashMap<String, Rc<Module>>,
    pub(crate) line: u32,
    calls: Vec<(Rc<Code>, u32)>,
    fuel: i64,
    until: f64,
    used: usize,
    pub(crate) deep: u32,
    base: usize,
    now: Option<Box<Fail>>,
    pub(crate) seed: u64,
    pub points: HashMap<String, HashSet<u32>>,
    /// Новые точки для программы, которая уже замерла.
    pub(crate) fresh: Points,
    pub next: bool,
    watch: bool,
    #[allow(clippy::type_complexity)]
    pub(crate) pause: Option<Box<dyn Fn(Stop) -> Go>>,
}

enum Local { Empty, Own(Value), Shared(Rc<Slot>) }
struct Frame { of: Rc<Closure>, slots: Vec<Local>, result: Value }
#[derive(Clone, Copy, PartialEq)]
enum Flow { Next, Break, Continue, Return }

/// Сколько работы между взглядами на часы.
const TICK: i64 = 20_000;
fn here() -> usize { let x = 0u8; std::hint::black_box(&raw const x) as usize }
pub(crate) fn cut(s: &str) -> String { if s.chars().count() > 300 { s.chars().take(300).chain(['…']).collect() } else { s.into() } }

impl Drop for Vm {
    // Функции файла держат его переменные, а те держат функции: разрываем круг.
    fn drop(&mut self) { for m in self.files.values().chain(self.std.values()) { clear(m) } }
}
fn clear(m: &Module) { let all: Vec<Rc<Slot>> = m.of.borrow().values().cloned().collect(); for s in all { let v = s.0.borrow_mut().take(); drop(v) } }

impl Vm {
    pub fn new(host: Rc<dyn Host>, clock: fn() -> f64) -> Vm {
        let mut vm = Vm { host, limits: Limits::default(), clock, given: HashMap::new(), errors: library::errors(), std: library::modules(), files: HashMap::new(), line: 0, calls: vec![], fuel: TICK, until: f64::MAX, used: 0, deep: 0, base: 0, now: None, seed: clock().to_bits() | 1, points: HashMap::new(), fresh: Points::default(), next: false, watch: false, pause: None };
        vm.given.insert("__name__".into(), "__main__".into());
        vm
    }
    /// Модуль хозяина. Чего в нём нет, он спросит у Host::open.
    pub fn module(&mut self, name: &'static str) -> Value { let m = Rc::new(Module { name: name.into(), of: RefCell::default(), open: true }); self.std.insert(name, m.clone()); Value::Module(m) }
    /// Своя функция хозяина: give("ui", "label", …) станет ui.label(…).
    pub fn give(&mut self, of: &str, name: &str, act: impl Fn(&mut Vm, &Args) -> R + 'static) {
        let f = Self::host_fn(name, act);
        let m = self.given.entry(of.into()).or_insert_with(|| Value::Module(Rc::new(Module { name: of.into(), of: RefCell::default(), open: false })));
        if let Value::Module(m) = m { m.of.borrow_mut().insert(name.into(), Rc::new(Slot(RefCell::new(Some(f))))); }
    }
    pub fn host_fn(name: &str, act: impl Fn(&mut Vm, &Args) -> R + 'static) -> Value { Value::Host(Rc::new(HostFn { name: name.into(), act: Box::new(act) })) }

    // --- Запуск ---

    /// Вызов снаружи: со своим временем, памятью и стеком.
    pub fn enter<X>(&mut self, act: impl FnOnce(&mut Vm) -> R<X>) -> R<X> {
        if self.base != 0 { return act(self) }
        (self.until, self.fuel, self.used, self.deep, self.base, self.now) = ((self.clock)() + self.limits.time, TICK, 0, 0, here(), None);
        self.watch = self.pause.is_some() && (self.next || self.points.values().any(|p| !p.is_empty()));
        let r = act(self);
        (self.base, self.until) = (0, f64::MAX);
        r
    }
    /// Исполняет файл заново. Прежний модуль остаётся жив, пока на него кто-то смотрит.
    pub fn load(&mut self, file: &str, source: &str) -> R<Rc<Module>> {
        let m = Rc::new(Module { name: file.into(), of: RefCell::default(), open: false });
        let code = parser::parse(source, file, m.clone()).map_err(|(why, line)| Box::new(Fail { kind: "SyntaxError".into(), why, line, trace: vec![(file.into(), line, "программа".into())], thrown: None }))?;
        let old = self.files.insert(file.into(), m.clone());
        let c = Rc::new(Closure { code, up: vec![], defaults: vec![], home: RefCell::new(Weak::new()) });
        let r = self.enter(|vm| vm.run(&c, Args::default()));
        if let Err(e) = r { match old { Some(o) => self.files.insert(file.into(), o), None => self.files.remove(file) }; return Err(e) }
        Ok(m)
    }
    pub fn forget(&mut self, file: &str) { if let Some(m) = self.files.remove(file) { clear(&m) } }
    pub fn find(m: &Module, name: &str) -> Option<Value> { m.of.borrow().get(name).and_then(|s| s.0.borrow().clone()) }

    pub fn call(&mut self, f: &Value, args: Args) -> R { self.enter(|vm| vm.invoke(f, args, None)) }

    pub(crate) fn invoke(&mut self, f: &Value, mut args: Args, of: Option<&Node>) -> R {
        self.burn(3)?;
        match f {
            Value::Native(n) => {
                if let Some((x, _)) = args.named.iter().find(|x| n.names != ["*"] && !n.names.contains(&&*x.0)) { return Err(self.fail("TypeError", format!("у {}() нет «{x}»", n.name))) }
                (n.act)(self, &args)
            }
            Value::Host(h) => (h.act)(self, &args),
            Value::Bound(b) => { args.list.insert(0, b.0.clone()); self.invoke(&b.1, args, of) }
            Value::Class(c) => self.make(c, args),
            Value::Func(c) => self.run(c, args),
            Value::None => Err(self.fail("TypeError", format!("«{}» пусто (None), вызвать нельзя", of.map_or("значение".into(), label)))),
            v => Err(self.fail("TypeError", format!("{} нельзя вызвать, это не функция", v.kind()))),
        }
    }

    fn run(&mut self, c: &Rc<Closure>, args: Args) -> R {
        if self.calls.len() >= self.limits.calls { return Err(self.bad("слишком глубокая рекурсия")) }
        let code = &c.code;
        let size = code.names.borrow().len();
        self.charge(size * 24)?;
        let mut f = Frame { of: c.clone(), slots: Vec::with_capacity(size), result: Value::None };
        f.slots.resize_with(size, || Local::Empty);
        self.fill(&mut f, args)?;
        for i in code.shared.borrow().iter() { let s = &mut f.slots[*i as usize]; *s = Local::Shared(Rc::new(Slot(RefCell::new(if let Local::Own(v) = std::mem::replace(s, Local::Empty) { Some(v) } else { None })))) }
        let back = self.line;
        self.calls.push((code.clone(), back));
        let r = self.all(&code.body, &mut f);
        self.calls.pop();
        self.line = back;
        self.used = self.used.saturating_sub(size * 24);
        match r { Ok(_) => Ok(f.result), Err(mut e) => { if e.trace.len() < 20 { e.trace.push((code.file.clone(), e.line, code.name.clone())) } e.line = back; Err(e) } }
    }

    fn fill(&mut self, f: &mut Frame, mut a: Args) -> R<()> {
        let of = f.of.clone();
        let c = &of.code;
        let (n, room) = (c.args.len(), c.rest.unwrap_or(c.args.len()));
        let count = a.list.len();
        let more = if count > room { a.list.split_off(room) } else { vec![] };
        for (i, v) in a.list.into_iter().enumerate() { f.slots[i] = Local::Own(v) }
        if let Some(r) = c.rest { let t = self.tuple(more)?; f.slots[r] = Local::Own(t) }
        else if count > n { return Err(self.fail("TypeError", format!("{}(): значений {count}, а принимает {n}", c.name))) }
        for (name, v) in a.named {
            let Some(i) = c.args.iter().position(|x| *x == name).filter(|i| Some(*i) != c.rest) else { return Err(self.fail("TypeError", format!("у {}() нет «{name}»", c.name))) };
            if !matches!(f.slots[i], Local::Empty) { return Err(self.fail("TypeError", format!("{}(): «{name}» передано дважды", c.name))) }
            f.slots[i] = Local::Own(v);
        }
        for i in 0..n {
            if !matches!(f.slots[i], Local::Empty) { continue }
            let skip = c.must + c.rest.is_some_and(|r| i > r) as usize;
            if i < skip { return Err(self.fail("TypeError", format!("{}(): не хватает «{}»", c.name, c.args[i]))) }
            f.slots[i] = Local::Own(of.defaults[i - skip].clone());
        }
        Ok(())
    }

    pub fn make(&mut self, c: &Rc<Class>, args: Args) -> R {
        self.charge(200)?;
        let it = Rc::new(Instance { class: c.clone(), has: RefCell::default() });
        let made = Value::Instance(it.clone());
        if c.is(&self.errors["Exception"].clone()) { let t = self.tuple(args.list.clone())?; it.has.borrow_mut().insert("args".into(), t); }
        if let Some(init) = c.find("__init__") { let mut a = args; a.list.insert(0, made.clone()); self.invoke(&init, a, None)?; }
        else if !args.is_empty() { return Err(self.fail("TypeError", format!("{}() ничего не принимает: нет __init__", c.name))) }
        Ok(made)
    }

    // --- Пределы ---

    pub(crate) fn bad(&self, why: impl Into<String>) -> Box<Fail> { Box::new(Fail { kind: "".into(), why: why.into(), line: self.line, trace: vec![], thrown: None }) }
    /// Ошибка, которую программа может поймать.
    pub fn fail(&self, kind: &str, why: impl Into<String>) -> Box<Fail> { Box::new(Fail { kind: kind.into(), why: why.into(), line: self.line, trace: vec![], thrown: None }) }
    pub(crate) fn big(&self) -> Box<Fail> { self.fail("OverflowError", "число слишком большое") }
    #[inline]
    pub fn burn(&mut self, n: usize) -> R<()> {
        self.fuel -= n as i64;
        if self.fuel < 0 { return self.tick() }
        if self.base != 0 && self.base.abs_diff(here()) > self.limits.stack { return Err(self.bad("слишком глубокая рекурсия")) }
        Ok(())
    }
    #[cold]
    fn tick(&mut self) -> R<()> { self.fuel = TICK; if (self.clock)() > self.until { Err(self.bad("скрипт работает слишком долго: похоже на бесконечный цикл")) } else { Ok(()) } }
    #[inline]
    pub fn charge(&mut self, bytes: usize) -> R<()> { self.used = self.used.saturating_add(bytes); if self.used > self.limits.memory { Err(self.bad("скрипт занял слишком много памяти за один вызов")) } else { Ok(()) } }
    fn down(&mut self) -> R<()> { self.deep += 1; if self.deep > 60 { Err(self.bad("слишком глубокая вложенность")) } else { Ok(()) } }

    pub(crate) fn key(&mut self, v: &Value) -> R<()> {
        match v {
            Value::Str(s) => self.burn(s.len() / 64),
            Value::Tuple(t) => { self.burn(t.items.len())?; t.items.iter().try_for_each(|x| self.key(x)) }
            Value::List(_) | Value::Dict(_) | Value::Set(_) => Err(self.fail("TypeError", format!("{} не может быть ключом, возьми tuple", v.kind()))),
            _ => Ok(()),
        }
    }
    pub fn text(&mut self, s: impl Into<Rc<str>>) -> R { let s = s.into(); self.burn(s.len() / 64)?; self.charge(16 + s.len())?; Ok(Value::Str(s)) }
    pub fn list(&mut self, l: Vec<Value>) -> R { self.burn(l.len() / 16)?; self.charge(56 + l.len() * 24)?; Ok(l.into()) }
    pub fn tuple(&mut self, l: Vec<Value>) -> R { self.burn(l.len() / 16)?; self.charge(40 + l.len() * 24)?; let t = Value::tuple(l); if matches!(&t, Value::Tuple(t) if t.deep > 60) { return Err(self.bad("слишком глубокая вложенность")) } Ok(t) }
    pub(crate) fn push(&mut self, l: &List, v: Value) -> R<()> { self.burn(1)?; self.charge(24)?; l.borrow_mut().push(v); Ok(()) }
    pub(crate) fn add(&mut self, s: &Set, v: Value) -> R<()> { self.burn(1)?; self.key(&v)?; if s.borrow_mut().insert(v) { self.charge(48)? } Ok(()) }
    pub fn put(&mut self, d: &Dict, k: Value, v: Value) -> R<()> { self.burn(1)?; self.key(&k)?; let old = d.map.borrow_mut().insert(k, v); if old.is_none() { self.charge(72)? } Ok(()) }
    pub(crate) fn extend(&mut self, l: &List, from: &Value) -> R<()> { let all = self.spread(from)?; self.charge(all.len() * 24)?; l.borrow_mut().extend(all); Ok(()) }

    // --- Имена ---

    fn slot(n: &Name, f: &mut Frame, make: bool) -> Rc<Slot> {
        match n.at.get() {
            At::Local(i) => { let s = &mut f.slots[i as usize]; if let Local::Shared(r) = s { return r.clone() } let r = Rc::new(Slot(RefCell::new(if let Local::Own(v) = std::mem::replace(s, Local::Empty) { Some(v) } else { None }))); if make { *s = Local::Shared(r.clone()) } r }
            At::Up(i) => f.of.up[i as usize].clone(),
            _ => n.global.get().cloned().unwrap_or_default(),
        }
    }
    fn read(&mut self, n: &Name, f: &Frame) -> R {
        let v = match n.at.get() {
            At::Local(i) => match &f.slots[i as usize] { Local::Own(v) => return Ok(v.clone()), Local::Shared(s) => s.0.borrow().clone(), Local::Empty => None },
            At::Up(i) => f.of.up[i as usize].0.borrow().clone(),
            _ => n.global.get().and_then(|s| s.0.borrow().clone()),
        };
        if let Some(v) = v { return Ok(v) }
        self.line = n.line;
        let name = n.name.borrow().clone();
        if n.at.get() != At::Global { return Err(self.fail("UnboundLocalError", format!("переменной «{}» ещё не дали значение", name.split('#').next().unwrap_or("")))) }
        if let Some(v) = self.given.get(&name) { return Ok(v.clone()) }
        if let Some(v) = library::function(&name) { return Ok(Value::Native(v)) }
        if let Some(c) = self.errors.get(&*name) { return Ok(Value::Class(c.clone())) }
        Err(self.fail("NameError", if self.std.contains_key(&*name) { format!("сначала напиши в начале файла: import {name}") }
            else if ["open", "eval", "exec", "compile", "input", "globals", "locals", "vars", "dir", "__import__", "breakpoint"].contains(&&*name) { format!("функции «{name}» здесь нет: скрипт не видит компьютера") }
            else { format!("имени «{name}» нет") }))
    }
    fn write(n: &Name, f: &mut Frame, v: Option<Value>) {
        let old = match n.at.get() {
            At::Local(i) => match &mut f.slots[i as usize] { Local::Shared(s) => s.0.replace(v), s => { let new = v.map_or(Local::Empty, Local::Own); if let Local::Own(old) = std::mem::replace(s, new) { Some(old) } else { None } } },
            At::Up(i) => f.of.up[i as usize].0.replace(v),
            _ => n.global.get().and_then(|s| s.0.replace(v)),
        };
        drop(old);
    }

    fn import(&mut self, name: &str, from: &str) -> R<Rc<Module>> {
        if let Some(m) = self.std.get(name) { return Ok(m.clone()) }
        match self.host.clone().file(from, name) {
            Some(Ok((file, text))) => { if let Some(m) = self.files.get(&file) { return Ok(m.clone()) } self.load(&file, &text) }
            Some(Err(e)) => Err(self.fail("ImportError", e)),
            None => { let mut all: Vec<_> = self.std.keys().copied().collect(); all.sort(); Err(self.fail("ImportError", format!("модуля «{name}» нет. Есть: {}", all.join(", ")))) }
        }
    }

    // --- Поля ---

    fn own_method(&self, o: &Value, name: &str) -> Option<&'static Native> {
        if matches!(o, Value::Instance(_) | Value::Handle(_)) { return None }
        let m = library::method(o.kind(), name)?;
        // У данных игры поле важнее метода с тем же именем.
        if let Value::Dict(d) = o && d.record && d.map.borrow().contains_key(&Value::from(name)) { return None }
        Some(m)
    }
    fn tie(me: &Value, v: Value) -> Value { if matches!(v, Value::Func(_) | Value::Native(_) | Value::Host(_)) { Value::Bound(Rc::new((me.clone(), v))) } else { v } }
    /// Сценарий сущности: чего нет у него самого, то ищем у сущности.
    fn entity(i: &Instance) -> Option<u64> { if let Some(Value::Handle(h)) = i.has.borrow().get("entity") { Some(*h) } else { None } }

    pub fn attr(&mut self, o: &Value, name: &str, of: Option<&Node>) -> R {
        match o {
            Value::Instance(i) => {
                if let Some(v) = i.has.borrow().get(name) { return Ok(v.clone()) }
                if let Some(v) = i.class.find(name) { return Ok(Self::tie(o, v)) }
                if name == "__class__" { return Ok(Value::Class(i.class.clone())) }
                if let Some(h) = Self::entity(i) && !name.starts_with("__") { return self.attr(&Value::Handle(h), name, of) }
            }
            Value::Dict(d) if d.record => if let Some(v) = d.map.borrow().get(&Value::from(name)) { return Ok(v.clone()) },
            Value::Vec(v) => if let Some(i) = ["x", "y", "z"].iter().position(|x| *x == name) { return Ok(v[i].into()) },
            Value::Handle(id) => {
                if let Some(v) = self.host.clone().get(self, *id, name)? { return Ok(v) }
                let (id, n) = (*id, name.to_string());
                return Ok(Self::host_fn(name, move |vm, a| vm.host.clone().call(vm, id, &n, a)));
            }
            Value::Module(m) => {
                if let Some(v) = Self::find(m, name) { return Ok(v) }
                if m.open {
                    let v = self.host.clone().open(self, &m.name, name)?;
                    m.of.borrow_mut().insert(name.into(), Rc::new(Slot(RefCell::new(Some(v.clone())))));
                    return Ok(v);
                }
            }
            Value::Class(c) => { if let Some(v) = c.find(name) { return Ok(v) } if name == "__name__" { return Ok(Value::Str(c.name.clone())) } }
            Value::Func(c) if name == "__name__" => return Ok(Value::Str(c.code.name.clone())),
            Value::Native(n) => { if name == "__name__" { return Ok(n.name.into()) } if let Some(m) = library::method(n.name, name) { return Ok(Value::Native(m)) } }
            Value::Super(s) => {
                if let Some(v) = s.0.as_ref().and_then(|c| c.find(name)) { return Ok(Self::tie(&s.1, v)) }
                if name == "__init__" { return Ok(Value::Native(library::function("object.__init__").unwrap())) }
            }
            _ => {}
        }
        if let Some(m) = self.own_method(o, name) { return Ok(Value::Bound(Rc::new((o.clone(), Value::Native(m))))) }
        Err(self.fail("AttributeError", match o {
            Value::None => format!("«{}» пусто (None), поля «{name}» у него нет", of.map_or("значение".into(), label)),
            Value::Module(m) => format!("в модуле {} нет «{name}»", m.name),
            _ => format!("у {} нет «{name}»", o.kind()),
        }))
    }
    pub fn set_attr(&mut self, o: &Value, name: &Rc<str>, v: Value) -> R<()> {
        self.burn(1)?;
        match o {
            Value::Instance(i) => {
                if let Some(h) = Self::entity(i) && self.host.field(name) && i.class.find(name).is_none() { return self.host.clone().set(self, h, name, &v) }
                let old = i.has.borrow_mut().insert(name.clone(), v);
                if old.is_none() { self.charge(72)? }
                Ok(())
            }
            Value::Handle(h) => self.host.clone().set(self, *h, name, &v),
            Value::Class(c) if !c.own => { let old = c.of.borrow_mut().insert(name.clone(), v); drop(old); self.charge(72) }
            Value::Dict(d) if d.record => self.put(d, Value::Str(name.clone()), v),
            Value::Vec(_) => Err(self.fail("AttributeError", "vec не меняется по частям: запиши новый, например pos = vec(5, pos.y, pos.z)")),
            _ => Err(self.fail("AttributeError", format!("у {} нельзя задать «{name}»", o.kind()))),
        }
    }

    // --- Элементы ---

    pub(crate) fn place(&self, k: &Value, size: usize, what: &str) -> R<usize> {
        let Some(n) = k.int() else { return Err(self.fail("TypeError", format!("номер в {what} должен быть целым числом, а здесь {}", k.kind()))) };
        let i = if n < 0 { n.saturating_add(size as i64) } else { n };
        if i >= 0 && (i as usize) < size { Ok(i as usize) } else { Err(self.fail("IndexError", format!("номера {n} нет, всего {size}"))) }
    }
    fn no_key(&mut self, k: &Value) -> Box<Fail> { match self.show(k, true) { Ok(s) => self.fail("KeyError", format!("в словаре нет {}", cut(&s))), Err(e) => e } }

    pub(crate) fn item(&mut self, o: &Value, k: &Value) -> R {
        match o {
            Value::List(l) => { let i = self.place(k, l.borrow().len(), "list")?; Ok(l.borrow()[i].clone()) }
            Value::Tuple(t) => Ok(t.items[self.place(k, t.items.len(), "tuple")?].clone()),
            Value::Vec(v) => Ok(v[self.place(k, 3, "vec")?].into()),
            Value::Str(s) => {
                if s.is_ascii() { let i = self.place(k, s.len(), "str")?; return Ok((&s[i..i + 1]).into()) }
                let n = s.chars().count();
                self.burn(n / 16)?;
                let i = self.place(k, n, "str")?;
                Ok(s.chars().nth(i).unwrap().to_string().into())
            }
            Value::Dict(d) => { self.key(k)?; let v = d.map.borrow().get(k).cloned(); match v { Some(v) => Ok(v), None => Err(self.no_key(k)) } }
            Value::Range(r) => { let i = self.place(k, range_len(r), "range")?; Ok(Value::Int(r[0] + i as i64 * r[2])) }
            _ => match self.magic(o, "__getitem__", vec![k.clone()])? { Some(v) => Ok(v), None => Err(self.fail("TypeError", format!("у {} нельзя взять элемент в скобках", o.kind()))) },
        }
    }
    fn set_item(&mut self, o: &Value, k: &Value, v: Value) -> R<()> {
        self.burn(1)?;
        match o {
            Value::List(l) => { let i = self.place(k, l.borrow().len(), "list")?; let old = std::mem::replace(&mut l.borrow_mut()[i], v); drop(old); Ok(()) }
            Value::Dict(d) => self.put(d, k.clone(), v),
            _ => if self.magic(o, "__setitem__", vec![k.clone(), v])?.is_some() { Ok(()) } else { Err(self.fail("TypeError", format!("{} нельзя менять по номеру", o.kind()))) },
        }
    }
    fn drop_item(&mut self, o: &Value, k: &Value) -> R<()> {
        match o {
            Value::List(l) => { let n = l.borrow().len(); self.burn(n / 32)?; let i = self.place(k, n, "list")?; let old = l.borrow_mut().remove(i); drop(old); Ok(()) }
            Value::Dict(d) => { self.key(k)?; self.burn(d.map.borrow().len() / 8)?; let old = d.map.borrow_mut().shift_remove(k); if old.is_none() { return Err(self.no_key(k)) } Ok(()) }
            _ => Err(self.fail("TypeError", format!("из {} нельзя удалить", o.kind()))),
        }
    }
    fn slice(&mut self, o: &Value, a: &Value, b: &Value, step: &Value) -> R {
        let size = match o { Value::Str(s) => s.chars().count(), Value::List(l) => l.borrow().len(), Value::Tuple(t) => t.items.len(), _ => return Err(self.fail("TypeError", format!("у {} нельзя взять срез", o.kind()))) } as i64;
        let whole = |v: &Value, or: i64| -> R<i64> { if v.is_none() { Ok(or) } else { v.int().map(|n| n.clamp(-(1 << 60), 1 << 60)).ok_or_else(|| self.fail("TypeError", format!("границы среза это целые числа, а здесь {}", v.kind()))) } };
        let by = whole(step, 1)?;
        if by == 0 { return Err(self.fail("ValueError", "шаг среза не может быть нулём")) }
        let side = |v: &Value, or: i64| -> R<i64> { let i = whole(v, or)?; if v.is_none() { return Ok(i) } let i = if i < 0 { if i < -size { -1 } else { i + size } } else { i }; Ok(if by > 0 { i.clamp(0, size) } else { i.clamp(-1, size - 1) }) };
        let (from, to) = (side(a, if by > 0 { 0 } else { size - 1 })?, side(b, if by > 0 { size } else { -1 })?);
        let n = (if by > 0 { (to - from + by - 1) / by } else { (from - to - by - 1) / -by }).max(0) as usize;
        self.burn(n / 16 + size as usize / 64)?;
        let at = |i: usize| (from + i as i64 * by) as usize;
        match o {
            Value::Str(s) => { let r: String = if by == 1 { s.chars().skip(from as usize).take(n).collect() } else { let c: Vec<char> = s.chars().collect(); (0..n).map(|i| c[at(i)]).collect() }; self.text(r) }
            Value::List(l) => { let r = (0..n).map(|i| l.borrow()[at(i)].clone()).collect(); self.list(r) }
            Value::Tuple(t) => { let r = (0..n).map(|i| t.items[at(i)].clone()).collect(); self.tuple(r) }
            _ => unreachable!(),
        }
    }

    // --- Обход ---

    pub(crate) fn over(&mut self, v: &Value) -> R<Rc<RefCell<Walk>>> {
        self.charge(72)?;
        let walk = |keys, size| Ok(Rc::new(RefCell::new(Walk { of: v.clone(), keys, size, at: 0 })));
        match v {
            Value::Iter(w) => Ok(w.clone()),
            Value::Set(s) => { let n = s.borrow().len(); self.burn(n / 8)?; self.charge(n * 24)?; walk(Some(s.borrow().iter().cloned().collect()), 0) }
            Value::Str(s) => { self.burn(s.len() / 16)?; self.charge(s.len() * 24)?; walk(Some(s.chars().map(|c| Value::from(&*c.encode_utf8(&mut [0; 4]))).collect()), 0) }
            Value::Vec(x) => walk(Some(x.iter().map(|n| Value::Float(*n)).collect()), 0),
            Value::List(_) | Value::Tuple(_) | Value::Range(_) => walk(None, 0),
            Value::Dict(d) => walk(None, d.map.borrow().len()),
            Value::None => Err(self.fail("TypeError", "по None нельзя пройти циклом")),
            Value::Int(n) => Err(self.fail("TypeError", format!("по int нельзя пройти циклом, нужно range({n})"))),
            _ => Err(self.fail("TypeError", format!("по {} нельзя пройти циклом", v.kind()))),
        }
    }
    pub(crate) fn step(&mut self, w: &RefCell<Walk>) -> R<Option<Value>> {
        self.burn(1)?;
        let mut w = w.borrow_mut();
        let i = w.at;
        let v = match (&w.keys, &w.of) {
            (Some(k), _) => k.get(i).cloned(),
            (_, Value::List(l)) => l.borrow().get(i).cloned(),
            (_, Value::Tuple(t)) => t.items.get(i).cloned(),
            (_, Value::Range(r)) => (i < range_len(r)).then(|| Value::Int(r[0] + i as i64 * r[2])),
            (_, Value::Dict(d)) => { let m = d.map.borrow(); if m.len() != w.size { return Err(self.fail("RuntimeError", "словарь изменился во время обхода, пройди по list(словарь)")) } m.get_index(i).map(|x| x.0.clone()) }
            _ => None,
        };
        if v.is_some() { w.at += 1 }
        Ok(v)
    }
    /// Все значения разом, копией: пока идёт работа, программа может менять исходный список.
    pub fn spread(&mut self, v: &Value) -> R<Vec<Value>> {
        match v {
            Value::Tuple(t) => { self.burn(t.items.len() / 16)?; Ok(t.items.clone()) }
            Value::List(l) => { let n = l.borrow().len(); self.burn(n / 16)?; self.charge(n * 24)?; Ok(l.borrow().clone()) }
            _ => { let w = self.over(v)?; let mut all = vec![]; while let Some(x) = self.step(&w)? { self.charge(24)?; all.push(x) } Ok(all) }
        }
    }

    // --- Сравнение и счёт ---

    pub(crate) fn magic(&mut self, o: &Value, name: &str, args: Vec<Value>) -> R<Option<Value>> {
        let Value::Instance(i) = o else { return Ok(None) };
        let Some(f) = i.class.find(name) else { return Ok(None) };
        let mut l = vec![o.clone()];
        l.extend(args);
        self.invoke(&f, Args::of(l), None).map(Some)
    }
    pub fn truth(&mut self, v: &Value) -> R<bool> {
        Ok(match v {
            Value::None => false, Value::Bool(b) => *b, Value::Int(n) => *n != 0, Value::Float(n) => *n != 0.0, Value::Str(s) => !s.is_empty(), Value::List(l) => !l.borrow().is_empty(), Value::Tuple(t) => !t.items.is_empty(),
            Value::Dict(d) => !d.map.borrow().is_empty(), Value::Set(s) => !s.borrow().is_empty(), Value::Range(r) => range_len(r) > 0,
            Value::Instance(_) => { let b = match self.magic(v, "__bool__", vec![])? { Some(b) => Some(b), None => self.magic(v, "__len__", vec![])? }; !matches!(b, Some(Value::Bool(false) | Value::Int(0) | Value::None)) }
            _ => true,
        })
    }

    pub(crate) fn same(&mut self, a: &Value, b: &Value) -> R<bool> {
        self.burn(1)?;
        if let Value::Instance(x) = a { if matches!(b, Value::Instance(y) if Rc::ptr_eq(x, y)) { return Ok(true) } return match self.magic(a, "__eq__", vec![b.clone()])? { Some(v) => self.truth(&v), None => Ok(false) } }
        if !matches!(a, Value::List(_) | Value::Tuple(_) | Value::Dict(_) | Value::Set(_) | Value::Range(_)) { return Ok(a == b) }
        if a.is(b) { return Ok(true) }
        self.down()?;
        // __eq__ может менять списки прямо во время сравнения, поэтому берём по одному и ничего не держим.
        let yes = match (a, b) {
            (Value::List(x), Value::List(y)) => { let mut yes = x.borrow().len() == y.borrow().len(); let mut i = 0; while yes { let (Some(p), Some(q)) = (x.borrow().get(i).cloned(), y.borrow().get(i).cloned()) else { break }; yes = self.same(&p, &q)?; i += 1 } yes }
            (Value::Tuple(x), Value::Tuple(y)) => { let mut yes = x.items.len() == y.items.len(); for (p, q) in x.items.iter().zip(&y.items) { if !yes { break } yes = self.same(p, q)? } yes }
            (Value::Dict(x), Value::Dict(y)) => { let mut yes = x.map.borrow().len() == y.map.borrow().len(); let mut i = 0; while yes { let Some((k, v)) = x.map.borrow().get_index(i).map(|p| (p.0.clone(), p.1.clone())) else { break }; let o = y.map.borrow().get(&k).cloned(); yes = match o { Some(o) => self.same(&v, &o)?, None => false }; i += 1 } yes }
            (Value::Set(x), Value::Set(y)) => { self.burn(x.borrow().len())?; *x.borrow() == *y.borrow() }
            (Value::Range(x), Value::Range(y)) => { let n = range_len(x); n == range_len(y) && (n == 0 || x[0] == y[0] && (n == 1 || x[2] == y[2])) }
            _ => false,
        };
        self.deep -= 1;
        Ok(yes)
    }

    pub(crate) fn less(&mut self, a: &Value, b: &Value, or: bool) -> R<bool> {
        self.burn(1)?;
        Ok(match (a, b) {
            (Value::Str(x), Value::Str(y)) => { self.burn(x.len().min(y.len()) / 64)?; x < y || or && x == y }
            (Value::Int(x), Value::Int(y)) => x < y || or && x == y,
            _ if a.num().is_some() && b.num().is_some() => { let (x, y) = (a.num().unwrap(), b.num().unwrap()); x < y || or && x == y }
            (Value::List(_), Value::List(_)) | (Value::Tuple(_), Value::Tuple(_)) => {
                self.down()?;
                let (p, q) = (self.spread(a)?, self.spread(b)?);
                let mut yes = p.len() < q.len() || or && p.len() == q.len();
                for (u, v) in p.iter().zip(&q) { if !self.same(u, v)? { yes = self.less(u, v, false)?; break } }
                self.deep -= 1;
                yes
            }
            (Value::Set(x), Value::Set(y)) => { self.burn(x.borrow().len())?; x.borrow().is_subset(&y.borrow()) && (or || x.borrow().len() < y.borrow().len()) }
            _ => match self.magic(a, if or { "__le__" } else { "__lt__" }, vec![b.clone()])? { Some(v) => self.truth(&v)?, None => return Err(self.fail("TypeError", format!("нельзя сравнить {} и {}", a.kind(), b.kind()))) },
        })
    }

    pub(crate) fn within(&mut self, set: &Value, v: &Value) -> R<bool> {
        match set {
            Value::Str(s) => { let Some(q) = v.str() else { return Err(self.fail("TypeError", format!("искать в str можно только str, а здесь {}", v.kind()))) }; self.burn(s.len() / 32)?; Ok(s.contains(q)) }
            Value::Dict(d) => { self.key(v)?; Ok(d.map.borrow().contains_key(v)) }
            Value::Set(s) => { self.key(v)?; Ok(s.borrow().contains(v)) }
            Value::Range(r) if v.int().is_some() => { let n = v.int().unwrap() as i128; let (a, b, s) = (r[0] as i128, r[1] as i128, r[2] as i128); Ok((if s > 0 { n >= a && n < b } else { n <= a && n > b }) && (n - a) % s == 0) }
            _ => {
                if let Some(x) = self.magic(set, "__contains__", vec![v.clone()])? { return self.truth(&x) }
                let w = self.over(set)?;
                while let Some(x) = self.step(&w)? { if self.same(&x, v)? { return Ok(true) } }
                Ok(false)
            }
        }
    }

    pub fn number(&self, v: &Value, what: &str) -> R<f64> { v.num().ok_or_else(|| self.fail("TypeError", format!("{what}: нужно число, а здесь {}", v.kind()))) }
    pub fn whole(&self, v: &Value, what: &str) -> R<i64> { v.int().ok_or_else(|| self.fail("TypeError", format!("{what}: нужно целое число, а здесь {}", v.kind()))) }

    pub(crate) fn math(&mut self, op: Op, a: &Value, b: &Value) -> R {
        match (a, b) {
            (Value::Int(x), Value::Int(y)) => return self.wholes(op, *x, *y),
            (Value::Float(x), Value::Float(y)) => return self.reals(op, *x, *y),
            _ => if let (Some(x), Some(y)) = (a.num(), b.num()) { return if matches!(a, Value::Float(_)) || matches!(b, Value::Float(_)) { self.reals(op, x, y) } else { self.wholes(op, a.int().unwrap(), b.int().unwrap()) } },
        }
        let each = |x: &[f64; 3], y: &[f64; 3]| -> Option<Value> { let f: fn(f64, f64) -> f64 = match op { Op::Add => |a, b| a + b, Op::Sub => |a, b| a - b, Op::Mul => |a, b| a * b, Op::Div => |a, b| a / b, _ => return None }; Some([f(x[0], y[0]), f(x[1], y[1]), f(x[2], y[2])].into()) };
        let one = |v: &Value| match v { Value::Vec(v) => Some(**v), v => v.num().filter(|_| matches!(op, Op::Mul | Op::Div)).map(|n| [n; 3]) };
        if (matches!(a, Value::Vec(_)) || matches!(b, Value::Vec(_))) && let (Some(x), Some(y)) = (one(a), one(b)) && let Some(v) = each(&x, &y) {
            if op == Op::Div && y.contains(&0.0) { return Err(self.fail("ZeroDivisionError", "деление на ноль")) }
            return Ok(v);
        }
        match (op, a, b) {
            (Op::Add, Value::Str(x), Value::Str(y)) => { self.charge(x.len() + y.len())?; return self.text([&**x, y].concat()) }
            (Op::Add, Value::List(_), Value::List(_)) => { let mut l = self.spread(a)?; l.extend(self.spread(b)?); return self.list(l) }
            (Op::Add, Value::Tuple(_), Value::Tuple(_)) => { let mut l = self.spread(a)?; l.extend(self.spread(b)?); return self.tuple(l) }
            (Op::Add, Value::Str(_), _) | (Op::Add, _, Value::Str(_)) => return Err(self.fail("TypeError", format!("нельзя сложить {} и {}: возьми str(…) или f-строку", a.kind(), b.kind()))),
            (Op::Mul, ..) => {
                let (s, n) = if a.int().is_some() { (b, a) } else { (a, b) };
                if let (Some(n), true) = (n.int(), matches!(s, Value::Str(_) | Value::List(_) | Value::Tuple(_))) {
                    let n = n.max(0) as usize;
                    let size = match s { Value::Str(s) => s.len(), Value::List(l) => l.borrow().len() * 24, Value::Tuple(t) => t.items.len() * 24, _ => 0 };
                    if size == 0 { return if matches!(s, Value::Str(_)) { Ok("".into()) } else if matches!(s, Value::List(_)) { self.list(vec![]) } else { Ok(s.clone()) } }
                    self.charge(size.saturating_mul(n))?;
                    self.burn(size * n / 64)?;
                    return match s { Value::Str(s) => self.text(s.repeat(n)), Value::List(l) => { let one = l.borrow().clone(); let all = (0..n).flat_map(|_| one.iter().cloned()).collect(); self.list(all) } _ => { let one = self.spread(s)?; let all = (0..n).flat_map(|_| one.iter().cloned()).collect(); self.tuple(all) } };
                }
            }
            (Op::Mod, Value::Str(f), _) => { let l = if let Value::Tuple(t) = b { t.items.clone() } else { vec![b.clone()] }; let s = self.percent(f, l)?; return self.text(s) }
            (Op::Or | Op::And | Op::Sub | Op::Xor, Value::Set(x), Value::Set(y)) => {
                self.burn(x.borrow().len() + y.borrow().len())?;
                let r: IndexSet<Value> = { let (x, y) = (x.borrow(), y.borrow()); match op { Op::Or => x.union(&y).cloned().collect(), Op::And => x.intersection(&y).cloned().collect(), Op::Sub => x.difference(&y).cloned().collect(), _ => x.symmetric_difference(&y).cloned().collect() } };
                self.charge(r.len() * 48)?;
                return Ok(Value::Set(Rc::new(Set(RefCell::new(r)))));
            }
            (Op::Or, Value::Dict(x), Value::Dict(y)) => { let n = x.map.borrow().len() + y.map.borrow().len(); self.burn(n)?; self.charge(n * 72)?; let mut m = x.map.borrow().clone(); m.extend(y.map.borrow().iter().map(|(k, v)| (k.clone(), v.clone()))); return Ok(m.into()) }
            _ => {}
        }
        if let Some(n) = match op { Op::Add => Some("__add__"), Op::Sub => Some("__sub__"), Op::Mul => Some("__mul__"), Op::Div => Some("__truediv__"), _ => None } && let Some(v) = self.magic(a, n, vec![b.clone()])? { return Ok(v) }
        Err(self.fail("TypeError", format!("«{}» между {} и {} не работает", op.sign(), a.kind(), b.kind())))
    }
    pub(crate) fn reals(&mut self, op: Op, a: f64, b: f64) -> R {
        if b == 0.0 && matches!(op, Op::Div | Op::Floor | Op::Mod) { return Err(self.fail("ZeroDivisionError", "деление на ноль")) }
        let rest = || { let m = a % b; if m != 0.0 && (m < 0.0) != (b < 0.0) { m + b } else { m } };
        Ok(Value::Float(match op {
            Op::Add => a + b, Op::Sub => a - b, Op::Mul => a * b, Op::Div => a / b, Op::Mod => rest(), Op::Floor => ((a - rest()) / b).round(),
            Op::Pow => {
                if a == 0.0 && b < 0.0 { return Err(self.fail("ZeroDivisionError", "ноль нельзя возвести в отрицательную степень")) }
                if a < 0.0 && b.fract() != 0.0 { return Err(self.fail("ValueError", "дробная степень отрицательного числа")) }
                let p = a.powf(b);
                if p.is_infinite() && a.is_finite() && b.is_finite() { return Err(self.big()) }
                p
            }
            _ => return Err(self.fail("TypeError", format!("«{}» работает только с целыми числами", op.sign()))),
        }))
    }
    fn wholes(&mut self, op: Op, a: i64, b: i64) -> R {
        let r = match op {
            Op::Add => a.checked_add(b), Op::Sub => a.checked_sub(b), Op::Mul => a.checked_mul(b), Op::And => Some(a & b), Op::Or => Some(a | b), Op::Xor => Some(a ^ b),
            Op::Div | Op::Floor | Op::Mod if b == 0 => return Err(self.fail("ZeroDivisionError", "деление на ноль")),
            Op::Div => return Ok(Value::Float(a as f64 / b as f64)),
            Op::Floor => a.checked_div(b).map(|q| if a % b != 0 && (a % b < 0) != (b < 0) { q - 1 } else { q }),
            Op::Mod => Some(if b == -1 { 0 } else { let m = a % b; if m != 0 && (m < 0) != (b < 0) { m + b } else { m } }),
            Op::Pow => { if b < 0 { return self.reals(op, a as f64, b as f64) } match a { 0 | 1 => Some(if b == 0 { 1 } else { a }), -1 => Some(if b % 2 == 0 { 1 } else { -1 }), _ => u32::try_from(b).ok().and_then(|b| a.checked_pow(b)) } }
            Op::Left | Op::Right => { if b < 0 { return Err(self.fail("ValueError", "сдвиг не может быть отрицательным")) } if op == Op::Right { Some(a >> b.min(63)) } else if a == 0 { Some(0) } else if b > 62 { None } else { i64::try_from((a as i128) << b).ok() } }
        };
        r.map(Value::Int).ok_or_else(|| self.big())
    }

    // --- Ошибки ---

    fn raise(&mut self, what: Option<Value>) -> Box<Fail> {
        let Some(mut v) = what else { return self.now.clone().unwrap_or_else(|| self.fail("RuntimeError", "raise без ошибки работает только внутри except")) };
        if let Value::Class(_) = v { v = match self.invoke(&v, Args::default(), None) { Ok(v) => v, Err(e) => return e } }
        let root = self.errors["Exception"].clone();
        let Value::Instance(i) = &v else { return self.fail("TypeError", format!("raise ждёт ошибку, например ValueError(\"почему\"), а здесь {}", v.kind())) };
        if !i.class.is(&root) { return self.fail("TypeError", format!("raise ждёт ошибку, а {} не наследник Exception", i.class.name)) }
        let why = match self.show(&v, false) { Ok(s) => cut(&s), Err(e) => return e };
        Box::new(Fail { kind: i.class.name.clone(), why, line: self.line, trace: vec![], thrown: Some(i.clone()) })
    }
    fn thrown(&mut self, e: &Fail) -> R<Rc<Instance>> {
        if let Some(t) = &e.thrown { return Ok(t.clone()) }
        let class = self.errors.get(&*e.kind).unwrap_or(&self.errors["RuntimeError"]).clone();
        let i = Rc::new(Instance { class, has: RefCell::default() });
        let why = self.text(e.why.as_str())?;
        let t = self.tuple(vec![why])?;
        i.has.borrow_mut().insert("args".into(), t);
        Ok(i)
    }

    // --- Отладчик ---

    fn look(&mut self, n: &Node, f: &Frame) -> R<()> {
        let file = f.of.code.file.clone();
        if !self.next && !self.points.get(&*file).is_some_and(|p| p.contains(&n.line)) { return Ok(()) }
        let vars = f.of.code.names.borrow().iter().zip(&f.slots).filter(|x| !x.0.contains('#')).filter_map(|(n, s)| Some((n.to_string(), self.peek(&match s { Local::Own(v) => v.clone(), Local::Shared(s) => s.0.borrow().clone()?, Local::Empty => return None }, 0)))).collect();
        let mut line = n.line;
        let stack = self.calls.iter().rev().map(|(c, back)| { let s = format!("{}, {}:{line}", c.name, c.file); line = *back; s }).collect();
        // Пока человек смотрит, время скрипта не идёт.
        let left = self.until - (self.clock)();
        let go = self.pause.as_ref().map_or(Go::On, |p| p(Stop { file, line: n.line, vars, stack }));
        self.until = (self.clock)() + left.max(0.1);
        if let Some(p) = self.fresh.borrow_mut().take() { self.points = p }
        self.next = go == Go::Next;
        self.watch = self.next || self.points.values().any(|p| !p.is_empty());
        if go == Go::Abort { Err(self.bad("остановлено отладчиком")) } else { Ok(()) }
    }
    /// Значение для человека: без вызовов кода программы.
    pub fn peek(&self, v: &Value, deep: u32) -> serde_json::Value {
        use serde_json::{Value as J, json};
        if deep > 4 { return json!("…") }
        match v {
            Value::Instance(i) => {
                let mut o = serde_json::Map::new();
                let up = i.class.line();
                for c in up.iter().rev() { for (k, v) in c.of.borrow().iter() { if !matches!(v, Value::Func(_) | Value::Native(_)) { o.insert(k.to_string(), self.peek(v, deep + 1)); } } }
                for (k, v) in i.has.borrow().iter() { if &**k != "entity" { o.insert(k.to_string(), self.peek(v, deep + 1)); } }
                J::Object(o)
            }
            Value::List(l) => l.borrow().iter().take(100).map(|x| self.peek(x, deep + 1)).collect(),
            Value::Tuple(l) => l.items.iter().take(100).map(|x| self.peek(x, deep + 1)).collect(),
            Value::Set(l) => l.borrow().iter().take(100).map(|x| self.peek(x, deep + 1)).collect(),
            Value::Dict(d) => J::Object(d.map.borrow().iter().take(100).map(|(k, v)| (match k { Value::Str(s) => s.to_string(), k => self.peek(k, deep + 1).to_string() }, self.peek(v, deep + 1))).collect()),
            Value::Handle(h) => json!(self.host.show(*h)),
            v => to_json(v).unwrap_or_else(|_| json!(format!("<{}>", v.kind()))),
        }
    }

    // --- Команды ---

    fn all(&mut self, list: &Body, f: &mut Frame) -> R<Flow> {
        for n in list {
            self.burn(1)?;
            self.line = n.line;
            if self.watch { self.look(n, f)? }
            let r = self.act(n, f)?;
            if r != Flow::Next { return Ok(r) }
        }
        Ok(Flow::Next)
    }

    fn act(&mut self, n: &Node, f: &mut Frame) -> R<Flow> {
        match &n.kind {
            Kind::Drop(a) => { self.eval(a, f)?; }
            Kind::Set(to, v) => { let v = self.eval(v, f)?; if let [Node { kind: Kind::Name(x), .. }] = &to[..] { Self::write(x, f, Some(v)) } else { for t in to { self.store(t, f, v.clone())? } } }
            Kind::Step(p, op) => {
                let (to, v) = &**p;
                match &to.kind {
                    // Хозяин и ключ считаются один раз.
                    Kind::Index(p) => { let (o, k) = (self.eval(&p.0, f)?, self.eval(&p.1, f)?); self.line = n.line; let a = self.item(&o, &k)?; let r = self.bump(*op, a, v, f, n.line)?; self.set_item(&o, &k, r)? }
                    Kind::Attr(o, name) => { let x = self.eval(o, f)?; self.line = n.line; let a = self.attr(&x, name, Some(o))?; let r = self.bump(*op, a, v, f, n.line)?; self.set_attr(&x, name, r)? }
                    _ => { let a = self.eval(to, f)?; let r = self.bump(*op, a, v, f, n.line)?; self.store(to, f, r)? }
                }
            }
            Kind::If(parts) => for (test, body) in parts { if match test { Some(t) => { let v = self.eval(t, f)?; self.truth(&v)? } None => true } { return self.all(body, f) } },
            Kind::Return(v) => { f.result = match v { Some(v) => self.eval(v, f)?, None => Value::None }; return Ok(Flow::Return) }
            Kind::Pass => {}
            Kind::Break => return Ok(Flow::Break),
            Kind::Continue => return Ok(Flow::Continue),
            Kind::Block(b) => return self.all(b, f),
            Kind::While(test, body, other) => loop {
                self.burn(1)?;
                let v = self.eval(test, f)?;
                if !self.truth(&v)? { return self.all(other, f) }
                match self.all(body, f)? { Flow::Break => break, Flow::Return => return Ok(Flow::Return), _ => {} }
            },
            Kind::For(x) => {
                let src = self.eval(&x.source, f)?;
                self.line = n.line;
                let w = self.over(&src)?;
                loop {
                    self.line = n.line;
                    let Some(v) = self.step(&w)? else { return self.all(&x.other, f) };
                    self.store(&x.target, f, v)?;
                    match self.all(&x.body, f)? { Flow::Break => break, Flow::Return => return Ok(Flow::Return), _ => {} }
                }
            }
            Kind::Del(list) => for x in list {
                match &x.kind {
                    Kind::Name(a) => { self.read(a, f)?; Self::write(a, f, None) }
                    Kind::Index(p) => { let (o, k) = (self.eval(&p.0, f)?, self.eval(&p.1, f)?); self.drop_item(&o, &k)? }
                    Kind::Attr(o, name) => { let o = self.eval(o, f)?; let old = if let Value::Instance(i) = &o { i.has.borrow_mut().shift_remove(name) } else { None }; if old.is_none() { return Err(self.fail("AttributeError", format!("у {} нет «{name}»", o.kind()))) } }
                    _ => {}
                }
            },
            Kind::Raise(v) => { let v = match v { Some(v) => Some(self.eval(v, f)?), None => None }; self.line = n.line; return Err(self.raise(v)) }
            Kind::Assert(t, why) => { let v = self.eval(t, f)?; if !self.truth(&v)? { let why = match why { Some(w) => { let w = self.eval(w, f)?; self.show(&w, false)? } None => "проверка assert не прошла".into() }; return Err(self.fail("AssertionError", why)) } }
            Kind::Try(t) => return self.attempt(t, f),
            _ => { self.eval(n, f)?; }
        }
        Ok(Flow::Next)
    }
    fn bump(&mut self, op: Op, a: Value, v: &Node, f: &mut Frame, line: u32) -> R {
        let b = self.eval(v, f)?;
        self.line = line;
        if let (Op::Add, Value::List(l)) = (op, &a) { self.extend(l, &b)?; return Ok(a) }
        self.math(op, &a, &b)
    }

    /// Ловит только ошибки самой программы. Пределы проходят насквозь.
    fn attempt(&mut self, t: &parser::Try, f: &mut Frame) -> R<Flow> {
        let (deep, depth) = (self.deep, self.calls.len());
        let mut r = self.all(&t.body, f);
        if let Err(hit) = &r && !hit.kind.is_empty() {
            self.deep = deep;
            self.calls.truncate(depth);
            let hit = hit.clone();
            r = self.handle(t, hit, f);
        } else if matches!(r, Ok(Flow::Next)) { r = self.all(&t.other, f) }
        if t.last.is_empty() || matches!(&r, Err(e) if e.kind.is_empty()) { return r }
        self.deep = deep;
        let result = std::mem::take(&mut f.result);
        let last = self.all(&t.last, f)?;
        if last != Flow::Next { return Ok(last) }
        f.result = result;
        r
    }
    fn handle(&mut self, t: &parser::Try, hit: Box<Fail>, f: &mut Frame) -> R<Flow> {
        let x = self.thrown(&hit)?;
        for (what, name, body) in &t.on {
            if let Some(w) = what {
                let w = self.eval(w, f)?;
                let is = |c: &Value| matches!(c, Value::Class(c) if x.class.is(c));
                let yes = match &w { Value::Class(_) => is(&w), Value::Tuple(t) => t.items.iter().any(is), _ => return Err(self.fail("TypeError", format!("except ждёт класс ошибки, а здесь {}", w.kind()))) };
                if !yes { continue }
            }
            if let Some(n) = name { self.store(n, f, Value::Instance(x.clone()))? }
            let before = self.now.replace(hit);
            let r = self.all(body, f);
            self.now = before;
            return r;
        }
        Err(hit)
    }

    fn store(&mut self, n: &Node, f: &mut Frame, v: Value) -> R<()> {
        match &n.kind {
            Kind::Name(x) => { Self::write(x, f, Some(v)); Ok(()) }
            Kind::Attr(o, name) => { let o = self.eval(o, f)?; self.line = n.line; self.set_attr(&o, name, v) }
            Kind::Index(p) => { let (o, k) = (self.eval(&p.0, f)?, self.eval(&p.1, f)?); self.line = n.line; self.set_item(&o, &k, v) }
            Kind::List(_, to) => {
                self.line = n.line;
                let mut all = self.spread(&v)?;
                let star = to.iter().position(|x| matches!(x.kind, Kind::Star(_)));
                if if star.is_some() { all.len() + 1 < to.len() } else { all.len() != to.len() } { return Err(self.fail("ValueError", format!("слева {} имён, а значений {}", to.len(), all.len()))) }
                if let Some(s) = star { let many: Vec<Value> = all.splice(s..s + all.len() + 1 - to.len(), [Value::None]).collect(); all[s] = self.list(many)? }
                for (t, v) in to.iter().zip(all) { let t = if let Kind::Star(a) = &t.kind { a } else { t }; self.store(t, f, v)? }
                Ok(())
            }
            _ => Err(self.fail("SyntaxError", "сюда нельзя записать значение")),
        }
    }

    // --- Выражения ---

    fn many(&mut self, list: &[Node], f: &mut Frame, first: Option<Value>) -> R<Vec<Value>> {
        let mut all = Vec::with_capacity(list.len() + first.is_some() as usize);
        all.extend(first);
        for n in list { if let Kind::Star(a) = &n.kind { let v = self.eval(a, f)?; all.extend(self.spread(&v)?) } else { all.push(self.eval(n, f)?) } }
        Ok(all)
    }

    fn eval(&mut self, n: &Node, f: &mut Frame) -> R {
        match &n.kind {
            Kind::Const(v) => return Ok(v.clone()),
            Kind::Name(x) => return self.read(x, f),
            _ => {}
        }
        self.burn(1)?;
        match &n.kind {
            Kind::Binary(op, p) => { let (a, b) = (self.eval(&p.0, f)?, self.eval(&p.1, f)?); self.line = n.line; self.math(*op, &a, &b) }
            Kind::Attr(o, name) => { let v = self.eval(o, f)?; self.line = n.line; self.attr(&v, name, Some(o)) }
            Kind::Call(of, list, named) => self.eval_call(n, of, list, named, f),
            Kind::Index(p) => { let (o, k) = (self.eval(&p.0, f)?, self.eval(&p.1, f)?); self.line = n.line; self.item(&o, &k) }
            Kind::Compare(a, next) => {
                let mut a = self.eval(a, f)?;
                for (op, b) in next {
                    let b = self.eval(b, f)?;
                    self.line = n.line;
                    let yes = match op { Cmp::Same => self.same(&a, &b)?, Cmp::Other => !self.same(&a, &b)?, Cmp::Is => a.is(&b), Cmp::IsNot => !a.is(&b), Cmp::In => self.within(&b, &a)?, Cmp::NotIn => !self.within(&b, &a)?, Cmp::Less => self.less(&a, &b, false)?, Cmp::More => self.less(&b, &a, false)?, Cmp::LessSame => self.less(&a, &b, true)?, Cmp::MoreSame => self.less(&b, &a, true)? };
                    if !yes { return Ok(Value::Bool(false)) }
                    a = b;
                }
                Ok(Value::Bool(true))
            }
            Kind::Logic(and, p) => { let a = self.eval(&p.0, f)?; if self.truth(&a)? == *and { self.eval(&p.1, f) } else { Ok(a) } }
            Kind::Unary(op, a) => {
                let a = self.eval(a, f)?;
                self.line = n.line;
                match (op, &a) {
                    ('n', _) => Ok(Value::Bool(!self.truth(&a)?)),
                    ('-', Value::Float(x)) => Ok(Value::Float(-x)),
                    ('-', Value::Vec(v)) => Ok([-v[0], -v[1], -v[2]].into()),
                    ('+', Value::Float(_) | Value::Vec(_)) => Ok(a),
                    (_, Value::Int(_) | Value::Bool(_)) => { let x = a.int().unwrap(); match op { '~' => Ok(Value::Int(!x)), '+' => Ok(Value::Int(x)), _ => x.checked_neg().map(Value::Int).ok_or_else(|| self.big()) } }
                    _ => Err(self.fail("TypeError", format!("знак «{op}» к {} не подходит", a.kind()))),
                }
            }
            Kind::Choose(p) => { let t = self.eval(&p[0], f)?; if self.truth(&t)? { self.eval(&p[1], f) } else { self.eval(&p[2], f) } }
            Kind::Keep(p) => { let v = self.eval(&p.1, f)?; self.store(&p.0, f, v.clone())?; Ok(v) }
            Kind::List(k, l) => {
                let a = self.many(l, f, None)?;
                self.line = n.line;
                match k { 't' => self.tuple(a), 'l' => self.list(a), _ => { let s = Set::default(); for x in a { self.add(&s, x)? } Ok(Value::Set(Rc::new(s))) } }
            }
            Kind::Dict(l) => { let d = Dict::default(); self.charge(80)?; for (k, v) in l { let (k, v) = (self.eval(k, f)?, self.eval(v, f)?); self.line = n.line; self.put(&d, k, v)? } Ok(Value::Dict(Rc::new(d))) }
            Kind::Slice(p) => {
                let o = self.eval(&p.0, f)?;
                let mut s: [Value; 3] = Default::default();
                for (s, n) in s.iter_mut().zip(&p.1) { if let Some(n) = n { *s = self.eval(n, f)? } }
                self.line = n.line;
                self.slice(&o, &s[0], &s[1], &s[2])
            }
            Kind::Each(e) => {
                let made = match e.kind { 's' => Value::Set(Rc::default()), 'd' => Value::Dict(Rc::default()), _ => self.list(vec![])? };
                self.each(e, 0, &made, f, n.line)?;
                self.line = n.line;
                if e.kind == 'g' { Ok(Value::Iter(self.over(&made)?)) } else { Ok(made) }
            }
            Kind::Hole(a, repr, spec) => {
                let v = self.eval(a, f)?;
                self.line = n.line;
                let mut how = String::new();
                for s in spec { let s = self.eval(s, f)?; how += s.str().unwrap_or("") }
                let s = if *repr { let s = self.show(&v, true)?; self.format(&s.into(), &how)? } else { self.format(&v, &how)? };
                self.text(s)
            }
            Kind::Text(parts) => { let mut b = String::new(); for p in parts { let v = self.eval(p, f)?; b += v.str().unwrap_or("") } self.text(b) }
            Kind::Func(code) => {
                self.charge(80 + code.defaults.len() * 24)?;
                let defaults = self.many(&code.defaults, f, None)?;
                let up = code.ups.borrow().iter().map(|u| Self::slot(u, f, true)).collect();
                Ok(Value::Func(Rc::new(Closure { code: code.clone(), up, defaults, home: RefCell::new(Weak::new()) })))
            }
            Kind::Class(name, parent, of) => {
                let base = match parent { Some(p) => match self.eval(p, f)? { Value::Class(c) => Some(c), Value::Native(x) if x.name == "object" => None, v => return Err(self.fail("TypeError", format!("родителем класса может быть только класс, а здесь {}", v.kind()))) }, None => None };
                if base.as_ref().is_some_and(|b| b.deep.get() >= 20) { return Err(self.bad("слишком длинная цепочка классов")) }
                self.charge(300 + of.len() * 72)?;
                let c = Class::born(name, base, false, (f.of.code.file.clone(), n.line));
                for (k, v) in of {
                    let x = self.eval(v, f)?;
                    if let (Kind::Func(_), Value::Func(m)) = (&v.kind, &x) { *m.home.borrow_mut() = Rc::downgrade(&c) }
                    c.of.borrow_mut().insert(k.clone(), x);
                }
                Ok(Value::Class(c))
            }
            Kind::Super(me) => { let home = f.of.home.borrow().upgrade(); let me = self.eval(me, f)?; self.line = n.line; match home { Some(c) => Ok(Value::Super(Rc::new((c.base.borrow().clone(), me)))), None => Err(self.fail("RuntimeError", "super() работает только в методе класса")) } }
            Kind::Import(m, x) => {
                let file = f.of.code.file.clone();
                let of = Value::Module(self.import(m, &file)?);
                match x { None => Ok(of), Some(x) => self.attr(&of, x, None).map_err(|mut e| { if &*e.kind == "AttributeError" { e.kind = "ImportError".into() } e }) }
            }
            Kind::Star(_) => Err(self.fail("SyntaxError", "звёздочка здесь не нужна")),
            _ => { self.act(n, f)?; Ok(Value::None) }
        }
    }

    fn eval_call(&mut self, n: &Node, of: &Node, list: &[Node], named: &[(Rc<str>, Node)], f: &mut Frame) -> R {
        // Метод зовём сразу, не создавая промежуточной функции.
        let (mut me, mut host) = (None, None);
        let fun = if let Kind::Attr(o, name) = &of.kind {
            let x = self.eval(o, f)?;
            self.line = n.line;
            if let Some(m) = self.own_method(&x, name) { me = Some(x); Value::Native(m) }
            else if let Value::Handle(h) = x { host = Some((h, name)); Value::None }
            else if let Value::Instance(i) = &x {
                let own = i.has.borrow().get(name).cloned();
                match own { Some(v) => v, None => match i.class.find(name) { Some(v) => { if matches!(v, Value::Func(_) | Value::Native(_)) { me = Some(x.clone()) } v } None => match Self::entity(i) { Some(h) => { host = Some((h, name)); Value::None } None => self.attr(&x, name, Some(o))? } } }
            }
            else { self.attr(&x, name, Some(o))? }
        } else { self.eval(of, f)? };
        let list = self.many(list, f, me)?;
        let mut a = Args { list, named: Vec::with_capacity(named.len()) };
        for (k, v) in named { a.named.push((k.clone(), self.eval(v, f)?)) }
        self.line = n.line;
        match host { Some((h, name)) => self.host.clone().call(self, h, name, &a), None => self.invoke(&fun, a, Some(of)) }
    }

    fn each(&mut self, e: &parser::Each, i: usize, to: &Value, f: &mut Frame, line: u32) -> R<()> {
        self.burn(1)?;
        let Some((target, v)) = e.parts.get(i) else {
            let a = self.eval(&e.a, f)?;
            return match to { Value::List(l) => self.push(l, a), Value::Set(s) => self.add(s, a), Value::Dict(d) => { let b = self.eval(e.b.as_ref().unwrap(), f)?; self.put(d, a, b) } _ => Ok(()) };
        };
        let v = self.eval(v, f)?;
        let Some(t) = target else { return if self.truth(&v)? { self.each(e, i + 1, to, f, line) } else { Ok(()) } };
        self.line = line;
        let w = self.over(&v)?;
        while let Some(x) = self.step(&w)? { self.store(t, f, x)?; self.each(e, i + 1, to, f, line)? }
        Ok(())
    }

    // --- Данные ---

    /// Данные движка становятся значениями. vecs: списки из трёх чисел это место или скорость, им нужна арифметика.
    pub fn from_json(&mut self, v: &serde_json::Value, vecs: bool) -> R {
        use serde_json::Value as J;
        self.burn(1)?;
        Ok(match v {
            J::Null => Value::None,
            J::Bool(b) => Value::Bool(*b),
            J::Number(n) => n.as_i64().map_or_else(|| Value::Float(n.as_f64().unwrap_or(0.0)), Value::Int),
            J::String(s) => self.text(s.as_str())?,
            J::Array(a) if vecs && a.len() == 3 && a.iter().all(J::is_number) => [0, 1, 2].map(|i| a[i].as_f64().unwrap_or(0.0)).into(),
            J::Array(a) => { let mut l = Vec::with_capacity(a.len()); for x in a { l.push(self.from_json(x, vecs)?) } self.list(l)? }
            J::Object(m) => { let d = Dict { map: RefCell::default(), record: true }; for (k, x) in m { let (k, x) = (self.text(k.as_str())?, self.from_json(x, vecs)?); self.put(&d, k, x)? } Value::Dict(Rc::new(d)) }
        })
    }
}

/// Значение как данные. Функции и свои объекты данными не бывают.
pub fn to_json(v: &Value) -> Result<serde_json::Value, String> { json(v, 0) }
fn json(v: &Value, deep: u32) -> Result<serde_json::Value, String> {
    use serde_json::{Value as J, json as j};
    if deep > 40 { return Err("слишком глубокая вложенность".into()) }
    Ok(match v {
        Value::None => J::Null,
        Value::Bool(b) => j!(b),
        Value::Int(n) => j!(n),
        Value::Float(n) => if n.is_finite() { j!(n) } else { return Err("число бесконечно".into()) },
        Value::Str(s) => j!(&**s),
        Value::Vec(v) => j!(**v),
        Value::List(l) => J::Array(l.borrow().iter().map(|x| json(x, deep + 1)).collect::<Result<_, _>>()?),
        Value::Tuple(l) => J::Array(l.items.iter().map(|x| json(x, deep + 1)).collect::<Result<_, _>>()?),
        Value::Set(l) => J::Array(l.borrow().iter().map(|x| json(x, deep + 1)).collect::<Result<_, _>>()?),
        Value::Range(r) => J::Array((0..range_len(r).min(1_000_000)).map(|i| j!(r[0] + i as i64 * r[2])).collect()),
        Value::Dict(d) => J::Object(d.map.borrow().iter().map(|(k, x)| Ok((match k { Value::Str(s) => s.to_string(), Value::Int(n) => n.to_string(), k => return Err(format!("ключ должен быть строкой, а здесь {}", k.kind())) }, json(x, deep + 1)?))).collect::<Result<_, String>>()?),
        Value::Handle(h) => j!(*h as i64),
        v => return Err(format!("{} нельзя передать движку", v.kind())),
    })
}
/// Настройки класса: его значения, которые не функции. Их видит инспектор.
pub fn fields(c: &Rc<Class>) -> Vec<(String, serde_json::Value)> {
    let up = c.line();
    let mut out: Vec<(String, serde_json::Value)> = vec![];
    for c in up.iter().rev().filter(|c| !c.own) { for (k, v) in c.of.borrow().iter() { if !k.starts_with('_') && let Ok(j) = to_json(v) { match out.iter_mut().find(|x| x.0 == **k) { Some(x) => x.1 = j, None => out.push((k.to_string(), j)) } } } }
    out
}
