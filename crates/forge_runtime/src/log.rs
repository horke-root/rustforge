//! Журнал: сообщения движка, скриптов и шейдеров в одном месте. Его читают консоль редактора и нейросеть.
use bevy::log::{BoxedLayer, Level, LogPlugin, tracing, tracing_subscriber::{self, Layer}};
use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Clone, Debug, serde::Serialize)]
pub struct Line {
    pub n: u64,
    /// error, warn, info
    pub level: &'static str,
    pub from: String,
    pub text: String,
    /// Сколько раз подряд повторилось.
    pub times: u32,
}

static LINES: Mutex<(u64, VecDeque<Line>)> = Mutex::new((0, VecDeque::new()));

pub fn push(level: &'static str, from: &str, text: impl Into<String>) {
    let text = text.into();
    let mut g = LINES.lock().unwrap();
    g.0 += 1;
    let n = g.0;
    if let Some(l) = g.1.back_mut() && l.text == text && l.from == from {
        l.times += 1;
        l.n = n;
        return;
    }
    if g.1.len() >= 2000 {
        g.1.pop_front();
    }
    g.1.push_back(Line { n, level, from: from.into(), text, times: 1 });
}
/// Строки новее данного номера.
pub fn since(n: u64) -> Vec<Line> {
    LINES.lock().unwrap().1.iter().filter(|l| l.n > n).cloned().collect()
}
pub fn last() -> u64 {
    LINES.lock().unwrap().0
}
pub fn clear() {
    LINES.lock().unwrap().1.clear();
}

struct Catch;
impl<S: tracing::Subscriber> Layer<S> for Catch {
    fn on_event(&self, e: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        struct Text(String);
        impl tracing::field::Visit for Text {
            fn record_debug(&mut self, f: &tracing::field::Field, v: &dyn std::fmt::Debug) {
                if f.name() == "message" { self.0 = format!("{v:?}{}", self.0) } else if !f.name().starts_with("log.") { self.0 += &format!(" {}={v:?}", f.name()) }
            }
        }
        let level = match *e.metadata().level() { Level::ERROR => "error", Level::WARN => "warn", Level::INFO => "info", _ => return };
        let from = e.metadata().target().split("::").next().unwrap_or("");
        if level == "info" && !from.starts_with("forge") {
            return;
        }
        let mut t = Text(String::new());
        e.record(&mut t);
        push(level, from, t.0);
    }
}
pub fn settings() -> LogPlugin {
    LogPlugin { filter: "wgpu=error,naga=warn,winit=error,bevy_gltf=error,calloop=error,symphonia=error,wgpu_hal=error".into(), custom_layer: |_| Some(Box::new(Catch) as BoxedLayer), ..Default::default() }
}
