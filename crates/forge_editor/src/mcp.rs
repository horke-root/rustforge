//! MCP: нейросеть подключается к движку. `forge mcp папка` говорит по стандартному вводу и выводу,
//! а если редактор открыт, передаёт вызовы ему, и человек видит работу вживую.
//! Редактор на проект один: второй запуск только показывает открытое окно. Агентов сколько угодно, см. agents.rs.
use forge_core::{lang::tl, tf};
use crate::agents::Agents;
use crate::state::Ed;
use crate::tools::{self, Answer, Place};
use bevy::prelude::*;
use forge_core::Workspace;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

type Back = mpsc::Sender<Result<Value, String>>;
struct Call {
    /// Номер подключения: по нему различают агентов.
    id: u64,
    who: String,
    tool: String,
    args: Value,
    back: Back,
    /// Сколько раз уже звали и через сколько кадров звать снова.
    tries: u32,
    wait: u32,
}
enum Sent { Call(Call), Gone(u64) }
#[derive(Resource)]
pub struct Bridge {
    calls: Mutex<mpsc::Receiver<Sent>>,
    later: Vec<Call>,
    soon: Mutex<Vec<(mpsc::Receiver<Result<Value, String>>, Back)>>,
    shots: Vec<(PathBuf, Instant, Back)>,
    pub agents: Agents,
    pub port: u16,
}
fn note(root: &Path) -> PathBuf {
    root.join(".forge/editor.json")
}
fn lock(root: &Path, name: &str) -> std::io::Result<File> {
    std::fs::create_dir_all(root.join(".forge"))?;
    File::options().create(true).write(true).truncate(false).open(root.join(".forge").join(name))
}

/// Право быть единственным редактором проекта. Держится, пока жив процесс: после сбоя система снимет замок сама.
/// None: редактор уже открыт. Если замок поставить нельзя (сетевая папка), работаем без него.
pub fn only(root: &Path) -> Option<Option<File>> {
    match lock(root, "editor.lock") {
        Ok(f) => match f.try_lock() { Ok(()) => Some(Some(f)), Err(std::fs::TryLockError::WouldBlock) => None, Err(_) => Some(None) },
        Err(_) => Some(None),
    }
}
/// Показывает уже открытое окно и, если просили, файл в нём. wait: редактор мог только начать запускаться.
pub fn show(root: &Path, file: Option<&str>, wait: Duration) -> bool {
    let from = Instant::now();
    loop {
        if let Some(mut r) = Remote::open(root, "") {
            #[cfg(windows)]
            if let Some(pid) = std::fs::read_to_string(note(root)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["pid"].as_u64()) {
                // Без этого Windows не даст чужому окну выйти вперёд.
                unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid as u32) };
            }
            if let Ok(Ok(_)) = r.call("show", &json!({ "file": file })) { return true }
        }
        if from.elapsed() >= wait { return false }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Слушает только этот компьютер и только тех, кто прочёл ключ из папки проекта.
pub fn open(root: &Path) -> Result<Bridge, String> {
    let l = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    let key = forge_live::secret();
    let _ = std::fs::create_dir_all(root.join(".forge"));
    std::fs::write(note(root), json!({ "port": port, "key": key, "pid": std::process::id() }).to_string()).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel::<Sent>();
    std::thread::spawn(move || for (id, s) in l.incoming().flatten().enumerate() {
        let (tx, key, id) = (tx.clone(), key.clone(), id as u64 + 1);
        std::thread::spawn(move || { let _ = serve(s, id, &tx, &key); let _ = tx.send(Sent::Gone(id)); });
    });
    Ok(Bridge { calls: Mutex::new(rx), later: vec![], soon: Mutex::new(vec![]), shots: vec![], agents: Agents::default(), port })
}
fn serve(s: TcpStream, id: u64, tx: &mpsc::Sender<Sent>, key: &str) -> std::io::Result<()> {
    let mut out = s.try_clone()?;
    let mut r = BufReader::new(s);
    loop {
        let mut line = String::new();
        if r.by_ref().take(32 << 20).read_line(&mut line)? == 0 { return Ok(()) }
        let v: Value = serde_json::from_str(&line).unwrap_or_default();
        if v["key"] != key { return Ok(()) }
        let (a, b) = mpsc::channel();
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let sent = tx.send(Sent::Call(Call { id, who: text("who"), tool: text("tool"), args: v["args"].clone(), back: a, tries: 0, wait: 0 }));
        let r = if sent.is_err() { Err(tl("редактор закрыт").into()) } else { b.recv_timeout(Duration::from_secs(150)).unwrap_or(Err(tl("редактор не ответил вовремя").into())) };
        writeln!(out, "{}", match r { Ok(v) => json!({ "ok": v }), Err(e) => json!({ "error": e }) })?;
    }
}
pub fn close(root: &Path) {
    let _ = std::fs::remove_file(note(root));
}

fn front(w: &mut World, ed: &mut Ed, args: &Value) {
    if let Some(mut win) = w.query_filtered::<&mut Window, With<bevy::window::PrimaryWindow>>().iter_mut(w).next() { win.set_minimized(false); win.visible = true; win.focused = true }
    if let Some(f) = args["file"].as_str() { ed.open_file(f, None) }
    ed.say(tl("Редактор уже был открыт: второе окно не нужно"));
}

pub fn tick(w: &mut World, ed: &mut Ed) {
    let Some(mut b) = w.remove_resource::<Bridge>() else { return };
    let mut calls = vec![];
    for c in std::mem::take(&mut b.later) { if c.wait > 0 { b.later.push(Call { wait: c.wait - 1, ..c }) } else { calls.push(c) } }
    for s in b.calls.get_mut().unwrap().try_iter() { match s { Sent::Call(c) => calls.push(c), Sent::Gone(id) => b.agents.leave(id) } }
    if !b.later.is_empty() || !b.soon.get_mut().unwrap().is_empty() { ed.awake = Instant::now() }
    for c in calls {
        ed.awake = Instant::now();
        if c.tool == "show" { front(w, ed, &c.args); let _ = c.back.send(Ok(json!(true))); continue }
        let r = b.agents.call(&mut Place::Editor(w, ed), c.id, &c.who, &c.tool, &c.args);
        if !["agents", "log", "state", "project", "read", "files", "search", "rows", "record", "profile"].contains(&c.tool.as_str()) && let Some(a) = b.agents.list.get(&c.id) { ed.say(format!("{}: {}", a.name, c.tool)) }
        let _ = match r {
            Ok(Answer::Now(v)) => c.back.send(Ok(v)),
            Ok(Answer::Shot(f)) => { b.shots.push((f, Instant::now(), c.back)); continue }
            Ok(Answer::Soon(r)) => { b.soon.get_mut().unwrap().push((r, c.back)); continue }
            Ok(Answer::Again) if c.tries < 8 => { b.later.push(Call { tries: c.tries + 1, wait: 12, ..c }); continue }
            Ok(Answer::Again) => c.back.send(Err(tl("вкладка не открылась: окно редактора свёрнуто").into())),
            Err(e) => c.back.send(Err(e)),
        };
    }
    b.soon.get_mut().unwrap().retain(|(r, back)| match r.try_recv() {
        Ok(v) => { let _ = back.send(v); false }
        Err(e) => e == mpsc::TryRecvError::Empty,
    });
    b.shots.retain(|(f, at, back)| {
        ed.awake = Instant::now();
        // Файл готов, когда у PNG появился последний блок.
        if let Ok(d) = std::fs::read(f) && d.ends_with(b"IEND\xAE\x42\x60\x82") { let _ = back.send(Ok(json!({ "image": base64(&d) }))); let _ = std::fs::remove_file(f); return false }
        if at.elapsed().as_secs() > 10 { let _ = back.send(Err(tl("снимок не получился").into())); return false }
        true
    });
    w.insert_resource(b);
}
pub fn base64(d: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    d.chunks(3).flat_map(|c| {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        let s = |k: u32| A[(n >> k & 63) as usize] as char;
        [s(18), s(12), if c.len() > 1 { s(6) } else { '=' }, if c.len() > 2 { s(0) } else { '=' }]
    }).collect()
}

struct Remote {
    out: TcpStream,
    back: BufReader<TcpStream>,
    key: String,
    who: String,
}
impl Remote {
    fn open(root: &Path, who: &str) -> Option<Remote> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(note(root)).ok()?).ok()?;
        let s = TcpStream::connect_timeout(&([127, 0, 0, 1], v["port"].as_u64()? as u16).into(), Duration::from_millis(300)).ok()?;
        Some(Remote { out: s.try_clone().ok()?, back: BufReader::new(s), key: v["key"].as_str()?.into(), who: who.into() })
    }
    fn call(&mut self, tool: &str, args: &Value) -> std::io::Result<Result<Value, String>> {
        writeln!(self.out, "{}", json!({ "key": self.key, "who": self.who, "tool": tool, "args": args }))?;
        let mut l = String::new();
        if self.back.read_line(&mut l)? == 0 { return Err(std::io::ErrorKind::UnexpectedEof.into()) }
        let v: Value = serde_json::from_str(&l).unwrap_or_default();
        Ok(match v["error"].as_str() { Some(e) => Err(e.into()), None => Ok(v["ok"].clone()) })
    }
}
/// Что меняет файлы. Без редактора такие вызовы идут по одному, даже если агентов несколько.
const WRITES: &[&str] = &["write", "edit", "rename", "undo", "redo", "save", "add_entity", "remove_entity"];

/// Подключение одной нейросети: к редактору, если он открыт, иначе прямо к файлам. Окон никогда не открывает.
struct Route {
    root: PathBuf,
    who: String,
    link: Option<Remote>,
    /// Работа без редактора: файлы и память о том, что агент уже читал.
    own: Option<(Workspace, Agents)>,
}
impl Route {
    fn call(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        if self.link.is_none() { self.link = Remote::open(&self.root, &self.who) }
        if let Some(l) = &mut self.link {
            match l.call(tool, args) {
                Ok(r) => { self.own = None; return r }
                Err(_) => {
                    self.link = None;
                    // Правка могла успеть примениться: повторять её вслепую нельзя.
                    if WRITES.contains(&tool) { return Err(tl("связь с редактором прервалась. Прочитайте файл: правка могла успеть примениться").into()) }
                }
            }
        }
        let _guard = if WRITES.contains(&tool) { lock(&self.root, "files.lock").ok().filter(|f| f.lock().is_ok()) } else { None };
        if self.own.is_none() { self.own = Some((Workspace::open(&self.root)?, Agents::default())) }
        let (w, agents) = self.own.as_mut().unwrap();
        w.rescan();
        w.refresh();
        match agents.call(&mut Place::Folder(w), 1, &self.who, tool, args)? {
            Answer::Now(v) => Ok(v),
            Answer::Soon(r) => r.recv().map_err(|e| e.to_string())?,
            Answer::Shot(_) | Answer::Again => Err(tl("без редактора снимок не сделать").into()),
        }
    }
}
/// Правила работы, их получает каждая подключённая модель. Подробно: docs/ai.md.
const RULES: &str = "Движок Forge. Начните с project. Данные меняйте через edit: человек увидит правку и сможет её отменить. После правок вызовите check, логику проверяйте через simulate, вид через screenshot, в конце save.\nРедактор один на проект, его открывает человек. Не запускайте forge, редактор, игру или сервер отдельной командой и новым окном: всё делают инструменты, игра и сервер идут через run внутри редактора. Если редактор закрыт, работайте дальше без него, подключение к открытому произойдёт само.\nВ редакторе могут работать несколько агентов и человек. Кто ещё здесь: agents. Сцену называйте в поле scene. Если edit отвечает, что файл изменил другой, прочитайте файл снова и повторите. undo отменяет только ваше, save сохраняет только ваше. Чужую игру и чужой запуск не останавливайте без просьбы человека.";
/// Ответ на одно сообщение протокола. None: ответа не нужно.
pub fn answer(m: &Value, run: &mut dyn FnMut(&str, &Value) -> Result<Value, String>) -> Option<Value> {
    let id = m.get("id")?.clone();
    let r = match m["method"].as_str().unwrap_or("") {
        "initialize" => Ok(json!({ "protocolVersion": m["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"), "capabilities": { "tools": {} }, "serverInfo": { "name": "forge", "version": env!("CARGO_PKG_VERSION") }, "instructions": tl(RULES) })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::list() })),
        "tools/call" => {
            let (n, a) = (m["params"]["name"].as_str().unwrap_or(""), &m["params"]["arguments"]);
            Ok(match run(n, a) {
                Ok(v) if v.get("image").is_some_and(|i| i.is_string()) && n == "screenshot" => json!({ "content": [{ "type": "image", "data": v["image"], "mimeType": "image/png" }] }),
                Ok(v) => json!({ "content": [{ "type": "text", "text": v.as_str().map_or_else(|| v.to_string(), Into::into) }] }),
                Err(e) => json!({ "content": [{ "type": "text", "text": forge_core::lang::say(e) }], "isError": true }),
            })
        }
        x => Err(json!({ "code": -32601, "message": tf!("метод {x} не поддерживается") })),
    };
    Some(match r { Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }), Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }) })
}
pub fn stdio(root: &Path) -> Result<(), String> {
    let mut route = Route { root: root.into(), who: String::new(), link: None, own: None };
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() { continue }
        let back = match serde_json::from_str::<Value>(&line) {
            Ok(m) => {
                if m["method"] == "initialize" && let Some(n) = m["params"]["clientInfo"]["name"].as_str() { route.who = n.into() }
                answer(&m, &mut |t, a| route.call(t, a))
            }
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": e.to_string() } })),
        };
        if let Some(b) = back { writeln!(out, "{b}").and_then(|_| out.flush()).map_err(|e| e.to_string())? }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_editor_per_project_and_files_without_it() {
        let dir = std::env::temp_dir().join(format!("forge-one-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("forge.project.json"), r#"{ "format": "forge.project/1", "name": "п" }"#).unwrap();
        std::fs::write(dir.join("a.json"), "{ \"x\": 0 }").unwrap();
        let first = only(&dir).unwrap();
        assert!(first.is_some() && only(&dir).is_none(), "второй редактор не нужен");
        drop(first);
        assert!(only(&dir).is_some());
        assert!(!show(&dir, None, Duration::ZERO), "показывать нечего");
        // Два агента без редактора пишут в один файл: ни одна правка не теряется.
        let work: Vec<_> = (0..2).map(|n| { let dir = dir.clone(); std::thread::spawn(move || {
            let mut r = Route { root: dir, who: format!("а{n}"), link: None, own: None };
            for i in 0..15 {
                let one = json!({ "label": "x", "ops": [{ "do": "set", "file": "a.json", "path": format!("/k{n}_{i}"), "value": i }] });
                // Отказ значит, что файл сменил сосед: прочитать и повторить.
                while r.call("edit", &one).is_err_and(|e| { assert!(e.contains("Прочитайте"), "{e}"); true }) { r.call("read", &json!({ "file": "a.json" })).unwrap(); }
            }
        }) }).collect();
        for t in work { t.join().unwrap() }
        let v: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("a.json")).unwrap()).unwrap();
        assert_eq!(v.as_object().unwrap().len(), 31);
    }
    #[test]
    fn protocol_and_base64() {
        assert_eq!((base64(b"a"), base64(b"ab"), base64(b"abc")), ("YQ==".into(), "YWI=".into(), "YWJj".into()));
        let mut run = |t: &str, _: &Value| if t == "ok" { Ok(json!("да")) } else { Err("нет".to_string()) };
        assert!(answer(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), &mut run).is_none());
        assert_eq!(answer(&json!({ "id": 1, "method": "tools/call", "params": { "name": "ok" } }), &mut run).unwrap()["result"]["content"][0]["text"], "да");
        assert_eq!(answer(&json!({ "id": 2, "method": "tools/call", "params": { "name": "x" } }), &mut run).unwrap()["result"]["isError"], true);
        assert!(answer(&json!({ "id": 3, "method": "tools/list" }), &mut run).unwrap()["result"]["tools"].as_array().unwrap().len() > 25);
        assert_eq!(answer(&json!({ "id": 4, "method": "?" }), &mut run).unwrap()["error"]["code"], -32601);
    }
}
