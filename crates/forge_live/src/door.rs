//! Дверь на стороне сервера игры: маленький HTTP только для этого протокола и только на этом компьютере.
//! Наружу её выводят через прокси с TLS или туннель SSH.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

pub type Reply = mpsc::Sender<Result<Value, String>>;
pub struct Door {
    pub at: SocketAddr,
    calls: Mutex<mpsc::Receiver<(Value, Reply)>>,
}
impl Door {
    pub fn open(port: u16, key: &str) -> Result<Door, String> {
        if key.len() < crate::MIN_KEY { return Err(format!("ключ короче {} знаков: такой можно подобрать", crate::MIN_KEY)) }
        let l = TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("порт {port}: {e}"))?;
        let at = l.local_addr().map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::channel();
        let (key, now) = (key.to_string(), Arc::new(AtomicUsize::new(0)));
        std::thread::spawn(move || for s in l.incoming().flatten() {
            if now.fetch_add(1, Ordering::SeqCst) >= 32 { now.fetch_sub(1, Ordering::SeqCst); continue }
            let (tx, key, now) = (tx.clone(), key.clone(), now.clone());
            std::thread::spawn(move || { let _ = serve(s, &tx, &key); now.fetch_sub(1, Ordering::SeqCst); });
        });
        Ok(Door { at, calls: Mutex::new(rx) })
    }
    /// Вопросы, накопившиеся с прошлого раза. Отвечает поток мира.
    pub fn calls(&self) -> Vec<(Value, Reply)> {
        self.calls.lock().unwrap().try_iter().collect()
    }
}
/// Сравнение за одинаковое время: по задержке ответа ключ не подобрать.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |x, (a, b)| x | (a ^ b)) == 0
}
fn serve(s: TcpStream, tx: &mpsc::Sender<(Value, Reply)>, key: &str) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut out = s.try_clone()?;
    let mut r = BufReader::new(s);
    loop {
        let mut head = r.by_ref().take(16 << 10);
        let (mut first, mut size, mut allowed, mut web) = (String::new(), 0usize, false, false);
        if head.read_line(&mut first)? == 0 { return Ok(()) }
        loop {
            let mut l = String::new();
            if head.read_line(&mut l)? == 0 { return Ok(()) }
            let l = l.trim_end();
            if l.is_empty() { break }
            let Some((k, v)) = l.split_once(':') else { continue };
            match k.to_ascii_lowercase().as_str() {
                "content-length" => size = v.trim().parse().unwrap_or(usize::MAX),
                "authorization" => allowed = v.trim().strip_prefix("Bearer ").is_some_and(|k| same(k, key)),
                "origin" => web = true,
                _ => {}
            }
        }
        // Страница из браузера сюда не попадёт даже с ключом.
        let bad = if !first.starts_with("POST /forge ") { 404 } else if !allowed || web { 401 } else if size == 0 || size > crate::MAX_BODY { 413 } else { 200 };
        if bad != 200 { write!(out, "HTTP/1.1 {bad} -\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?; return Ok(()) }
        let mut body = vec![0; size];
        r.read_exact(&mut body)?;
        let answer = match serde_json::from_slice::<Value>(&body) {
            Ok(q) if q.is_object() => {
                let (a, b) = mpsc::channel();
                if tx.send((q, a)).is_err() { return Ok(()) }
                b.recv_timeout(Duration::from_secs(20)).unwrap_or(Err("мир не ответил вовремя".into()))
            }
            _ => Err("нужен объект JSON".into()),
        };
        let text = match answer { Ok(v) => json!({ "ok": v }), Err(e) => json!({ "error": e }) }.to_string();
        write!(out, "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\n\r\n{text}", text.len())?;
        out.flush()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Link;
    #[test]
    fn talks_only_to_those_who_know_the_key() {
        let key = crate::secret();
        assert!(Door::open(0, "короткий").is_err());
        let d = Arc::new(Door::open(0, &key).unwrap());
        let url = format!("http://{}/forge", d.at);
        let me = d.clone();
        std::thread::spawn(move || for _ in 0..500 {
            for (q, a) in me.calls() { let _ = a.send(if q["op"] == "bad" { Err("нельзя".into()) } else { Ok(json!({ "сказал": q["n"] })) }); }
            std::thread::sleep(Duration::from_millis(5));
        });
        let l = Link::new(&url, &key).unwrap();
        assert_eq!(l.ask(&json!({ "op": "x", "n": 5 })).unwrap()["сказал"], 5);
        assert_eq!(l.ask(&json!({ "op": "bad" })).unwrap_err(), "нельзя");
        assert!(l.ask(&json!([1])).is_err());
        assert!(Link::new(&url, &crate::secret()).unwrap().ask(&json!({})).unwrap_err().contains("ключ"));
        assert!(Link::new("http://example.com/forge", &key).is_err());
        assert!(Link::new("http://127.0.0.1.example.com/forge", &key).is_err());
        assert!(Link::new("http://localhost@example.com/forge", &key).is_err());
    }
}
