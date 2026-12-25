//! Lua 5.4. Скрипты заперты: нет файлов, сети и чужих программ, бесконечный цикл обрывается.
//! Отладчик настоящий: функция замирает на строке и продолжается с неё же.
use crate::host;
use crate::registry::to_vec3;
use crate::script::{Backend, Backends, Debug};
use bevy::prelude::*;
use forge_core::Field;
use mlua::{Function, HookTriggers, Lua, LuaOptions, LuaSerdeExt, MultiValue, StdLib, Table, Thread, Value as L, VmState};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use bevy::platform::time::Instant;
use std::time::Duration;

const PRELUDE: &str = include_str!("prelude.lua");
/// Дольше скрипту работать за один вызов нельзя: игра бы замерла.
const LIMIT: Duration = Duration::from_millis(1500);

pub fn plugin(app: &mut App) {
    match Machine::new() {
        Ok(m) => app.world_mut().non_send_mut::<Backends>().0.push(Box::new(m)),
        Err(e) => crate::log::push("error", "lua", e.to_string()),
    }
}

#[derive(Default)]
struct Breaks {
    points: Mutex<HashMap<String, HashSet<u32>>>,
    any: AtomicBool,
    next: AtomicBool,
}

pub struct Machine {
    lua: Lua,
    classes: HashMap<String, Table>,
    live: HashMap<u64, (String, Table)>,
    count: u64,
    debug: Table,
    breaks: Arc<Breaks>,
    start: Instant,
    until: Arc<AtomicU64>,
    /// Функция, замершая на точке останова: сценарий, файл, строка.
    stopped: Option<(Thread, u64, String, u32)>,
}

fn text(e: mlua::Error) -> String {
    // Стек C-функций человеку не нужен.
    e.to_string().lines().filter(|l| !l.contains("[C]") && !l.trim().is_empty()).take(6).collect::<Vec<_>>().join("\n")
}

impl Machine {
    pub fn new() -> mlua::Result<Machine> {
        // Debug-библиотека скрипту не видна: ею пользуется только отладчик.
        // SAFETY: библиотека debug забирается ниже, до первого скрипта, и в его среду не попадает.
        let lua = unsafe { Lua::unsafe_new_with(StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::COROUTINE | StdLib::UTF8 | StdLib::DEBUG, LuaOptions::default()) };
        let debug = {
            let inner = lua.create_table()?;
            let g = lua.globals();
            if let Ok(d) = g.get::<Table>("debug") {
                for k in ["getlocal", "getinfo", "traceback"] { inner.set(k, d.get::<L>(k)?)? }
            }
            g.set("debug", L::Nil)?;
            for k in ["dofile", "loadfile", "load", "collectgarbage", "require"] { g.set(k, L::Nil)? }
            inner
        };
        // string.dump отдаёт байт-код, а string.rep может съесть память.
        let s: Table = lua.globals().get("string")?;
        s.set("dump", L::Nil)?;
        lua.set_memory_limit(512 << 20)?;
        let api = lua.create_table()?;
        api.set("call", lua.create_function(|lua, (name, args): (String, MultiValue)| {
            let list = args.into_iter().map(|a| lua.from_value(a).map(|mut v: Value| { v.sort_all_objects(); v })).collect::<mlua::Result<Vec<Value>>>()?;
            let r = host::borrow(|w, me| host::call(w, &name, &list, me)).and_then(|r| r).map_err(|e| mlua::Error::runtime(format!("{name}: {e}")))?;
            back(lua, &r)
        })?)?;
        // Самые частые вызовы идут коротким путём, без перевода в JSON.
        api.set("pos", lua.create_function(|_, id: i64| host::borrow(|w, _| { let t = w.get::<Transform>(Entity::try_from_bits(id as u64)?)?.translation; Some((t.x, t.y, t.z)) }).map_err(mlua::Error::runtime)?.ok_or_else(|| mlua::Error::runtime("такой сущности уже нет")))?)?;
        api.set("set_pos", lua.create_function(|_, (id, x, y, z): (i64, f32, f32, f32)| {
            host::borrow(|w, _| if let Some(mut t) = Entity::try_from_bits(id as u64).and_then(|e| w.get_mut::<Transform>(e)) && (x + y + z).is_finite() { t.translation = Vec3::new(x, y, z) }).map_err(mlua::Error::runtime)
        })?)?;
        lua.globals().set("__api", api)?;
        lua.load(PRELUDE).set_name("=prelude").exec()?;
        let until = Arc::new(AtomicU64::new(u64::MAX));
        Ok(Machine { lua, classes: HashMap::new(), live: HashMap::new(), count: 0, debug, breaks: Arc::default(), start: Instant::now(), until, stopped: None })
    }

    fn source(&self, w: &World, file: &str) -> Result<String, String> {
        read(&w.resource::<crate::Game>().root, file)
    }
    fn class(&mut self, w: &mut World, file: &str, fresh: bool) -> Result<Table, String> {
        if !fresh && let Some(c) = self.classes.get(file) {
            return Ok(c.clone());
        }
        let code = self.source(w, file)?;
        self.until.store((self.start.elapsed() + LIMIT).as_millis() as u64, Ordering::Relaxed);
        let f = self.lua.load(code).set_name(format!("@{file}")).into_function().map_err(text)?;
        let t = self.lua.create_thread(f).map_err(text)?;
        self.guard(&t, false).map_err(text)?;
        let new: L = host::lend(w, None, || t.resume(())).map_err(text)?;
        let L::Table(new) = new else { return Err("скрипт должен вернуть таблицу: `return S` в конце".into()) };
        // Старая таблица остаётся: на неё смотрят живые экземпляры, меняем её содержимое.
        let class = match self.classes.get(file) {
            Some(old) => {
                for p in old.clone().pairs::<L, L>().flatten().collect::<Vec<_>>() { old.set(p.0, L::Nil).map_err(text)? }
                for p in new.pairs::<L, L>().flatten() { old.set(p.0, p.1).map_err(text)? }
                old.clone()
            }
            None => new,
        };
        self.classes.insert(file.into(), class.clone());
        Ok(class)
    }

    /// Сторож: обрывает зависший скрипт и ловит точки останова.
    fn guard(&self, t: &Thread, debug: bool) -> mlua::Result<()> {
        let (b, until, start) = (self.breaks.clone(), self.until.clone(), self.start);
        let lines = debug && (b.any.load(Ordering::Relaxed) || b.next.load(Ordering::Relaxed));
        let tr = if lines { HookTriggers::new().every_nth_instruction(10_000).every_line() } else { HookTriggers::new().every_nth_instruction(10_000) };
        t.set_hook(tr, move |_, d| {
            if start.elapsed().as_millis() as u64 > until.load(Ordering::Relaxed) {
                return Err(mlua::Error::runtime("скрипт работает дольше полутора секунд: похоже на бесконечный цикл"));
            }
            if lines && let Some(line) = d.current_line() {
                let hit = b.next.load(Ordering::Relaxed) || d.source().source.as_ref().is_some_and(|s| b.points.lock().unwrap().get(s.trim_start_matches('@')).is_some_and(|p| p.contains(&(line as u32))));
                if hit && !d.source().source.as_ref().is_some_and(|s| s.contains("prelude")) {
                    b.next.store(false, Ordering::Relaxed);
                    return Ok(VmState::Yield);
                }
            }
            Ok(VmState::Continue)
        })
    }

    fn resume(&mut self, w: &mut World, t: Thread, id: u64, e: Entity, args: MultiValue) -> Result<Value, String> {
        self.until.store((self.start.elapsed() + LIMIT).as_millis() as u64, Ordering::Relaxed);
        let r: MultiValue = host::lend(w, Some(e), || t.resume(args)).map_err(text)?;
        if t.is_resumable() {
            // Замерли на строке: игра встаёт на паузу, человек смотрит переменные.
            let info: Table = self.debug.get::<Function>("getinfo").and_then(|f| f.call((t.clone(), 0, "Sl"))).map_err(text)?;
            let file = info.get::<String>("source").unwrap_or_default().trim_start_matches('@').to_string();
            let line = info.get::<u32>("currentline").unwrap_or(0);
            self.stopped = Some((t, id, file, line));
            w.resource_mut::<crate::Mode>().paused = true;
            return Ok(Value::Null);
        }
        match r.into_iter().next() {
            Some(v @ (L::Table(_) | L::String(_) | L::Number(_) | L::Integer(_) | L::Boolean(_))) => Ok(self.lua.from_value(v).unwrap_or_default()),
            _ => Ok(Value::Null),
        }
    }
}

pub fn read(root: &std::path::Path, file: &str) -> Result<String, String> {
    forge_core::disk::read(root, file)
}

/// Векторы возвращаются скрипту с их арифметикой.
fn back(lua: &Lua, v: &Value) -> mlua::Result<L> {
    if let Value::Array(a) = v && a.len() == 3 && a.iter().all(Value::is_number) {
        let p = to_vec3(v);
        return lua.globals().get::<Function>("vec")?.call((p.x, p.y, p.z));
    }
    if let Value::Object(m) = v {
        let t = lua.create_table()?;
        for (k, x) in m { t.set(k.as_str(), back(lua, x)?)? }
        return Ok(L::Table(t));
    }
    if v.is_null() { Ok(L::Nil) } else { lua.to_value(v) }
}

impl Backend for Machine {
    fn ext(&self) -> &'static [&'static str] {
        &["lua"]
    }
    fn create(&mut self, w: &mut World, file: &str, e: Entity, params: &Value) -> Result<u64, String> {
        let class = self.class(w, file, false)?;
        let make: Function = self.lua.globals().get("__make").map_err(text)?;
        let own = self.lua.to_value(params).map_err(text)?;
        let me: Table = make.call((class, e.to_bits() as i64, own)).map_err(text)?;
        self.count += 1;
        self.live.insert(self.count, (file.into(), me));
        Ok(self.count)
    }
    fn call(&mut self, w: &mut World, id: u64, e: Entity, name: &str, arg: &Value) -> Result<Value, String> {
        if self.stopped.is_some() {
            return Ok(Value::Null);
        }
        let Some((_, me)) = self.live.get(&id).cloned() else { return Ok(Value::Null) };
        if name == "params" {
            for (k, v) in arg.as_object().into_iter().flatten() { me.set(k.as_str(), back(&self.lua, v).map_err(text)?).map_err(text)? }
            return Ok(Value::Null);
        }
        let L::Function(f) = me.get::<L>(name).map_err(text)? else { return Ok(Value::Null) };
        let t = self.lua.create_thread(f).map_err(text)?;
        self.guard(&t, true).map_err(text)?;
        let arg = match (name, arg) {
            // Касание приходит скрипту сущностью, а не числом.
            ("touch" | "untouch", Value::Number(n)) => self.lua.globals().get::<Function>("entity").and_then(|f| f.call(n.as_i64())).map_err(text)?,
            _ => back(&self.lua, arg).map_err(text)?,
        };
        self.resume(w, t, id, e, MultiValue::from_vec(vec![L::Table(me), arg]))
    }
    fn free(&mut self, id: u64) {
        self.live.remove(&id);
        if self.stopped.as_ref().is_some_and(|s| s.1 == id) { self.stopped = None }
    }
    fn reload(&mut self, w: &mut World, file: &str) -> Result<(), String> {
        self.class(w, file, true).map(|_| ())
    }
    fn params(&mut self, root: &std::path::Path, file: &str) -> Vec<Field> {
        let Ok(code) = read(root, file) else { return vec![] };
        let Ok(m) = Machine::new() else { return vec![] };
        m.until.store((m.start.elapsed() + Duration::from_millis(200)).as_millis() as u64, Ordering::Relaxed);
        let Some(L::Table(t)) = (|| { let t = m.lua.create_thread(m.lua.load(code).into_function().ok()?).ok()?; m.guard(&t, false).ok()?; t.resume::<L>(()).ok() })() else { return vec![] };
        let mut out: Vec<Field> = t.pairs::<String, L>().flatten().filter(|(k, v)| !k.starts_with('_') && !matches!(v, L::Function(_) | L::UserData(_))).filter_map(|(k, v)| {
            let v: Value = m.lua.from_value(v).ok()?;
            Some(Field { default: Some(v.clone()), ..Field::infer(&k, &v) })
        }).collect();
        out.sort_by(|a, b| a.key.cmp(&b.key));
        out
    }
    fn debug(&mut self, w: &mut World, d: &Debug) -> Option<Value> {
        match d {
            Debug::Points(p) => {
                self.breaks.any.store(p.values().any(|v| !v.is_empty()), Ordering::Relaxed);
                *self.breaks.points.lock().unwrap() = p.iter().map(|(k, v)| (k.clone(), v.iter().copied().collect())).collect();
                None
            }
            Debug::Where => {
                let (t, _, file, line) = self.stopped.as_ref()?;
                let local: Function = self.debug.get("getlocal").ok()?;
                let mut vars = serde_json::Map::new();
                for i in 1..200 {
                    let Ok((name, v)) = local.call::<(Option<String>, L)>((t.clone(), 0, i)) else { break };
                    let Some(name) = name else { break };
                    if name.starts_with('(') { continue }
                    let show = match &v { L::Table(x) if name == "self" => {
                        let mut o = serde_json::Map::new();
                        // Сначала значения из класса, поверх них свои.
                        let class = x.metatable().and_then(|m| m.get::<Table>("__index").ok());
                        for t in class.into_iter().chain([x.clone()]) {
                            for (k, v) in t.pairs::<String, L>().flatten() { if !matches!(v, L::Function(_)) && k != "entity" { o.insert(k, self.lua.from_value(v).unwrap_or(json!("…"))); } }
                        }
                        Value::Object(o) } _ => self.lua.from_value(v.clone()).unwrap_or_else(|_| json!(v.type_name())) };
                    vars.insert(name, show);
                }
                let stack: String = self.debug.get::<Function>("traceback").and_then(|f| f.call(t.clone())).unwrap_or_default();
                Some(json!({ "file": file, "line": line, "vars": vars, "stack": stack.lines().skip(1).map(str::trim).collect::<Vec<_>>() }))
            }
            Debug::Resume | Debug::Next => {
                let (t, id, _, _) = self.stopped.take()?;
                self.breaks.next.store(matches!(d, Debug::Next), Ordering::Relaxed);
                let _ = self.guard(&t, true);
                let e = self.live.get(&id).and_then(|(_, me)| me.get::<i64>("id").ok()).and_then(|b| Entity::try_from_bits(b as u64))?;
                if let Err(x) = self.resume(w, t, id, e, MultiValue::new()) { crate::log::push("error", "lua", x) }
                if self.stopped.is_none() { w.resource_mut::<crate::Mode>().paused = matches!(d, Debug::Next) }
                Some(Value::Null)
            }
        }
    }
}
