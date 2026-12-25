//! Языки. Исходный текст в коде и данных русский, он же ключ: `lang/en.json` хранит пары «русский: перевод».
//! Переводит место, которое рисует, а не место, которое составило текст: поэтому сервер один на все языки.
//! `{}` в ключе означает любую вставку. Нет перевода: берётся английский, нет и его: остаётся исходный.
//! Близнец на C#: `engine/Forge.Core/Lang.cs`, общие примеры: `lang/cases.json`.
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// Код и имя языка на нём самом. Показываются те, для которых есть словарь.
pub const KNOWN: [(&str, &str); 6] = [("ru", "Русский"), ("en", "English"), ("uk", "Українська"), ("id", "Bahasa Indonesia"), ("de", "Deutsch"), ("es", "Español")];

struct Template { parts: Vec<String>, to: String, weight: usize }
#[derive(Default)]
struct State { code: String, files: Vec<(String, HashMap<String, String>)>, exact: HashMap<String, String>, templates: Vec<Template>, words: HashMap<String, Vec<String>>, cache: HashMap<String, &'static str>, made: HashMap<String, String> }
static STATE: RwLock<Option<State>> = RwLock::new(None);
/// Быстрый выход: исходный язык ничего не ищет.
static ON: AtomicBool = AtomicBool::new(false);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.write().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(|| {
        let mut s = State { code: "ru".into(), ..Default::default() };
        s.files.push(("en".into(), serde_json::from_str(include_str!("../../../lang/en.json")).unwrap_or_default()));
        s
    }))
}
/// Добавляет словарь: проект кладёт свои рядом с данными. Поздний важнее.
pub fn add(code: &str, json: &str) -> Result<(), String> {
    let d: HashMap<String, String> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    with(|s| { s.files.push((code.into(), d)); s.build() });
    Ok(())
}
pub fn set(code: &str) {
    with(|s| { s.code = code.into(); s.build() });
    ON.store(code != "ru", Ordering::Relaxed);
}
pub fn now() -> String { with(|s| s.code.clone()) }
pub fn all() -> Vec<(&'static str, &'static str)> {
    with(|s| KNOWN.into_iter().filter(|(c, _)| *c == "ru" || s.files.iter().any(|f| f.0 == *c)).collect())
}
/// Язык по системе, пока человек не выбрал сам.
pub fn guess(system: &str) -> &'static str {
    let c = system.get(..2).unwrap_or("").to_lowercase();
    let have = all();
    if let Some(l) = have.iter().find(|l| l.0 == c) { return l.0 }
    if ["uk", "be", "kk"].contains(&c.as_str()) { "ru" } else { "en" }
}

fn cyr(s: &str) -> bool { s.chars().any(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')) }
/// Значки по краям, суть и хвост: «➕ Новая…» даёт «➕ », «Новая», «…».
fn split(s: &str) -> (&str, &str, &str) {
    let body = s.find("##").unwrap_or(s.len());
    let a = s[..body].char_indices().find(|(_, c)| c.is_alphanumeric() || "{(«\"'-+<".contains(*c)).map_or(body, |x| x.0);
    let b = a + s[a..body].trim_end_matches(|c: char| c.is_whitespace() || ":;,.…".contains(c)).len();
    (&s[..a], &s[a..b], &s[b..])
}
fn first(s: &str, up: bool) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| if up { f.to_uppercase().chain(c).collect() } else { f.to_lowercase().chain(c).collect() })
}

impl State {
    fn build(&mut self) {
        (self.exact, self.templates, self.words, self.cache, self.made) = Default::default();
        if self.code == "ru" { return }
        let order = ["en", self.code.as_str()];
        for code in &order[usize::from(self.code == "en")..] {
            for (_, d) in self.files.iter().filter(|f| f.0 == *code) { self.exact.extend(d.iter().map(|(k, v)| (k.clone(), v.clone()))) }
        }
        for (k, v) in self.exact.iter() {
            if k.contains("{}") {
                let parts: Vec<String> = k.split("{}").map(String::from).collect();
                self.templates.push(Template { weight: parts.iter().map(|p| p.chars().filter(|c| c.is_alphabetic()).count()).sum(), parts, to: v.clone() });
            } else {
                let w: String = k.chars().take_while(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
                if !w.is_empty() { self.words.entry(w).or_default().push(k.clone()) }
            }
        }
        self.templates.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.parts.cmp(&b.parts)));
        for l in self.words.values_mut() { l.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b))) }
    }
    fn find(&self, s: &str) -> Option<String> {
        if let Some(v) = self.exact.get(s) { return Some(v.clone()) }
        let up = s.chars().next()?.is_uppercase();
        self.exact.get(&first(s, !up)).map(|v| first(v, up))
    }
    fn fill(&self, t: &Template, s: &str, deep: u8) -> Option<String> {
        let (head, tail) = (t.parts.first()?, t.parts.last()?);
        if s.len() < head.len() + tail.len() || !s.starts_with(head.as_str()) || !s.ends_with(tail.as_str()) { return None }
        let (mut rest, mut got) = (&s[head.len()..s.len() - tail.len()], vec![]);
        for p in &t.parts[1..t.parts.len() - 1] {
            let i = if p.is_empty() { rest.chars().next().map_or(0, char::len_utf8) } else { rest.find(p.as_str())? };
            got.push(self.say(&rest[..i], deep + 1));
            rest = &rest[i + p.len()..];
        }
        got.push(self.say(rest, deep + 1));
        let (mut out, mut n, mut to) = (String::new(), 0, t.to.as_str());
        while let Some(a) = to.find('{') {
            let Some(b) = to[a..].find('}').map(|b| a + b) else { break };
            out += &to[..a];
            let id = &to[a + 1..b];
            let i = if id.is_empty() { n += 1; Some(n - 1) } else { id.parse().ok() };
            match i.and_then(|i: usize| got.get(i)) { Some(v) => out += v, None => out += &to[a..=b] }
            to = &to[b + 1..];
        }
        Some(out + to)
    }
    fn say(&self, s: &str, deep: u8) -> String {
        if deep > 4 || !cyr(s) { return s.into() }
        let (a, core, b) = split(s);
        if let Some(v) = self.find(core) { return format!("{a}{v}{b}") }
        if let Some(v) = self.templates.iter().find_map(|t| self.fill(t, core, deep)) { return format!("{a}{v}{b}") }
        if s.contains('\n') { return s.split('\n').map(|l| self.say(l, deep + 1)).collect::<Vec<_>>().join("\n") }
        self.pieces(s)
    }
    /// Текст, склеенный программой: переводим знакомые куски, остальное не трогаем.
    fn pieces(&self, s: &str) -> String {
        let (mut out, mut i, mut before) = (String::new(), 0, ' ');
        while let Some(c) = s[i..].chars().next() {
            if c.is_alphanumeric() && !before.is_alphanumeric() {
                let end = |n: usize| !s[n..].starts_with(char::is_alphanumeric);
                let w: String = s[i..].chars().take_while(|c| c.is_alphanumeric()).collect();
                // «с» и «ч» переводятся только после числа: иначе это предлог.
                let number = out.trim_end().ends_with(|c: char| c.is_ascii_digit());
                let hit = self.words.get(&w.to_lowercase()).and_then(|l| l.iter().find(|k| {
                    let own = s[i..].starts_with(k.as_str()) || s[i..].starts_with(&first(k, c.is_uppercase()));
                    own && end(i + k.len()) && (k.chars().count() > 2 || number)
                }));
                if let Some(k) = hit {
                    out += &self.find(&s[i..i + k.len()]).unwrap_or_default();
                    i += k.len();
                } else { out += &w; i += w.len() }
                before = 'x';
                continue;
            }
            out.push(c);
            before = c;
            i += c.len_utf8();
        }
        out
    }
}

/// Перевод готового текста: числа и имена уже внутри.
pub fn tr(s: &str) -> Cow<'_, str> {
    if !ON.load(Ordering::Relaxed) || !cyr(s) { return s.into() }
    if let Some(v) = STATE.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|g| g.made.get(s).cloned()) { return v.into() }
    with(|g| {
        let v = g.say(s, 0);
        // Надписей с меняющимися числами бесконечно много: переполнилась память, начинаем заново.
        if g.made.len() > 20_000 { g.made.clear() }
        g.made.insert(s.into(), v.clone());
        v.into()
    })
}
fn keep(s: &str, v: String) -> &'static str {
    with(|g| *g.cache.entry(s.into()).or_insert_with(|| Box::leak(v.into_boxed_str())))
}
/// Перевод надписи из кода.
pub fn tl(s: &'static str) -> &'static str {
    if !ON.load(Ordering::Relaxed) { return s }
    if let Some(v) = STATE.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|g| g.cache.get(s).copied()) { return v }
    match tr(s) { Cow::Borrowed(v) => v, Cow::Owned(v) => keep(s, v) }
}
/// То же для составленной строки.
pub fn say(s: impl AsRef<str>) -> String { tr(s.as_ref()).into_owned() }

/// format! с переводом.
#[macro_export]
macro_rules! tf {
    ($($x:tt)*) => { $crate::lang::say(format!($($x)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_answers_as_the_twin_in_csharp() {
        let c: serde_json::Value = serde_json::from_str(include_str!("../../../lang/cases.json")).unwrap();
        let mut s = State { code: "en".into(), files: vec![("en".into(), serde_json::from_value(c["dict"].clone()).unwrap())], ..Default::default() };
        s.build();
        for x in c["cases"].as_array().unwrap() { assert_eq!(s.say(x[0].as_str().unwrap(), 0), x[1].as_str().unwrap(), "{}", x[0]) }
    }
    #[test]
    fn language_is_guessed_and_missing_words_fall_back_to_english() {
        assert_eq!((guess("ru-RU"), guess("uk-UA"), guess("de-DE"), guess("")), ("ru", "ru", "en", "en"));
        let file = |c: &str, k: &str, v: &str| (c.to_string(), HashMap::from([(k.to_string(), v.to_string())]));
        let mut s = State { code: "uk".into(), files: vec![file("en", "Файл", "File"), file("en", "Вид", "View"), file("uk", "Файл", "Файл!")], ..Default::default() };
        s.build();
        assert_eq!((s.say("Файл", 0), s.say("Вид", 0)), ("Файл!".into(), "View".into()));
    }
}
