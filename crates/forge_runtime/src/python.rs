//! Скрипты на Python (`forge_python`) и графы, которые в него превращаются.
//!
//! Сценарий: класс-наследник Script. Свои поля хранит сам, а чего у него нет, ищет у своей сущности:
//! `self.pos += self.forward * dt` двигает именно её.
use crate::host::{self, Calls};
use crate::script::{Backend, Backends};
#[cfg(not(target_arch = "wasm32"))]
use crate::script::Debug;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use forge_core::Field;
use forge_python::{Args, Class, Host, Module, R, Value as V, Vm, fields, to_json};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;

pub fn plugin(app: &mut App) {
    let root = app.world().resource::<crate::Game>().root.clone();
    app.world_mut().non_send_mut::<Backends>().0.push(Box::new(Machine::new(&root)));
}
pub fn clock() -> f64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_secs_f64()
}

/// Файл скрипта; граф сразу превращается в код.
pub fn read(root: &Path, file: &str) -> Result<String, String> {
    let text = forge_core::disk::read(root, file)?;
    if file.ends_with(".graph.json") { crate::visual_graph::to_python(&forge_core::Doc::parse(text).map_err(|e| e.to_string())?.to_value()) } else { Ok(text) }
}
/// «import помощник» из файла a/b.py ищет a/помощник.py.
pub fn beside(root: &Path, from: &str, name: &str) -> Option<Result<(String, String), String>> {
    let file = format!("{}{name}.py", from.rsplit_once('/').map_or(String::new(), |d| format!("{}/", d.0)));
    root.join(&file).exists().then(|| forge_core::disk::read(root, &file).map(|t| (file, t)))
}

const WRITE: [&str; 5] = ["pos", "rot", "scale", "vel", "parent"];
const READ: [&str; 6] = ["name", "forward", "world_pos", "children", "alive", "grounded"];

struct Bridge {
    root: PathBuf,
    /// Помощники, которых подключали через import: их правка тоже обновляет скрипты.
    near: RefCell<HashSet<String>>,
}
fn wrap(vm: &mut Vm, name: &str, r: Value) -> R {
    // Номер сущности приходит скрипту самой сущностью.
    match (name, &r) {
        ("find" | "spawn" | "parent", Value::Number(n)) => Ok(V::Handle(n.as_i64().unwrap_or(0) as u64)),
        ("tagged" | "children", Value::Array(a)) => vm.list(a.iter().map(|n| V::Handle(n.as_i64().unwrap_or(0) as u64)).collect()),
        _ => back(vm, &r),
    }
}
fn back(vm: &mut Vm, v: &Value) -> R {
    let r = vm.from_json(v, true)?;
    if let (V::Dict(d), Some(n)) = (&r, v.get("entity").and_then(Value::as_i64)) { vm.put(d, "entity".into(), V::Handle(n as u64))? }
    Ok(r)
}
/// Именованные значения собираются в последнее: `set("ui", text="привет")` это `set("ui", {"text": "привет"})`.
fn send(vm: &mut Vm, me: Option<u64>, name: &str, a: &Args) -> R {
    let mut list = Vec::with_capacity(a.list.len() + 2);
    if let Some(id) = me { list.push(json!(id as i64)) }
    for v in &a.list { list.push(to_json(v).map_err(|e| vm.fail("TypeError", format!("{name}: {e}")))?) }
    if !a.named.is_empty() {
        let mut m = serde_json::Map::new();
        for (k, v) in &a.named { m.insert(k.to_string(), to_json(v).map_err(|e| vm.fail("TypeError", format!("{name}: {e}")))?); }
        list.push(Value::Object(m));
    }
    let r = host::borrow(|w, own| host::call(w, name, &list, own)).and_then(|r| r).map_err(|e| vm.fail("RuntimeError", format!("{name}: {e}")))?;
    wrap(vm, name, r)
}
fn known(name: &str) -> bool { host::borrow(|w, _| w.resource::<Calls>().has(name)).unwrap_or(false) }

impl Host for Bridge {
    fn print(&self, t: &str) { crate::log::push("info", "скрипт", t) }
    fn get(&self, vm: &mut Vm, id: u64, name: &str) -> R<Option<V>> {
        if name == "id" { return Ok(Some(V::Int(id as i64))) }
        // Самое частое поле идёт коротким путём, без перевода в JSON.
        if name == "pos" {
            let p = host::borrow(|w, _| w.get::<Transform>(Entity::try_from_bits(id)?).map(|t| t.translation)).ok().flatten();
            return match p { Some(p) => Ok(Some([p.x as f64, p.y as f64, p.z as f64].into())), None => Err(vm.fail("RuntimeError", "такой сущности уже нет")) };
        }
        if WRITE.contains(&name) || READ.contains(&name) { return send(vm, Some(id), name, &Args::default()).map(Some) }
        if known(name) { Ok(None) } else { Err(vm.fail("AttributeError", format!("«{name}» нет ни у скрипта, ни у сущности"))) }
    }
    fn set(&self, vm: &mut Vm, id: u64, name: &str, v: &V) -> R<()> {
        if let ("pos", V::Vec(p)) = (name, v) {
            let p = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
            let _ = host::borrow(|w, _| if p.is_finite() && let Some(mut t) = Entity::try_from_bits(id).and_then(|e| w.get_mut::<Transform>(e)) { t.translation = p });
            return Ok(());
        }
        if !WRITE.contains(&name) { return Err(vm.fail("AttributeError", format!("у сущности нельзя записать «{name}»: своё храни в self"))) }
        let v = if name == "parent" && v.is_none() { V::Bool(false) } else { v.clone() };
        send(vm, Some(id), name, &Args::of(vec![v])).map(|_| ())
    }
    fn call(&self, vm: &mut Vm, id: u64, name: &str, a: &Args) -> R { send(vm, Some(id), name, a) }
    fn field(&self, name: &str) -> bool { WRITE.contains(&name) }
    fn open(&self, vm: &mut Vm, _: &str, name: &str) -> R {
        if !known(name) { return Err(vm.fail("AttributeError", format!("в модуле forge нет «{name}», весь список в справочнике"))) }
        let n = name.to_string();
        Ok(Vm::host_fn(name, move |vm, a| send(vm, None, &n, a)))
    }
    fn file(&self, from: &str, name: &str) -> Option<Result<(String, String), String>> {
        let r = beside(&self.root, from, name);
        if let Some(Ok((f, _))) = &r { self.near.borrow_mut().insert(f.clone()); }
        r
    }
    fn show(&self, id: u64) -> String {
        let name = host::borrow(|w, _| w.get::<Name>(Entity::try_from_bits(id)?).map(|n| n.to_string())).ok().flatten();
        name.map_or("сущность".into(), |n| format!("сущность «{n}»"))
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct Stopped { program: forge_python::debug::Paused, id: u64, at: forge_python::Stop }

pub struct Machine {
    /// Нет её, когда скрипт замер на точке остановки: машина тогда внутри него.
    vm: Option<Box<Vm>>,
    host: Rc<Bridge>,
    base: Rc<Class>,
    classes: HashMap<String, Rc<Class>>,
    live: HashMap<u64, (String, V, Entity)>,
    count: u64,
    #[cfg(not(target_arch = "wasm32"))]
    stopped: Option<Stopped>,
}

impl Machine {
    pub fn new(root: &Path) -> Machine {
        let host = Rc::new(Bridge { root: root.into(), near: RefCell::default() });
        let mut vm = Box::new(Vm::new(host.clone(), clock));
        let base = Class::new("Script", None, true);
        vm.given.insert("Script".into(), V::Class(base.clone()));
        vm.given.insert("entity".into(), Vm::host_fn("entity", |vm, a| match a.at(0) {
            V::Int(n) => Ok(V::Handle(n as u64)),
            v @ (V::Handle(_) | V::None) => Ok(v),
            V::Str(_) => send(vm, None, "find", a),
            v => Err(vm.fail("TypeError", format!("entity: нужен номер или имя, а здесь {}", v.kind()))),
        }));
        let forge = vm.module("forge");
        vm.given.insert("forge".into(), forge);
        Machine { vm: Some(vm), host, base, classes: HashMap::new(), live: HashMap::new(), count: 0, #[cfg(not(target_arch = "wasm32"))] stopped: None }
    }

    /// Сценарий файла: последний класс, который в нём написан и наследует Script.
    fn pick(&self, m: &Module, file: &str) -> Result<Rc<Class>, String> {
        let of = m.of.borrow();
        of.values().filter_map(|s| if let Some(V::Class(c)) = &*s.0.borrow() { Some(c.clone()) } else { None })
            .filter(|c| c.is(&self.base) && &*c.at.0 == file).max_by_key(|c| c.at.1)
            .ok_or_else(|| "в файле нет сценария, нужен класс-наследник: class Name(Script):".into())
    }
    fn class(&mut self, w: &mut World, file: &str, fresh: bool) -> Result<Rc<Class>, String> {
        if !fresh && let Some(c) = self.classes.get(file) { return Ok(c.clone()) }
        let code = read(&self.host.root, file)?;
        let vm = self.vm.as_mut().ok_or("скрипт стоит на точке остановки")?;
        let m = host::lend(w, None, || vm.load(file, &code)).map_err(|e| e.to_string())?;
        let new = self.pick(&m, file)?;
        // Старый класс остаётся: на него смотрят живые экземпляры, меняем его содержимое.
        let class = match self.classes.get(file) {
            Some(old) if !Rc::ptr_eq(old, &new) => {
                let of = std::mem::take(&mut *new.of.borrow_mut());
                for v in of.values() { if let V::Func(f) = v { *f.home.borrow_mut() = Rc::downgrade(old) } }
                let gone = std::mem::replace(&mut *old.of.borrow_mut(), of);
                drop(gone);
                *old.base.borrow_mut() = new.base.borrow().clone();
                for s in m.of.borrow().values() { let mut s = s.0.borrow_mut(); if matches!(&*s, Some(V::Class(c)) if Rc::ptr_eq(c, &new)) { *s = Some(V::Class(old.clone())) } }
                old.clone()
            }
            _ => new,
        };
        self.classes.insert(file.into(), class.clone());
        Ok(class)
    }
    fn put(vm: &mut Vm, me: &V, class: &Rc<Class>, k: &str, v: &Value) -> R<()> {
        // Список чисел остаётся списком, если так задумано в коде: [1, 2, 3] бывает и не местом.
        let plain = matches!(class.find(k), Some(V::List(l)) if !l.borrow().iter().any(|x| matches!(x, V::Vec(_) | V::List(_))));
        let v = vm.from_json(v, !plain)?;
        // Прямо в экземпляр: настройка с именем pos не должна двигать сущность.
        if let V::Instance(i) = me { let old = i.has.borrow_mut().insert(k.into(), v); drop(old) }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn wake(&mut self) { if let Some(s) = self.stopped.take() { self.vm = Some(s.program.abort()) } }
    #[cfg(target_arch = "wasm32")]
    fn wake(&mut self) {}
    #[cfg(not(target_arch = "wasm32"))]
    fn after(&mut self, w: &mut World, id: u64, r: forge_python::debug::Ran) -> Result<Value, String> {
        use forge_python::debug::Ran;
        match r {
            Ran::Done(vm, r) => { self.vm = Some(vm); answer(r) }
            // Замерли на строке: игра встаёт на паузу, человек смотрит переменные.
            Ran::Stopped(program, at) => { self.stopped = Some(Stopped { program, id, at }); w.resource_mut::<crate::Mode>().paused = true; Ok(Value::Null) }
        }
    }
}
fn answer(r: R) -> Result<Value, String> { r.map(|v| to_json(&v).unwrap_or_default()).map_err(|e| e.to_string()) }

impl Backend for Machine {
    fn ext(&self) -> &'static [&'static str] { &["py", "graph.json"] }
    fn busy(&self) -> bool { self.vm.is_none() }
    fn create(&mut self, w: &mut World, file: &str, e: Entity, params: &Value) -> Result<u64, String> {
        let class = self.class(w, file, false)?;
        let vm = self.vm.as_mut().ok_or("скрипт стоит на точке остановки")?;
        let me = host::lend(w, Some(e), || vm.enter(|vm| {
            let me = V::Instance(Rc::new(forge_python::Instance { class: class.clone(), has: RefCell::default() }));
            let V::Instance(i) = &me else { unreachable!() };
            i.has.borrow_mut().insert("entity".into(), V::Handle(e.to_bits()));
            // Списки и словари из класса копируются: иначе они были бы общими для всех экземпляров.
            for c in class.line().iter().rev() {
                let of: Vec<_> = c.of.borrow().iter().filter(|(_, v)| matches!(v, V::List(_) | V::Dict(_) | V::Set(_))).map(|(k, v)| (k.clone(), v.clone())).collect();
                for (k, v) in of { let f = vm.attr(&v, "copy", None)?; let v = vm.call(&f, Args::default())?; i.has.borrow_mut().insert(k, v); }
            }
            for (k, v) in params.as_object().into_iter().flatten() { Self::put(vm, &me, &class, k, v)? }
            if let Some(f) = class.find("__init__") { vm.call(&f, Args::of(vec![me.clone()]))?; }
            Ok(me)
        })).map_err(|e| e.to_string())?;
        self.count += 1;
        self.live.insert(self.count, (file.into(), me, e));
        Ok(self.count)
    }
    fn call(&mut self, w: &mut World, id: u64, e: Entity, name: &str, arg: &Value) -> Result<Value, String> {
        let Some(mut vm) = self.vm.take() else { return Ok(Value::Null) };
        let Some((_, me @ V::Instance(i), _)) = self.live.get(&id) else { self.vm = Some(vm); return Ok(Value::Null) };
        if name == "params" {
            let r = vm.enter(|vm| arg.as_object().into_iter().flatten().try_for_each(|(k, v)| Self::put(vm, me, &i.class, k, v)));
            self.vm = Some(vm);
            return r.map(|_| Value::Null).map_err(|e| e.to_string());
        }
        // Функцию можно и не писать, и не принимать в ней то, что не нужно: «def update(self)» тоже верно.
        let Some(f @ V::Func(c)) = &i.class.find(name) else { self.vm = Some(vm); return Ok(Value::Null) };
        let mut list = vec![me.clone()];
        if c.code.args.len() > 1 {
            let arg = match (name, arg) { ("touch" | "untouch", Value::Number(n)) => Ok(V::Handle(n.as_i64().unwrap_or(0) as u64)), _ => vm.enter(|vm| back(vm, arg)) };
            match arg { Ok(v) => list.push(v), Err(e) => { self.vm = Some(vm); return Err(e.to_string()) } }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if vm.next || vm.points.values().any(|p| !p.is_empty()) {
            let f = f.clone();
            let r = host::lend(w, Some(e), || forge_python::debug::run(vm, move |vm| vm.call(&f, Args::of(list))));
            return self.after(w, id, r);
        }
        let r = host::lend(w, Some(e), || vm.call(f, Args::of(list)));
        self.vm = Some(vm);
        answer(r)
    }
    fn free(&mut self, id: u64) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.stopped.as_ref().is_some_and(|s| s.id == id) { self.wake() }
        // Круговые ссылки сами не освободятся, поэтому поля экземпляра убираем явно.
        if let Some((_, V::Instance(i), _)) = self.live.remove(&id) { let has = std::mem::take(&mut *i.has.borrow_mut()); drop(has) }
    }
    fn helpers(&self) -> Vec<String> { self.host.near.borrow().iter().cloned().collect() }
    fn reload(&mut self, w: &mut World, file: &str) -> Result<(), String> {
        self.wake();
        let near = self.helpers();
        if !near.iter().any(|f| f == file) { return self.class(w, file, true).map(|_| ()) }
        // Изменился помощник: заново читаем все скрипты, которые могли его взять.
        if let Some(vm) = &mut self.vm { for f in &near { vm.forget(f) } }
        let mut r = Ok(());
        for f in self.classes.keys().cloned().collect::<Vec<_>>() { if let Err(e) = self.class(w, &f, true) { r = Err(e) } }
        r
    }
    fn params(&mut self, root: &Path, file: &str) -> Vec<Field> {
        let Ok(code) = read(root, file) else { return vec![] };
        let mut m = Machine::new(root);
        let vm = m.vm.as_mut().unwrap();
        vm.limits.time = 0.2;
        let Ok(made) = vm.load(file, &code) else { return vec![] };
        let Ok(c) = m.pick(&made, file) else { return vec![] };
        fields(&c).into_iter().map(|(k, v)| Field { default: Some(v.clone()), ..Field::infer(&k, &v) }).collect()
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn debug(&mut self, w: &mut World, d: &Debug) -> Option<Value> {
        use forge_python::Go;
        match d {
            Debug::Points(p) => {
                let p: HashMap<String, HashSet<u32>> = p.iter().map(|(k, v)| (k.clone(), v.iter().copied().collect())).collect();
                // Замершая программа узнает о новых точках, когда вернёт машину.
                match &mut self.vm { Some(vm) => vm.points = p, None => if let Some(s) = &self.stopped { *s.program.points().borrow_mut() = Some(p) } }
                None
            }
            Debug::Where => { let s = &self.stopped.as_ref()?.at; Some(json!({ "file": &*s.file, "line": s.line, "vars": s.vars.iter().cloned().collect::<serde_json::Map<_, _>>(), "stack": s.stack })) }
            Debug::Resume | Debug::Next => {
                let s = self.stopped.take()?;
                let step = matches!(d, Debug::Next);
                let e = self.live.get(&s.id).map(|x| x.2)?;
                let r = host::lend(w, Some(e), || s.program.go(if step { Go::Next } else { Go::On }));
                if let Err(x) = self.after(w, s.id, r) { crate::log::push("error", "python", x) }
                if self.stopped.is_none() { w.resource_mut::<crate::Mode>().paused = step }
                Some(Value::Null)
            }
        }
    }
}
