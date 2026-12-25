//! Нативные плагины: DLL на C, C++, Rust, Zig. Договор описан в `sdk/forge.h`.
//!
//! Плагин работает внутри движка с полными правами: ставьте только те, которым доверяете.
use crate::host;
use crate::script::{Backend, Backends};
use bevy::prelude::*;
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};

pub const VERSION: u32 = 1;

/// Таблица движка для C и C#. Новые поля добавляются только в конец.
#[repr(C)]
pub struct Api {
    pub version: u32,
    pub size: u32,
    /// Любое действие движка: имя и список значений в JSON. Ответ живёт до следующего вызова из этого потока. Ошибка: строка с «!» в начале.
    pub call: unsafe extern "C" fn(*const c_char, *const c_char) -> *const c_char,
    pub get_pos: unsafe extern "C" fn(i64, *mut f32) -> i32,
    pub set_pos: unsafe extern "C" fn(i64, *const f32) -> i32,
    pub log: unsafe extern "C" fn(i32, *const c_char),
}
/// Что плагин отдаёт движку.
#[repr(C)]
pub struct Behaviour {
    pub version: u32,
    pub create: Option<unsafe extern "C" fn(i64, *const c_char) -> *mut c_void>,
    /// Событие, значение в JSON. Ответ: JSON или NULL.
    pub event: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> *const c_char>,
    pub update: Option<unsafe extern "C" fn(*mut c_void, f32)>,
    pub drop: Option<unsafe extern "C" fn(*mut c_void)>,
}

unsafe fn text<'a>(p: *const c_char) -> &'a str {
    if p.is_null() { "" } else { unsafe { CStr::from_ptr(p) }.to_str().unwrap_or("") }
}
thread_local! { static ANSWER: std::cell::RefCell<CString> = std::cell::RefCell::new(CString::default()); }
fn answer(s: String) -> *const c_char {
    ANSWER.with(|a| { *a.borrow_mut() = CString::new(s.replace('\0', "")).unwrap_or_default(); a.borrow().as_ptr() })
}
unsafe extern "C" fn call(name: *const c_char, args: *const c_char) -> *const c_char {
    let (name, args) = unsafe { (text(name), text(args)) };
    let list: Vec<Value> = match serde_json::from_str(if args.is_empty() { "[]" } else { args }) { Ok(v) => v, Err(e) => return answer(format!("!{e}")) };
    answer(match host::borrow(|w, me| host::call(w, name, &list, me)).and_then(|r| r) { Ok(v) => v.to_string(), Err(e) => format!("!{e}") })
}
unsafe extern "C" fn get_pos(id: i64, out: *mut f32) -> i32 {
    let p = host::borrow(|w, _| w.get::<Transform>(Entity::try_from_bits(id as u64)?).map(|t| t.translation)).ok().flatten();
    if let Some(p) = p && !out.is_null() { unsafe { std::ptr::copy_nonoverlapping(p.to_array().as_ptr(), out, 3) }; 1 } else { 0 }
}
unsafe extern "C" fn set_pos(id: i64, v: *const f32) -> i32 {
    if v.is_null() { return 0 }
    let p = Vec3::from(unsafe { *(v as *const [f32; 3]) });
    host::borrow(|w, _| p.is_finite() && Entity::try_from_bits(id as u64).and_then(|e| w.get_mut::<Transform>(e)).map(|mut t| t.translation = p).is_some()).unwrap_or(false) as i32
}
unsafe extern "C" fn log(level: i32, t: *const c_char) {
    crate::log::push(match level { 2 => "error", 1 => "warn", _ => "info" }, "плагин", unsafe { text(t) });
}
pub static API: Api = Api { version: VERSION, size: size_of::<Api>() as u32, call, get_pos, set_pos, log };

struct Plugin_ {
    table: *const Behaviour,
    _lib: libloading::Library,
}
#[derive(Default)]
struct Plugins {
    files: HashMap<String, Plugin_>,
    live: HashMap<u64, (String, *mut c_void, Entity, Value)>,
    count: u64,
}

pub fn plugin(app: &mut App) {
    app.world_mut().non_send_mut::<Backends>().0.push(Box::new(Plugins::default()));
}

impl Plugins {
    fn open(&mut self, w: &World, file: &str) -> Result<*const Behaviour, String> {
        if let Some(p) = self.files.get(file) {
            return Ok(p.table);
        }
        let from = forge_core::project::inside(&w.resource::<crate::Game>().root, file)?;
        // Работаем с копией: настоящий файл остаётся свободным, его можно пересобрать во время игры.
        self.count += 1;
        let copy = std::env::temp_dir().join(format!("forge-{}-{}-{}", std::process::id(), self.count, from.file_name().unwrap_or_default().to_string_lossy()));
        std::fs::copy(&from, &copy).map_err(|e| format!("{file}: {e}"))?;
        // SAFETY: плагину доверяет владелец проекта, об этом сказано в документации.
        let lib = unsafe { libloading::Library::new(&copy) }.map_err(|e| format!("{file}: {e}"))?;
        let table = unsafe {
            let f = lib.get::<unsafe extern "C" fn(*const Api) -> *const Behaviour>(b"forge_plugin").map_err(|_| format!("{file}: нет функции forge_plugin"))?;
            f(&API)
        };
        if table.is_null() || unsafe { (*table).version } != VERSION {
            return Err(format!("{file}: плагин собран для другой версии движка"));
        }
        self.files.insert(file.into(), Plugin_ { table, _lib: lib });
        Ok(table)
    }
    fn make(&mut self, w: &mut World, file: &str, e: Entity, params: &Value) -> Result<*mut c_void, String> {
        let t = self.open(w, file)?;
        let p = CString::new(params.to_string()).unwrap_or_default();
        Ok(host::lend(w, Some(e), || unsafe { (*t).create.map_or(std::ptr::null_mut(), |f| f(e.to_bits() as i64, p.as_ptr())) }))
    }
}
impl Drop for Plugins {
    fn drop(&mut self) {
        for (f, p, _, _) in self.live.values() { if let Some(d) = self.files.get(f).and_then(|x| unsafe { (*x.table).drop }) { unsafe { d(*p) } } }
    }
}
impl Backend for Plugins {
    fn ext(&self) -> &'static [&'static str] {
        &["dll", "so", "dylib"]
    }
    fn create(&mut self, w: &mut World, file: &str, e: Entity, params: &Value) -> Result<u64, String> {
        let p = self.make(w, file, e, params)?;
        self.count += 1;
        self.live.insert(self.count, (file.into(), p, e, params.clone()));
        Ok(self.count)
    }
    fn call(&mut self, w: &mut World, id: u64, e: Entity, name: &str, arg: &Value) -> Result<Value, String> {
        let Some((file, p, _, _)) = self.live.get(&id) else { return Ok(Value::Null) };
        let t = unsafe { &*self.files[file].table };
        if name == "update" {
            if let Some(f) = t.update { host::lend(w, Some(e), || unsafe { f(*p, arg.as_f64().unwrap_or(0.0) as f32) }) }
            return Ok(Value::Null);
        }
        let Some(f) = t.event else { return Ok(Value::Null) };
        let (n, a) = (CString::new(name).unwrap_or_default(), CString::new(arg.to_string()).unwrap_or_default());
        let r = host::lend(w, Some(e), || unsafe { text(f(*p, n.as_ptr(), a.as_ptr())) });
        Ok(serde_json::from_str(r).unwrap_or_default())
    }
    fn free(&mut self, id: u64) {
        if let Some((f, p, _, _)) = self.live.remove(&id) && let Some(d) = self.files.get(&f).and_then(|x| unsafe { (*x.table).drop }) { unsafe { d(p) } }
    }
    fn reload(&mut self, w: &mut World, file: &str) -> Result<(), String> {
        let mine: Vec<u64> = self.live.iter().filter(|x| x.1.0 == file).map(|x| *x.0).collect();
        if let Some(d) = self.files.get(file).and_then(|x| unsafe { (*x.table).drop }) { for id in &mine { unsafe { d(self.live[id].1) } } }
        self.files.remove(file);
        for id in mine {
            let (_, _, e, params) = self.live.remove(&id).unwrap();
            let p = self.make(w, file, e, &params)?;
            self.live.insert(id, (file.into(), p, e, params));
        }
        Ok(())
    }
}
