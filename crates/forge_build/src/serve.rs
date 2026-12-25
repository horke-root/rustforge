//! Маленький сервер для проверки игры в браузере. Слушает только этот компьютер.
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

pub fn run(root: &Path, port: u16) -> Result<(), String> {
    let s = TcpListener::bind(("127.0.0.1", port)).or_else(|_| TcpListener::bind(("127.0.0.1", 0))).map_err(|e| e.to_string())?;
    println!("http://127.0.0.1:{}", s.local_addr().map_err(|e| e.to_string())?.port());
    for c in s.incoming().flatten() {
        let root = root.to_path_buf();
        std::thread::spawn(move || { let _ = answer(c, &root); });
    }
    Ok(())
}
/// Файл по адресу из запроса. Наружу из папки не выпускает.
fn file(root: &Path, line: &str) -> Option<PathBuf> {
    let path = line.strip_prefix("GET ")?.split([' ', '?', '#']).next()?.trim_start_matches('/');
    let mut raw = vec![];
    let mut b = path.bytes();
    while let Some(c) = b.next() {
        raw.push(if c == b'%' { let h = [b.next()?, b.next()?]; u8::from_str_radix(std::str::from_utf8(&h).ok()?, 16).ok()? } else { c });
    }
    let name = String::from_utf8(raw).ok()?;
    let f = forge_core::project::inside(root, if name.is_empty() { "index.html" } else { &name }).ok()?;
    f.is_file().then_some(f)
}
fn answer(c: TcpStream, root: &Path) -> std::io::Result<()> {
    let mut r = BufReader::new(c.try_clone()?);
    let mut first = String::new();
    r.read_line(&mut first)?;
    let mut l = String::new();
    while r.read_line(&mut l)? > 2 { l.clear() }
    let mut c = c;
    let Some(f) = file(root, first.trim()) else { return c.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n") };
    let kind = match f.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8", "js" => "text/javascript", "wasm" => "application/wasm", "json" => "application/json",
        "png" => "image/png", "jpg" => "image/jpeg", "ogg" => "audio/ogg", "wav" => "audio/wav", _ => "application/octet-stream",
    };
    let mut f = std::fs::File::open(f)?;
    write!(c, "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\ncache-control: no-cache\r\nconnection: close\r\n\r\n", f.metadata()?.len())?;
    std::io::copy(&mut f, &mut c).map(|_| ())
}

#[test]
fn only_the_folder_is_served() {
    let d = std::env::temp_dir().join(format!("forge-serve-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    for f in ["index.html", "а б.png"] { std::fs::write(d.join(f), "x").unwrap() }
    assert!(file(&d, "GET / HTTP/1.1").unwrap().ends_with("index.html"));
    assert!(file(&d, "GET /%D0%B0%20%D0%B1.png?x=1 HTTP/1.1").is_some());
    for bad in ["GET /../Cargo.toml HTTP/1.1", "GET /%2e%2e/a HTTP/1.1", "GET /C:/Windows/win.ini HTTP/1.1", "POST / HTTP/1.1", "GET /%zz HTTP/1.1"] { assert!(file(&d, bad).is_none(), "{bad}") }
    std::fs::remove_dir_all(d).unwrap();
}
