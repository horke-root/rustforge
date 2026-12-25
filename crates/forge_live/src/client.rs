//! Клиент: один вопрос, один ответ. Ждёт в стороне, окно редактора не замирает.
use serde_json::Value;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

#[derive(Clone)]
pub struct Link {
    url: String,
    key: String,
    agent: ureq::Agent,
}
/// Сервер на этом же компьютере.
pub fn local(url: &str) -> bool {
    let host = url.split_once("://").map_or(url, |x| x.1).split('/').next().unwrap_or("");
    let name = if let Some(v6) = host.strip_prefix('[') { v6.split(']').next().unwrap_or("") } else { host.rsplit_once(':').map_or(host, |x| x.0) };
    matches!(name, "127.0.0.1" | "localhost" | "::1")
}

impl Link {
    pub fn new(url: &str, key: &str) -> Result<Link, String> {
        if key.trim().is_empty() { return Err("нужен ключ сервера".into()) }
        // Ключ открывает весь сервер: по открытой сети его посылать нельзя.
        if !(url.starts_with("https://") || url.starts_with("http://") && local(url)) { return Err("к чужому компьютеру подключаются только по https://".into()) }
        if url.contains('@') { return Err("в адресе не должно быть имени и пароля".into()) }
        let agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).http_status_as_error(false).max_redirects(0).proxy(None).build().into();
        Ok(Link { url: url.into(), key: key.trim().into(), agent })
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn ask(&self, q: &Value) -> Result<Value, String> {
        let mut r = self.agent.post(&self.url).header("Authorization", &format!("Bearer {}", self.key)).header("Content-Type", "application/json").send(q.to_string()).map_err(|e| format!("сервер не отвечает: {e}"))?;
        match r.status().as_u16() {
            200 => {}
            401 => return Err("сервер не принял ключ".into()),
            404 => return Err("сервер работает, но редактору вход закрыт: у него не задан FORGE_LIVE_KEY".into()),
            n => return Err(format!("сервер ответил кодом {n}")),
        }
        let text = r.body_mut().with_config().limit(64 << 20).read_to_string().map_err(|e| e.to_string())?;
        let mut v: Value = serde_json::from_str(&text).map_err(|e| format!("ответ не похож на {}: {e}", crate::PROTOCOL))?;
        match v["error"].as_str() { Some(e) => Err(e.into()), None => Ok(v["ok"].take()) }
    }
    pub fn send(&self, q: Value) -> Receiver<Result<Value, String>> {
        let (tx, rx) = channel();
        let me = self.clone();
        std::thread::spawn(move || { let _ = tx.send(me.ask(&q)); });
        rx
    }
}
