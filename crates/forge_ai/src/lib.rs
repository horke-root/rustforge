//! Модели для игр. Игра задаёт вопрос и продолжает работать, ответ забирает потом.
//!
//! Подходит любой сервер с OpenAI-совместимым входом: LM Studio, llama.cpp, Ollama, vLLM, облака.
//! Свою модель можно подключить трейтом `Model`, не меняя остального.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Turn {
    pub role: String,
    pub content: String,
}
impl Turn {
    pub fn new(role: &str, content: impl Into<String>) -> Turn {
        Turn { role: role.into(), content: content.into() }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub turns: Vec<Turn>,
    /// JSON Schema: модель обязана ответить по ней.
    pub schema: Option<Value>,
    pub max_tokens: u32,
    pub temperature: f32,
}

pub trait Model: Send + Sync {
    fn ask(&self, a: &Ask) -> Result<String, String>;
    /// Адрес и тело запроса, если модель отвечает по сети: в браузере ждать ответа нельзя, запрос шлёт он сам.
    fn request(&self, _a: &Ask) -> Option<(String, String)> {
        None
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Remote {
    pub url: String,
    pub model: String,
    /// Имя переменной среды с ключом. Сам ключ в проект не пишут.
    pub key_env: String,
    pub timeout: u64,
}
impl Default for Remote {
    fn default() -> Self {
        Remote { url: "http://127.0.0.1:1234/v1".into(), model: String::new(), key_env: String::new(), timeout: 60 }
    }
}
impl Remote {
    fn body(&self, a: &Ask) -> (String, String) {
        let mut body = json!({ "messages": a.turns, "max_tokens": a.max_tokens.max(1), "temperature": a.temperature });
        if !self.model.is_empty() {
            body["model"] = json!(self.model);
        }
        if let Some(s) = &a.schema {
            body["response_format"] = json!({ "type": "json_schema", "json_schema": { "name": "answer", "strict": true, "schema": s } });
        }
        (format!("{}/chat/completions", self.url.trim_end_matches('/')), body.to_string())
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn agent(&self, seconds: u64) -> ureq::Agent {
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(seconds))).http_status_as_error(false).build().into()
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn key(&self) -> Result<Option<String>, String> {
        if self.key_env.is_empty() {
            return Ok(None);
        }
        // Ключ по открытому каналу уходит только на свой компьютер.
        let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|h| self.url.strip_prefix(h).is_some_and(|r| r.is_empty() || r.starts_with([':', '/'])));
        if !local && !self.url.starts_with("https://") {
            return Err("ключ можно отправлять только по https".into());
        }
        std::env::var(&self.key_env).map(Some).map_err(|_| format!("нет переменной среды {}", self.key_env))
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn models(&self) -> Result<Vec<String>, String> {
        let mut r = self.agent(3).get(format!("{}/models", self.url.trim_end_matches('/')));
        if let Some(k) = self.key()? {
            r = r.header("Authorization", format!("Bearer {k}"));
        }
        let v: Value = serde_json::from_reader(r.call().map_err(|e| e.to_string())?.into_body().into_reader()).map_err(|e| e.to_string())?;
        Ok(v["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(Into::into)).collect())
    }
}
fn answer(text: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(text).map_err(|_| "ответ не похож на JSON".to_string())?;
    let content = v["choices"][0]["message"]["content"].as_str().ok_or("в ответе нет текста")?;
    // Размышления модели игроку не нужны.
    Ok(content.rsplit("</think>").next().unwrap_or(content).trim().to_string())
}
impl Model for Remote {
    #[cfg(not(target_arch = "wasm32"))]
    fn ask(&self, a: &Ask) -> Result<String, String> {
        let (url, body) = self.body(a);
        let mut r = self.agent(self.timeout).post(url).header("Content-Type", "application/json");
        if let Some(k) = self.key()? {
            r = r.header("Authorization", format!("Bearer {k}"));
        }
        let got = r.send(body).map_err(|e| e.to_string())?;
        let status = got.status();
        let text = got.into_body().with_config().limit(4 << 20).read_to_string().map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("сервер ответил {status}: {}", text.chars().take(200).collect::<String>()));
        }
        answer(&text)
    }
    #[cfg(target_arch = "wasm32")]
    fn ask(&self, _: &Ask) -> Result<String, String> {
        Err("в браузере модель отвечает через request".into())
    }
    /// Ключа здесь нет намеренно: в браузере его увидел бы каждый игрок. Облачную модель прячут за своим сервером.
    fn request(&self, a: &Ask) -> Option<(String, String)> {
        Some(self.body(a))
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::prelude::*;
    #[wasm_bindgen(inline_js = "export async function forge_post(url, body, ms) { const r = await fetch(url, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body, signal: AbortSignal.timeout(ms) }); const t = await r.text(); if (!r.ok) throw new Error(r.status + ': ' + t.slice(0, 200)); return t; }")]
    extern "C" {
        #[wasm_bindgen(catch)]
        pub async fn forge_post(url: &str, body: &str, ms: u32) -> Result<JsValue, JsValue>;
    }
}

struct Job {
    id: u64,
    order: i32,
    model: Arc<dyn Model>,
    ask: Ask,
}

pub struct Answer {
    pub id: u64,
    pub result: Result<String, String>,
}

type Queue = Arc<(Mutex<(Vec<Job>, bool)>, Condvar)>;

/// Очередь к моделям. Несколько запросов сразу, важные вперёд, лишние отбрасываются.
pub struct Desk {
    queue: Queue,
    answers: Mutex<Receiver<Answer>>,
    #[cfg(target_arch = "wasm32")]
    out: Sender<Answer>,
    next: u64,
    pub limit: usize,
    pub models: BTreeMap<String, Arc<dyn Model>>,
}

impl Desk {
    pub fn new(parallel: usize) -> Desk {
        let queue: Queue = Arc::new((Mutex::new((vec![], false)), Condvar::new()));
        let (tx, rx) = channel();
        for i in 0..parallel.clamp(1, 16) {
            let (q, tx): (Queue, Sender<Answer>) = (queue.clone(), tx.clone());
            let _ = std::thread::Builder::new().name(format!("ai-{i}")).spawn(move || {
                loop {
                    let mut g = q.0.lock().unwrap();
                    while g.0.is_empty() && !g.1 {
                        g = q.1.wait(g).unwrap();
                    }
                    if g.1 {
                        return;
                    }
                    let best = (0..g.0.len()).max_by_key(|i| (g.0[*i].order, std::cmp::Reverse(g.0[*i].id))).unwrap();
                    let j = g.0.remove(best);
                    drop(g);
                    if tx.send(Answer { id: j.id, result: j.model.ask(&j.ask) }).is_err() {
                        return;
                    }
                }
            });
        }
        Desk {
            #[cfg(target_arch = "wasm32")]
            out: tx,
            queue, answers: Mutex::new(rx), next: 0, limit: 256, models: BTreeMap::new() }
    }
    /// Ставит вопрос в очередь. order больше: ответ раньше.
    pub fn ask(&mut self, model: &str, ask: Ask, order: i32) -> Result<u64, String> {
        let m = self.models.get(model).or_else(|| self.models.values().next()).cloned().ok_or("модель не подключена")?;
        #[cfg(target_arch = "wasm32")]
        {
            let _ = order;
            self.next += 1;
            let (id, to, out) = (self.next, m.request(&ask), self.out.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let result = match to {
                    Some((url, body)) => match web::forge_post(&url, &body, 120_000).await { Ok(t) => answer(&t.as_string().unwrap_or_default()), Err(e) => Err(format!("{e:?}")) },
                    None => m.ask(&ask),
                };
                let _ = out.send(Answer { id, result });
            });
            return Ok(id);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
        let mut g = self.queue.0.lock().unwrap();
        if g.0.len() >= self.limit {
            return Err("очередь к модели полна".into());
        }
        self.next += 1;
        g.0.push(Job { id: self.next, order, model: m, ask });
        self.queue.1.notify_one();
        Ok(self.next)
        }
    }
    pub fn poll(&self) -> Vec<Answer> {
        self.answers.lock().unwrap().try_iter().collect()
    }
    pub fn waiting(&self) -> usize {
        self.queue.0.lock().unwrap().0.len()
    }
}
impl Drop for Desk {
    fn drop(&mut self) {
        self.queue.0.lock().unwrap().1 = true;
        self.queue.1.notify_all();
    }
}

/// Своя модель без чужих программ-оболочек: запускает llama-server из llama.cpp (MIT).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Local {
    pub program: String,
    pub file: String,
    pub port: u16,
    /// Слои на видеокарте: 0 только процессор, 99 вся модель на видеокарте.
    pub gpu_layers: u32,
    pub context: u32,
    pub threads: u32,
}
pub struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Local {
    pub fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = ["--host", "127.0.0.1", "-m", &self.file, "--port", &self.port.to_string(), "-ngl", &self.gpu_layers.to_string(), "-c", &self.context.max(1024).to_string()].map(String::from).to_vec();
        if self.threads > 0 {
            a.extend(["-t".into(), self.threads.to_string()]);
        }
        a
    }
    pub fn start(&self) -> Result<(Running, Remote), String> {
        let child = Command::new(if self.program.is_empty() { "llama-server" } else { &self.program }).args(self.args()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("llama-server не запустился: {e}"))?;
        Ok((Running(child), Remote { url: format!("http://127.0.0.1:{}/v1", self.port), ..Default::default() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::time::Instant;

    struct Slow;
    impl Model for Slow {
        fn ask(&self, a: &Ask) -> Result<String, String> {
            std::thread::sleep(Duration::from_millis(60));
            Ok(a.turns[0].content.to_uppercase())
        }
    }

    #[test]
    fn game_does_not_wait_and_important_goes_first() {
        let mut d = Desk::new(1);
        assert!(d.ask("", Ask::default(), 0).is_err());
        d.models.insert("своя".into(), Arc::new(Slow));
        let t = Instant::now();
        let ask = |s: &str| Ask { turns: vec![Turn::new("user", s)], ..Default::default() };
        let first = d.ask("своя", ask("a"), 0).unwrap();
        std::thread::sleep(Duration::from_millis(15));
        let low = d.ask("своя", ask("b"), 0).unwrap();
        let high = d.ask("своя", ask("c"), 5).unwrap();
        assert!(t.elapsed() < Duration::from_millis(50), "вопрос не держит игру");
        let mut got = vec![];
        while got.len() < 3 && t.elapsed().as_secs() < 5 { got.extend(d.poll()); std::thread::sleep(Duration::from_millis(5)); }
        assert_eq!(got.iter().map(|a| a.id).collect::<Vec<_>>(), [first, high, low]);
        assert_eq!(got[1].result.as_deref(), Ok("C"));
    }

    #[test]
    fn speaks_the_openai_protocol() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", l.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (mut all, mut b) = (vec![], [0; 4096]);
            while !String::from_utf8_lossy(&all).contains("json_schema\"") { let n = s.read(&mut b).unwrap(); if n == 0 { break } all.extend(&b[..n]); }
            let body = r#"{"choices":[{"message":{"content":"<think>хм</think> {\"ok\":true}"}}]}"#;
            write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            String::from_utf8_lossy(&all).into_owned()
        });
        let r = Remote { url, model: "m".into(), timeout: 5, ..Default::default() };
        let a = r.ask(&Ask { turns: vec![Turn::new("user", "привет")], schema: Some(json!({"type": "object"})), max_tokens: 9, temperature: 0.0 });
        assert_eq!(a.as_deref(), Ok("{\"ok\":true}"));
        assert!(server.join().unwrap().starts_with("POST /v1/chat/completions"));
        let leak = Remote { url: "http://127.0.0.1.evil.example/v1".into(), key_env: "PATH".into(), ..Default::default() };
        assert!(leak.ask(&Ask::default()).unwrap_err().contains("https"));
    }
}
