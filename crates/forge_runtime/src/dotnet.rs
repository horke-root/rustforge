//! C#. Скрипты: обычные классы .NET. Движок сам собирает их компилятором Roslyn и меняет код на ходу.
//!
//! Файл .cs в проекте превращается в сборку мостом `Forge.Script.dll`, он же держит экземпляры.
use crate::host;
use crate::native::{API, Api};
use crate::script::{Backend, Backends};
use bevy::prelude::*;
use forge_core::Field;
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};

/// Функции моста, их заполняет C#.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Bridge {
    load: Option<unsafe extern "system" fn(*const c_char, *const c_char) -> *const c_char>,
    create: Option<unsafe extern "system" fn(*const c_char, i64, *const c_char) -> *const c_char>,
    event: Option<unsafe extern "system" fn(i64, *const c_char, *const c_char) -> *const c_char>,
    update: Option<unsafe extern "system" fn(i64, f32) -> *const c_char>,
    drop: Option<unsafe extern "system" fn(i64)>,
    fields: Option<unsafe extern "system" fn(*const c_char) -> *const c_char>,
}
struct Net {
    bridge: Option<Result<Bridge, String>>,
    loaded: std::collections::HashSet<String>,
}

pub fn plugin(app: &mut App) {
    app.world_mut().non_send_mut::<Backends>().0.push(Box::new(Net { bridge: None, loaded: Default::default() }));
}

fn wide(s: &Path) -> Vec<u16> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        s.as_os_str().encode_wide().chain([0]).collect()
    }
    #[cfg(not(windows))]
    {
        s.to_string_lossy().encode_utf16().chain([0]).collect()
    }
}

/// Где стоит .NET: переменная DOTNET_ROOT, папка пользователя или системная.
fn hostfxr() -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = std::env::var_os("DOTNET_ROOT").map(PathBuf::from).into_iter().collect();
    for home in ["USERPROFILE", "HOME"] { roots.extend(std::env::var_os(home).map(|h| PathBuf::from(h).join(".dotnet"))) }
    roots.extend(["C:/Program Files/dotnet", "/usr/share/dotnet", "/usr/lib/dotnet", "/usr/local/share/dotnet"].map(PathBuf::from));
    let name = if cfg!(windows) { "hostfxr.dll" } else if cfg!(target_os = "macos") { "libhostfxr.dylib" } else { "libhostfxr.so" };
    let number = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).map(|n| n.split(['.', '-']).filter_map(|x| x.parse::<u32>().ok()).collect::<Vec<_>>()).unwrap_or_default();
    roots.iter().find_map(|r| std::fs::read_dir(r.join("host/fxr")).ok()?.flatten().map(|e| e.path()).filter(|p| p.join(name).exists() && number(p).first().is_some_and(|v| *v >= 10)).max_by_key(number).map(|p| p.join(name)))
}
/// Мост лежит рядом с программой, а при разработке движка в его папке сборки.
pub fn bridge_file() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    std::env::var_os("FORGE_CSHARP").map(PathBuf::from).into_iter().chain(exe.ancestors().skip(1).take(3).map(|d| d.join("csharp"))).map(|d| d.join("Forge.Script.dll")).find(|f| f.exists())
}

/// Запускает .NET внутри процесса через официальный hostfxr.
fn start() -> Result<Bridge, String> {
    type Init = unsafe extern "C" fn(*const u16, *const c_void, *mut *mut c_void) -> i32;
    type Get = unsafe extern "C" fn(*mut c_void, i32, *mut *mut c_void) -> i32;
    type Close = unsafe extern "C" fn(*mut c_void) -> i32;
    type Load = unsafe extern "system" fn(*const u16, *const u16, *const u16, *const u16, *const c_void, *mut *mut c_void) -> i32;
    if !cfg!(windows) {
        return Err("C# пока подключён только на Windows".into());
    }
    let fxr = hostfxr().ok_or("не найден .NET 10. Поставьте .NET SDK 10 или укажите DOTNET_ROOT")?;
    let dll = bridge_file().ok_or("не найден мост csharp/Forge.Script.dll. Соберите его: dotnet build forge/csharp")?;
    // SAFETY: вызовы по документации «Write a custom .NET host»; библиотека не выгружается до конца процесса.
    unsafe {
        let lib = Box::leak(Box::new(libloading::Library::new(&fxr).map_err(|e| e.to_string())?));
        let init: libloading::Symbol<Init> = lib.get(b"hostfxr_initialize_for_runtime_config").map_err(|e| e.to_string())?;
        let get: libloading::Symbol<Get> = lib.get(b"hostfxr_get_runtime_delegate").map_err(|e| e.to_string())?;
        let close: libloading::Symbol<Close> = lib.get(b"hostfxr_close").map_err(|e| e.to_string())?;
        let mut h = std::ptr::null_mut();
        let code = init(wide(&dll.with_extension("runtimeconfig.json")).as_ptr(), std::ptr::null(), &mut h);
        if code < 0 || h.is_null() { return Err(format!(".NET не запустился: 0x{code:x}")) }
        let mut f = std::ptr::null_mut();
        // 5: load_assembly_and_get_function_pointer
        let code = get(h, 5, &mut f);
        close(h);
        if code != 0 || f.is_null() { return Err(format!(".NET не отдал загрузчик: 0x{code:x}")) }
        let load: Load = std::mem::transmute(f);
        let name = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let mut main = std::ptr::null_mut();
        // usize::MAX: метод помечен UnmanagedCallersOnly
        let code = load(wide(&dll).as_ptr(), name("Forge.Bridge, Forge.Script").as_ptr(), name("Start").as_ptr(), usize::MAX as *const u16, std::ptr::null(), &mut main);
        if code != 0 || main.is_null() { return Err(format!("мост C# не открылся: 0x{code:x}")) }
        let main: unsafe extern "system" fn(*const Api, *mut Bridge) -> i32 = std::mem::transmute(main);
        let mut b = Bridge::default();
        if main(&API, &mut b) != crate::native::VERSION as i32 { return Err("мост C# другой версии".into()) }
        Ok(b)
    }
}

fn answer(p: *const c_char) -> Result<Value, String> {
    if p.is_null() { return Ok(Value::Null) }
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy();
    match s.strip_prefix('!') { Some(e) => Err(e.into()), None => Ok(serde_json::from_str(&s).unwrap_or_default()) }
}
fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}
impl Net {
    fn bridge(&mut self) -> Result<Bridge, String> {
        self.bridge.get_or_insert_with(start).clone()
    }
    fn load(&mut self, root: &Path, file: &str) -> Result<Bridge, String> {
        let b = self.bridge()?;
        if !self.loaded.contains(file) {
            let full = forge_core::project::inside(root, file)?;
            answer(unsafe { b.load.unwrap()(c(file).as_ptr(), c(&full.to_string_lossy()).as_ptr()) })?;
            self.loaded.insert(file.into());
        }
        Ok(b)
    }
}
impl Backend for Net {
    fn ext(&self) -> &'static [&'static str] {
        &["cs"]
    }
    fn create(&mut self, w: &mut World, file: &str, e: Entity, params: &Value) -> Result<u64, String> {
        let root = w.resource::<crate::Game>().root.clone();
        let b = self.load(&root, file)?;
        let r = host::lend(w, Some(e), || unsafe { b.create.unwrap()(c(file).as_ptr(), e.to_bits() as i64, c(&params.to_string()).as_ptr()) });
        answer(r)?.as_u64().ok_or("мост не создал скрипт".into())
    }
    fn call(&mut self, w: &mut World, id: u64, e: Entity, name: &str, arg: &Value) -> Result<Value, String> {
        let b = self.bridge()?;
        answer(host::lend(w, Some(e), || unsafe {
            if name == "update" { b.update.unwrap()(id as i64, arg.as_f64().unwrap_or(0.0) as f32) } else { b.event.unwrap()(id as i64, c(name).as_ptr(), c(&arg.to_string()).as_ptr()) }
        }))
    }
    fn free(&mut self, id: u64) {
        if let Ok(b) = self.bridge() { unsafe { b.drop.unwrap()(id as i64) } }
    }
    fn reload(&mut self, w: &mut World, file: &str) -> Result<(), String> {
        self.loaded.remove(file);
        let root = w.resource::<crate::Game>().root.clone();
        self.load(&root, file).map(|_| ())
    }
    fn params(&mut self, root: &Path, file: &str) -> Vec<Field> {
        let Ok(b) = self.load(root, file) else { return vec![] };
        let v = answer(unsafe { b.fields.unwrap()(c(file).as_ptr()) }).unwrap_or(json!({}));
        v.as_object().into_iter().flatten().map(|(k, v)| Field { default: Some(v.clone()), ..Field::infer(k, v) }).collect()
    }
}
