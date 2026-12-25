//! MCP: нейросеть подключается к движку. `forge mcp папка` говорит по стандартному вводу и выводу,
//! а если редактор открыт, передаёт вызовы ему, и человек видит работу вживую.
use forge_core::{lang::tl, tf};
use crate::state::Ed;
use crate::tools::{self, Answer, Place};
use bevy::prelude::*;
use forge_core::Workspace;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

type Call = (String, Value, mpsc::Sender<Result<Value, String>>);
#[derive(Resource)]
pub struct Bridge {
    calls: Mutex<mpsc::Receiver<Call>>,
    shots: Vec<(PathBuf, Instant, mpsc::Sender<Result<Value, String>>)>,
    pub port: u16,
}
fn note(root: &Path) -> PathBuf {
    root.join(".forge/editor.json")
}

/// Слушает только этот компьютер и только тех, кто прочёл ключ из папки проекта.
pub fn open(root: &Path) -> Result<Bridge, String> {
    let l = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    let key = forge_live::secret();
    let _ = std::fs::create_dir_all(root.join(".forge"));
    std::fs::write(note(root), json!({ "port": port, "key": key, "pid": std::process::id() }).to_string()).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel::<Call>();
    std::thread::spawn(move || for s in l.incoming().flatten() {
        let (tx, key) = (tx.clone(), key.clone());
        std::thread::spawn(move || { let _ = serve(s, tx, &key); });
    });
    Ok(Bridge { calls: Mutex::new(rx), shots: vec![], port })
}
fn serve(s: TcpStream, tx: mpsc::Sender<Call>, key: &str) -> std::io::Result<()> {
    let mut out = s.try_clone()?;
    let mut r = BufReader::new(s);
    loop {
        let mut line = String::new();
        if r.by_ref().take(32 << 20).read_line(&mut line)? == 0 { return Ok(()) }
        let v: Value = serde_json::from_str(&line).unwrap_or_default();
        if v["key"] != key { return Ok(()) }
        let (a, b) = mpsc::channel();
        let sent = tx.send((v["tool"].as_str().unwrap_or("").into(), v["args"].clone(), a));
        let r = if sent.is_err() { Err(tl("редактор закрыт").into()) } else { b.recv_timeout(Duration::from_secs(150)).unwrap_or(Err(tl("редактор не ответил вовремя").into())) };
        writeln!(out, "{}", match r { Ok(v) => json!({ "ok": v }), Err(e) => json!({ "error": e }) })?;
    }
}
pub fn close(root: &Path) {
    let _ = std::fs::remove_file(note(root));
}

pub fn tick(w: &mut World, ed: &mut Ed) {
    let Some(mut b) = w.remove_resource::<Bridge>() else { return };
    let calls: Vec<Call> = b.calls.get_mut().unwrap().try_iter().collect();
    for (tool, args, back) in calls {
        ed.awake = Instant::now();
        let r = tools::call(&mut Place::Editor(w, ed), &tool, &args);
        if !["log", "state", "project", "read", "files", "search", "rows", "record", "profile"].contains(&tool.as_str()) { ed.say(tf!("Нейросеть: {tool}")) }
        let _ = match r { Ok(Answer::Now(v)) => back.send(Ok(v)), Ok(Answer::Shot(f)) => { b.shots.push((f, Instant::now(), back)); continue } Err(e) => back.send(Err(e)) };
    }
    b.shots.retain(|(f, at, back)| {
        ed.awake = Instant::now();
        // Файл готов, когда у PNG появился последний блок.
        if let Ok(d) = std::fs::read(f) && d.ends_with(b"IEND\xAE\x42\x60\x82") { let _ = back.send(Ok(json!({ "image": base64(&d) }))); return false }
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

struct Remote(TcpStream, BufReader<TcpStream>, String);
impl Remote {
    fn open(root: &Path) -> Option<Remote> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(note(root)).ok()?).ok()?;
        let s = TcpStream::connect_timeout(&([127, 0, 0, 1], v["port"].as_u64()? as u16).into(), Duration::from_millis(300)).ok()?;
        Some(Remote(s.try_clone().ok()?, BufReader::new(s), v["key"].as_str()?.into()))
    }
    fn call(&mut self, tool: &str, args: &Value) -> std::io::Result<Result<Value, String>> {
        writeln!(self.0, "{}", json!({ "key": self.2, "tool": tool, "args": args }))?;
        let mut l = String::new();
        if self.1.read_line(&mut l)? == 0 { return Err(std::io::ErrorKind::UnexpectedEof.into()) }
        let v: Value = serde_json::from_str(&l).unwrap_or_default();
        Ok(match v["error"].as_str() { Some(e) => Err(e.into()), None => Ok(v["ok"].clone()) })
    }
}
/// Один вызов: в редактор, если он открыт, иначе прямо по файлам.
fn route(root: &Path, link: &mut Option<Remote>, ws: &mut Option<Workspace>, tool: &str, args: &Value) -> Result<Value, String> {
    if link.is_none() { *link = Remote::open(root) }
    if let Some(l) = link {
        match l.call(tool, args) { Ok(r) => { *ws = None; return r } Err(_) => *link = None }
    }
    if ws.is_none() { *ws = Some(Workspace::open(root)?) }
    let w = ws.as_mut().unwrap();
    w.rescan();
    w.refresh();
    match tools::call(&mut Place::Folder(w), tool, args)? { Answer::Now(v) => Ok(v), Answer::Shot(_) => Err(tl("без редактора снимок не сделать").into()) }
}
/// Ответ на одно сообщение протокола. None: ответа не нужно.
pub fn answer(m: &Value, run: &mut dyn FnMut(&str, &Value) -> Result<Value, String>) -> Option<Value> {
    let id = m.get("id")?.clone();
    let r = match m["method"].as_str().unwrap_or("") {
        "initialize" => Ok(json!({ "protocolVersion": m["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"), "capabilities": { "tools": {} }, "serverInfo": { "name": "forge", "version": env!("CARGO_PKG_VERSION") }, "instructions": tl("Движок Forge. Начните с project. Данные меняйте через edit: человек увидит правку и сможет её отменить. После правок вызовите check, логику проверяйте через simulate, вид через screenshot.") })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::list() })),
        "tools/call" => {
            let (n, a) = (m["params"]["name"].as_str().unwrap_or(""), &m["params"]["arguments"]);
            Ok(match run(n, a) {
                Ok(v) if v.get("image").is_some_and(|i| i.is_string()) && n == "screenshot" => json!({ "content": [{ "type": "image", "data": v["image"], "mimeType": "image/png" }] }),
                Ok(v) => json!({ "content": [{ "type": "text", "text": v.as_str().map_or_else(|| v.to_string(), Into::into) }] }),
                Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
            })
        }
        x => Err(json!({ "code": -32601, "message": tf!("метод {x} не поддерживается") })),
    };
    Some(match r { Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }), Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }) })
}
pub fn stdio(root: &Path) -> Result<(), String> {
    let (mut link, mut ws) = (None, None);
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() { continue }
        let back = match serde_json::from_str::<Value>(&line) {
            Ok(m) => answer(&m, &mut |t, a| route(root, &mut link, &mut ws, t, a)),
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
