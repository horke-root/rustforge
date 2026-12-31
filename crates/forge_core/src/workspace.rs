//! Рабочее место: открытые документы, правки с отменой, поиск по всему проекту и проверка.

use crate::doc::{Doc, Kind, Patch, diff, escape, join};
use crate::project::{self, Collection, Project};
use crate::schema::{Field, Type};
use crate::search::{Hit, Query};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

/// Одна правка. Этот же вид у запросов нейросети и плагинов.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Op {
    Set { file: String, path: String, value: Value },
    Insert { file: String, path: String, at: usize, #[serde(default)] key: String, value: Value },
    Remove { file: String, path: String },
    Rename { file: String, path: String, key: String },
    Shift { file: String, path: String, to: usize },
    /// Новый текст файла целиком: код и шейдеры.
    Text { file: String, text: String },
}
impl Op {
    pub fn set(file: &str, path: &str, value: Value) -> Op {
        Op::Set { file: file.into(), path: path.into(), value }
    }
    pub fn remove(file: &str, path: &str) -> Op {
        Op::Remove { file: file.into(), path: path.into() }
    }
    fn file(&self) -> &str {
        match self {
            Op::Set { file, .. } | Op::Insert { file, .. } | Op::Remove { file, .. } | Op::Rename { file, .. } | Op::Shift { file, .. } | Op::Text { file, .. } => file,
        }
    }
}

enum Body {
    Json(Doc),
    Text(String),
}
impl Body {
    fn text(&self) -> &str {
        match self {
            Body::Json(d) => d.text(),
            Body::Text(t) => t,
        }
    }
    fn patch(&mut self, p: &Patch) -> Result<(), String> {
        match self {
            Body::Json(d) => d.patch(p),
            Body::Text(t) => {
                if t.get(p.at..p.at + p.old.len()) != Some(p.old.as_str()) {
                    return Err("файл изменился".into());
                }
                t.replace_range(p.at..p.at + p.old.len(), &p.new);
                Ok(())
            }
        }
    }
}

struct Open {
    body: Body,
    disk: String,
    time: Option<SystemTime>,
    /// Растёт при каждом изменении: окна узнают, что пора перечитать.
    version: u64,
    /// Кто и в какой версии менял файл последним. Чтение с диска сюда не попадает.
    marks: BTreeMap<String, u64>,
    /// Чьи правки ещё не сохранены.
    hands: BTreeSet<String>,
}
impl Open {
    fn new(body: Body, disk: String, time: Option<SystemTime>, version: u64) -> Open {
        Open { body, disk, time, version, marks: BTreeMap::new(), hands: BTreeSet::new() }
    }
}
/// Автор правок, пришедших с диска: другая программа, Git, второй агент без редактора.
pub const DISK: &str = "другая программа";

struct Step {
    /// Пусто: человек.
    who: String,
    label: String,
    patches: Vec<(String, Patch)>,
    /// Для слияния движений одного ползунка в один шаг отмены.
    single: Option<String>,
    at: Instant,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    pub file: String,
    pub path: String,
    pub what: String,
    pub line: usize,
}

pub struct Workspace {
    pub root: PathBuf,
    pub project: Project,
    pub files: Vec<String>,
    open: BTreeMap<String, Open>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    version: u64,
    /// Файл изменили и здесь, и на диске: решает человек.
    pub conflicts: HashSet<String>,
    /// Кто правит сейчас. Пусто: человек. Нейросеть ставит сюда своё имя на время вызова.
    pub who: String,
}

const MAX_JSON: u64 = 8 << 20;

impl Workspace {
    pub fn open(root: impl Into<PathBuf>) -> Result<Workspace, String> {
        let root = root.into();
        let project = Project::load(&root)?;
        let mut w = Workspace { files: vec![], root, project, open: BTreeMap::new(), undo: vec![], redo: vec![], version: 1, conflicts: HashSet::new(), who: String::new() };
        w.rescan();
        Ok(w)
    }
    pub fn rescan(&mut self) {
        self.files = project::files(&self.root, &self.project.ignore);
    }
    pub fn version(&self) -> u64 {
        self.version
    }

    fn load(&mut self, file: &str) -> Result<&mut Open, String> {
        if !self.open.contains_key(file) {
            let full = project::inside(&self.root, file)?;
            let meta = std::fs::metadata(&full).map_err(|e| format!("{file}: {e}"))?;
            if meta.len() > MAX_JSON {
                return Err(format!("{file}: слишком большой для редактора"));
            }
            let text = std::fs::read_to_string(&full).map_err(|e| format!("{file}: {e}"))?;
            let body = if file.ends_with(".json") { Body::Json(Doc::parse(text.clone()).map_err(|e| format!("{file}: {e}"))?) } else { Body::Text(text.clone()) };
            self.open.insert(file.into(), Open::new(body, text, meta.modified().ok(), self.version));
        }
        Ok(self.open.get_mut(file).unwrap())
    }
    pub fn doc(&mut self, file: &str) -> Result<&Doc, String> {
        match &self.load(file)?.body {
            Body::Json(d) => Ok(d),
            Body::Text(_) => Err(format!("{file}: это не JSON")),
        }
    }
    /// Уже открытый документ, без чтения с диска.
    pub fn peek(&self, file: &str) -> Option<&Doc> {
        match &self.open.get(file)?.body {
            Body::Json(d) => Some(d),
            _ => None,
        }
    }
    pub fn text(&mut self, file: &str) -> Result<String, String> {
        // Испорченный JSON тоже надо уметь открыть: иначе его не починить.
        match self.load(file) {
            Ok(o) => Ok(o.body.text().to_string()),
            Err(e) => std::fs::read_to_string(project::inside(&self.root, file)?).map_err(|_| e),
        }
    }
    pub fn file_version(&self, file: &str) -> u64 {
        self.open.get(file).map_or(0, |o| o.version)
    }
    pub fn dirty(&self, file: &str) -> bool {
        self.open.get(file).is_some_and(|o| o.body.text() != o.disk)
    }
    pub fn dirty_files(&self) -> Vec<String> {
        self.open.iter().filter(|(_, o)| o.body.text() != o.disk).map(|(f, _)| f.clone()).collect()
    }

    // --- Правки ---

    fn apply(&mut self, op: &Op) -> Result<Vec<(String, Patch)>, String> {
        let file = op.file().to_string();
        if let Op::Text { text, .. } = op {
            if let Err(e) = self.load(&file) {
                // Файла нет или он испорчен: текст целиком его создаёт или чинит.
                let full = project::inside(&self.root, &file)?;
                let old = std::fs::read_to_string(&full).unwrap_or_default();
                if full.exists() && old.is_empty() && !e.contains("строка") {
                    return Err(e);
                }
                let body = if file.ends_with(".json") { Body::Json(Doc::parse(text.clone()).map_err(|e| format!("{file}: {e}"))?) } else { Body::Text(text.clone()) };
                self.open.insert(file.clone(), Open::new(body, old, None, self.version + 1));
                if !self.files.contains(&file) {
                    self.files.push(file.clone());
                    self.files.sort();
                }
                return Ok(vec![]);
            }
        }
        let open = self.load(&file)?;
        let patch = match (&mut open.body, op) {
            (b, Op::Text { text, .. }) => {
                let p = diff(b.text(), text);
                b.patch(&p).map_err(|e| format!("{file}: {e}"))?;
                p
            }
            (Body::Json(d), Op::Set { path, value, .. }) => if d.get(path).as_ref() == Some(value) { return Ok(vec![]) } else { d.set(path, value)? },
            (Body::Json(d), Op::Insert { path, at, key, value, .. }) => d.insert(path, *at, key, value)?,
            (Body::Json(d), Op::Remove { path, .. }) => d.remove(path)?,
            (Body::Json(d), Op::Rename { path, key, .. }) => d.rename(path, key)?,
            (Body::Json(d), Op::Shift { path, to, .. }) => d.shift(path, *to)?,
            _ => return Err(format!("{file}: это не JSON")),
        };
        Ok(vec![(file, patch)])
    }

    fn touch(&mut self, file: &str) {
        self.version += 1;
        if let Some(o) = self.open.get_mut(file) {
            o.version = self.version;
            o.marks.insert(self.who.clone(), self.version);
            o.hands.insert(self.who.clone());
        }
        if file == project::FILE && let Some(p) = self.open.get(file).and_then(|o| Project::parse(o.body.text()).ok()) {
            self.project = p;
        }
    }

    /// Выполняет правки одним шагом: или все, или ни одной.
    pub fn edit(&mut self, label: &str, ops: Vec<Op>) -> Result<(), String> {
        let mut patches: Vec<(String, Patch)> = vec![];
        for op in &ops {
            match self.apply(op) {
                Ok(p) => patches.extend(p),
                Err(e) => {
                    for (file, p) in patches.iter().rev() {
                        let back = Patch { at: p.at, old: p.new.clone(), new: p.old.clone() };
                        let _ = self.open.get_mut(file).unwrap().body.patch(&back);
                    }
                    return Err(e);
                }
            }
        }
        for op in &ops {
            self.touch(op.file());
        }
        if patches.is_empty() {
            return Ok(());
        }
        // Протаскивание ползунка или группы предметов: один шаг отмены, а не сотня.
        let single = ops.iter().map(|o| match o { Op::Set { file, path, .. } if !path.ends_with('-') => Some(format!("{file}#{path};")), _ => None }).collect::<Option<String>>();
        self.forget_redo(&ops);
        if let Some(last) = self.undo.last_mut()
            && single.is_some()
            && last.single == single
            && last.who == self.who
            && last.at.elapsed().as_millis() < 700
        {
            last.patches.extend(patches);
            last.at = Instant::now();
            return Ok(());
        }
        let label = if self.who.is_empty() { label.to_string() } else { format!("{}: {label}", self.who) };
        self.undo.push(Step { who: self.who.clone(), label, patches, single, at: Instant::now() });
        if self.undo.len() > 2000 {
            self.undo.remove(0);
        }
        Ok(())
    }

    /// Новая правка отменяет возврат: свой весь, чужой только в тех же файлах.
    fn forget_redo(&mut self, ops: &[Op]) {
        let mut files: HashSet<String> = ops.iter().map(|o| o.file().to_string()).collect();
        loop {
            let (gone, kept): (Vec<Step>, Vec<Step>) = std::mem::take(&mut self.redo).into_iter().partition(|s| s.who == self.who || s.patches.iter().any(|(f, _)| files.contains(f)));
            self.redo = kept;
            if gone.is_empty() { return }
            files.extend(gone.into_iter().flat_map(|s| s.patches).map(|(f, _)| f));
        }
    }
    /// Отмена или возврат только своего шага. Чужую работу поверх него не трогает, а говорит о ней.
    pub fn travel_mine(&mut self, back: bool) -> Result<Option<String>, String> {
        let list = if back { &mut self.undo } else { &mut self.redo };
        let Some(i) = list.iter().rposition(|s| s.who == self.who) else { return Ok(None) };
        for later in &list[i + 1..] {
            if let Some((f, _)) = later.patches.iter().find(|(f, _)| list[i].patches.iter().any(|(mine, _)| mine == f)) {
                let who = if later.who.is_empty() { "человек" } else { &later.who };
                return Err(format!("{f}: после вашей правки его менял {who}. Прочитайте файл и исправьте новой правкой"));
            }
        }
        let step = list.remove(i);
        list.push(step);
        self.travel(back)
    }
    /// Кто, кроме названного, менял файл после этой версии.
    pub fn stranger(&self, file: &str, me: &str, since: u64) -> Option<&str> {
        self.open.get(file)?.marks.iter().filter(|(w, v)| *w != me && **v > since).max_by_key(|(_, v)| **v).map(|(w, _)| w.as_str())
    }
    /// Несохранённые файлы, в которых есть правки этого автора.
    pub fn unsaved_of(&self, who: &str) -> Vec<String> {
        self.open.iter().filter(|(_, o)| o.hands.contains(who) && o.body.text() != o.disk).map(|(f, _)| f.clone()).collect()
    }

    pub fn undo(&mut self) -> Result<Option<String>, String> {
        self.travel(true)
    }
    pub fn redo(&mut self) -> Result<Option<String>, String> {
        self.travel(false)
    }
    fn travel(&mut self, back: bool) -> Result<Option<String>, String> {
        let Some(mut step) = (if back { self.undo.pop() } else { self.redo.pop() }) else { return Ok(None) };
        let list: Vec<_> = if back { step.patches.iter().rev().map(|(f, p)| (f.clone(), Patch { at: p.at, old: p.new.clone(), new: p.old.clone() })).collect() } else { step.patches.clone() };
        for (file, p) in &list {
            self.load(file)?.body.patch(p).map_err(|e| format!("{file}: {e}"))?;
            self.touch(file);
        }
        let label = step.label.clone();
        step.single = None;
        if back { self.redo.push(step) } else { self.undo.push(step) }
        Ok(Some(label))
    }
    pub fn history(&self) -> (Vec<&str>, Vec<&str>) {
        (self.undo.iter().map(|s| s.label.as_str()).collect(), self.redo.iter().rev().map(|s| s.label.as_str()).collect())
    }

    // --- Диск ---

    pub fn save(&mut self, file: &str) -> Result<(), String> {
        let full = project::inside(&self.root, file)?;
        let o = self.open.get_mut(file).ok_or_else(|| format!("{file} не открыт"))?;
        let text = o.body.text().to_string();
        if let Some(dir) = full.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        // Сначала рядом, потом на место: оборванная запись не испортит файл.
        // Имя своё у каждого процесса: двое могут сохранять один файл.
        let temp = full.with_extension(format!("{}.forge-tmp", std::process::id()));
        std::fs::write(&temp, &text).and_then(|_| std::fs::rename(&temp, &full)).map_err(|e| format!("{file}: {e}"))?;
        o.disk = text;
        o.hands.clear();
        o.time = std::fs::metadata(&full).and_then(|m| m.modified()).ok();
        self.conflicts.remove(file);
        Ok(())
    }
    pub fn save_all(&mut self) -> Result<usize, String> {
        let list = self.dirty_files();
        for f in &list {
            self.save(f)?;
        }
        Ok(list.len())
    }
    /// Подхватывает правки, сделанные снаружи: другим редактором, Git, нейросетью.
    pub fn refresh(&mut self) -> Vec<String> {
        let mut changed = vec![];
        for file in self.open.keys().cloned().collect::<Vec<_>>() {
            let Ok(full) = project::inside(&self.root, &file) else { continue };
            let time = std::fs::metadata(&full).and_then(|m| m.modified()).ok();
            let o = self.open.get_mut(&file).unwrap();
            if time.is_none() || time == o.time {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&full) else { continue };
            o.time = time;
            if text == o.disk {
                continue;
            }
            if o.body.text() != o.disk {
                self.conflicts.insert(file);
                continue;
            }
            let body = if file.ends_with(".json") { match Doc::parse(text.clone()) { Ok(d) => Body::Json(d), Err(_) => continue } } else { Body::Text(text.clone()) };
            (o.body, o.disk) = (body, text);
            let me = std::mem::replace(&mut self.who, DISK.into());
            self.touch(&file);
            self.who = me;
            self.open.get_mut(&file).unwrap().hands.clear();
            changed.push(file);
        }
        // Старая отмена для изменённого снаружи файла больше не подходит.
        if !changed.is_empty() {
            let clean = |s: &Step| !s.patches.iter().any(|(f, _)| changed.contains(f));
            self.undo.retain(clean);
            self.redo.retain(clean);
        }
        changed
    }
    /// Бросить свои правки и взять файл с диска.
    pub fn discard(&mut self, file: &str) {
        self.open.remove(file);
        self.conflicts.remove(file);
        self.undo.retain(|s| !s.patches.iter().any(|(f, _)| f == file));
        self.redo.retain(|s| !s.patches.iter().any(|(f, _)| f == file));
        let _ = self.load(file);
        self.touch(file);
    }

    // --- Таблицы ---

    /// Записи таблицы: (id, подпись, путь в файле).
    pub fn rows(&mut self, c: &Collection) -> Vec<(String, String, String)> {
        let Ok(doc) = self.doc(&c.file) else { return vec![] };
        let Some(n) = doc.node(&c.at) else { return vec![] };
        if c.view == "form" {
            return vec![(c.id.clone(), c.title.clone(), c.at.clone())];
        }
        n.items.iter().enumerate().map(|(i, item)| {
            let path = join(&c.at, &if n.kind == Kind::Array { i.to_string() } else { item.key.clone() });
            let of = |k: &str| doc.get(&join(&path, k)).and_then(|v| v.as_str().map(String::from));
            let id = if n.kind == Kind::Object { item.key.clone() } else { of(&c.key).unwrap_or_else(|| i.to_string()) };
            let label = (!c.label.is_empty()).then(|| of(&c.label)).flatten().unwrap_or_else(|| id.clone());
            (id, label, path)
        }).collect()
    }

    /// Описание поля по пути внутри записи: из проекта или угаданное.
    pub fn field(&self, c: &Collection, record: &str, path: &str, v: &Value) -> Field {
        let mut keys = crate::doc::split(path.strip_prefix(record).unwrap_or(path)).into_iter();
        let Some(first) = keys.next() else { return Field { fields: c.fields.clone(), kind: Type::Object, ..Default::default() } };
        let mut f = c.fields.iter().find(|f| f.key == first).cloned();
        for k in keys {
            f = f.and_then(|f| if matches!(f.kind, Type::List | Type::Map) { f.fields.first().cloned() } else { f.field(&k).cloned() });
        }
        f.filter(|f| f.kind != Type::Any).unwrap_or_else(|| Field::infer(&path.rsplit('/').next().unwrap_or("").replace("~1", "/"), v))
    }

    /// Все места, где стоит ссылка на запись.
    pub fn usages(&mut self, table: &str, id: &str) -> Vec<(String, String, bool)> {
        let mut out = vec![];
        for c in self.project.data.clone() {
            for (row, _, path) in self.rows(&c) {
                if c.same == table && row == id { out.push((c.file.clone(), if c.key.is_empty() { path.clone() } else { join(&path, &c.key) }, c.key.is_empty())) }
                let Some(v) = self.doc(&c.file).ok().and_then(|d| d.get(&path)) else { continue };
                for f in &c.fields {
                    if let Some(x) = v.get(&f.key) {
                        refs(f, x, &join(&path, &f.key), &mut |t, value, at, key| if t == table && value == id { out.push((c.file.clone(), at.to_string(), key)) });
                    }
                }
            }
        }
        out
    }

    /// Меняет id записи и все ссылки на неё одним шагом.
    pub fn rename_id(&mut self, table: &str, id: &str, new: &str) -> Result<usize, String> {
        let c = self.project.collection(table).cloned().ok_or(format!("таблицы «{table}» нет"))?;
        let rows = self.rows(&c);
        if new.trim().is_empty() || rows.iter().any(|r| r.0 == new) {
            return Err(format!("id «{new}» пустой или уже занят"));
        }
        let row = rows.iter().find(|r| r.0 == id).ok_or(format!("записи «{id}» нет"))?;
        let place = |file: &str, path: &str, key: bool| if key { Op::Rename { file: file.into(), path: path.into(), key: new.into() } } else { Op::set(file, path, new.into()) };
        let mut uses = self.usages(table, id);
        // Сначала глубокие пути: переименование ключа меняет путь всего, что под ним.
        uses.sort_by_key(|u| std::cmp::Reverse(u.1.matches('/').count()));
        let mut ops: Vec<Op> = uses.iter().map(|(f, p, k)| place(f, p, *k)).collect();
        ops.push(if c.key.is_empty() { place(&c.file, &row.2, true) } else { place(&c.file, &join(&row.2, &c.key), false) });
        let n = uses.len();
        self.edit(&format!("Переименовать {id} → {new}"), ops)?;
        Ok(n)
    }

    // --- Проверка ---

    pub fn validate(&mut self) -> Vec<Problem> {
        let mut out = vec![];
        for f in self.files.clone().iter().filter(|f| f.ends_with(".json")) {
            if let Err(e) = self.doc(f) {
                out.push(Problem { file: f.clone(), path: String::new(), what: e, line: 1 });
            }
        }
        let tables = self.project.data.clone();
        let ids: HashMap<String, HashSet<String>> = tables.iter().map(|c| (c.id.clone(), self.rows(c).into_iter().map(|r| r.0).collect())).collect();
        let names: HashSet<String> = self.files.iter().flat_map(|f| [f.clone(), f.rsplit('/').next().unwrap().rsplit_once('.').map_or(f.clone(), |x| x.0.into())]).collect();
        for c in &tables {
            let mut seen = HashSet::new();
            for (id, _, path) in self.rows(c) {
                let Ok(doc) = self.doc(&c.file) else { continue };
                let v = doc.get(&path).unwrap_or_default();
                let mut bad = vec![];
                if !seen.insert(id.clone()) {
                    bad.push((path.clone(), format!("id «{id}» повторяется")));
                }
                for f in &c.fields {
                    match v.get(&f.key) {
                        Some(x) => check(f, x, &join(&path, &f.key), &ids, &names, &mut bad),
                        None if f.required => bad.push((path.clone(), format!("нет поля «{}»", f.name()))),
                        None => {}
                    }
                }
                out.extend(bad.into_iter().map(|(p, what)| Problem { line: doc.line(&p), file: c.file.clone(), path: p, what: format!("{id}: {what}") }));
            }
        }
        out
    }

    // --- Поиск ---

    pub fn search(&mut self, text: &str, limit: usize) -> Vec<Hit> {
        let q = Query::new(text);
        if q.is_empty() {
            return vec![];
        }
        let mut hits = vec![];
        let files = self.files.clone();
        let tables = self.project.data.clone();
        for c in &tables {
            let s = q.score(&format!("{} {}", c.title, c.id));
            if s > 0 {
                hits.push(Hit { score: s + 60, kind: "table", title: c.title.clone(), detail: c.group.clone(), file: c.file.clone(), path: c.id.clone() });
            }
            for (id, label, path) in self.rows(c) {
                let s = q.score(&format!("{label} {id}"));
                if s > 0 && c.view != "form" {
                    hits.push(Hit { score: s + 40, kind: "data", title: label, detail: format!("{} · {id}", c.title), file: c.file.clone(), path });
                }
            }
        }
        for f in &files {
            let s = q.score(f.rsplit('/').next().unwrap());
            if s > 0 {
                hits.push(Hit { score: s + 20, kind: "file", title: f.rsplit('/').next().unwrap().into(), detail: f.clone(), file: f.clone(), path: String::new() });
            }
        }
        for file in files.iter().filter(|f| f.ends_with(".json")) {
            let own: Vec<_> = tables.iter().filter(|c| c.file == *file).collect();
            let Ok(doc) = self.doc(file) else { continue };
            let scene = file.ends_with(".scene.json") || file.ends_with(".prefab.json");
            doc.leaves(&mut |path, n| {
                if hits.len() > 20_000 {
                    return;
                }
                let key = path.rsplit('/').next().unwrap_or("");
                let keys = crate::doc::split(path);
                let title = own.iter().flat_map(|c| &c.fields).find(|f| f.key == key || keys.contains(&f.key)).map_or("", |f| f.name());
                let raw = doc.text()[n.span.clone()].trim_matches('"');
                let s = match &q.compare {
                    Some((name, sign, x)) => {
                        let fits = raw.parse::<f64>().is_ok_and(|v| match sign { '>' => v > *x, '<' => v < *x, _ => v == *x });
                        if fits { Query::new(name).score(&format!("{title} {key}")) } else { 0 }
                    }
                    None => q.score(&format!("{title} {key} {raw}")),
                };
                if s > 0 {
                    // Чья это запись: имя ближайшего владельца.
                    let owner = keys.iter().scan(String::new(), |p, k| { *p = join(p, k); Some(p.clone()) }).filter_map(|p| ["name", "title", "id"].iter().find_map(|k| doc.get(&join(&p, k))?.as_str().map(String::from))).last();
                    let owner = owner.or_else(|| keys.first().cloned()).unwrap_or_default();
                    let short: String = raw.chars().take(80).collect();
                    hits.push(Hit { score: s, kind: if scene { "entity" } else { "data" }, title: format!("{owner} · {}: {short}", if title.is_empty() { key } else { title }), detail: format!("{file}{path}"), file: file.clone(), path: path.into() });
                }
            });
        }
        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.len().cmp(&b.title.len())));
        hits.truncate(limit);
        hits
    }

    /// Строки кода и текстов с этими словами: (файл, номер строки, строка).
    pub fn grep(&self, text: &str, limit: usize) -> Vec<(String, usize, String)> {
        let low = text.to_lowercase();
        let mut out = vec![];
        if low.trim().len() < 2 {
            return out;
        }
        for f in &self.files {
            let ext = f.rsplit('.').next().unwrap_or("");
            if !["cs", "py", "lua", "rs", "wgsl", "glsl", "frag", "vert", "comp", "md", "txt", "toml", "ps1", "js"].contains(&ext) {
                continue;
            }
            let Ok(body) = std::fs::read_to_string(self.root.join(f)) else { continue };
            for (i, l) in body.lines().enumerate() {
                if l.to_lowercase().contains(&low) {
                    out.push((f.clone(), i + 1, l.trim().chars().take(200).collect()));
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
        }
        out
    }
}

fn refs(f: &Field, v: &Value, at: &str, visit: &mut dyn FnMut(&str, &str, &str, bool)) {
    match (f.kind, v) {
        (Type::Ref, Value::String(s)) => visit(&f.refer, s, at, false),
        (Type::List, Value::Array(a)) => {
            for (i, x) in a.iter().enumerate() {
                if let Some(one) = f.fields.first() { refs(one, x, &format!("{at}/{i}"), visit) }
            }
        }
        (Type::Map, Value::Object(m)) => {
            for (k, x) in m {
                let here = format!("{at}/{}", escape(k));
                if !f.refer.is_empty() { visit(&f.refer, k, &here, true) }
                if let Some(one) = f.fields.first() { refs(one, x, &here, visit) }
            }
        }
        (Type::Object, Value::Object(m)) => {
            for one in &f.fields {
                if let Some(x) = m.get(&one.key) { refs(one, x, &join(at, &one.key), visit) }
            }
        }
        _ => {}
    }
}

fn check(f: &Field, v: &Value, at: &str, ids: &HashMap<String, HashSet<String>>, names: &HashSet<String>, bad: &mut Vec<(String, String)>) {
    if let Some(why) = f.check(v) {
        bad.push((at.into(), format!("{}: {why}", f.name())));
        return;
    }
    if f.kind == Type::Asset && let Some(s) = v.as_str() && !s.is_empty() && !s.contains(':') && !names.contains(s) {
        bad.push((at.into(), format!("{}: файла «{s}» нет", f.name())));
    }
    match (f.kind, v) {
        (Type::List, Value::Array(a)) => for (i, x) in a.iter().enumerate() { if let Some(one) = f.fields.first() { check(one, x, &format!("{at}/{i}"), ids, names, bad) } },
        (Type::Map, Value::Object(m)) => for (k, x) in m { if let Some(one) = f.fields.first() { check(one, x, &format!("{at}/{}", escape(k)), ids, names, bad) } },
        (Type::Object, Value::Object(m)) => for one in &f.fields {
            match m.get(&one.key) {
                Some(x) => check(one, x, &join(at, &one.key), ids, names, bad),
                None if one.required => bad.push((at.into(), format!("{}: нет поля «{}»", f.name(), one.name()))),
                None => {}
            }
        },
        _ => {}
    }
    if matches!(f.kind, Type::Ref | Type::Map) {
        refs(&Field { fields: vec![], ..f.clone() }, v, at, &mut |table, id, p, _| {
            if !id.is_empty() && ids.get(table).is_some_and(|t| !t.contains(id)) { bad.push((p.into(), format!("{}: «{id}» нет в таблице «{table}»", f.name()))) }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene;
    use serde_json::json;

    fn place(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join(project::FILE), r#"{ "format": "forge.project/1", "name": "Проба", "data": [
          { "id": "items", "file": "data/items.json", "title": "Товары", "key": "id", "label": "name", "fields": [ { "key": "price", "title": "Цена", "type": "int", "min": 0, "max": 100 } ] },
          { "id": "ships", "file": "data/ships.json", "title": "Корабли", "key": "id", "label": "name", "fields": [
            { "key": "cost", "title": "Стоимость", "type": "map", "ref": "items", "fields": [ { "type": "int" } ] }, { "key": "ore", "type": "ref", "ref": "items" } ] } ] }"#).unwrap();
        std::fs::write(dir.join("data/items.json"), "[\n  { \"id\": \"iron\", \"name\": \"железо\", \"price\": 4 },\n  { \"id\": \"ice\", \"name\": \"лёд\", \"price\": 500 }\n]\n").unwrap();
        std::fs::write(dir.join("data/ships.json"), "[\n  { \"id\": \"scout\", \"name\": \"разведчик\", \"cost\": { \"iron\": 80, \"gold\": 1 }, \"ore\": \"iron\" }\n]\n").unwrap();
        dir
    }

    #[test]
    fn edit_undo_save_and_outside_changes() {
        let dir = place("edit");
        let mut w = Workspace::open(&dir).unwrap();
        let before = w.text("data/items.json").unwrap();
        for p in 5..9 { w.edit("Цена", vec![Op::set("data/items.json", "/0/price", json!(p))]).unwrap(); }
        assert_eq!(w.history().0.len(), 1, "движения ползунка: один шаг");
        assert!(w.edit("Две правки", vec![Op::set("data/items.json", "/0/price", json!(1)), Op::remove("data/ships.json", "/9")]).is_err());
        assert_eq!(w.doc("data/items.json").unwrap().get("/0/price"), Some(json!(8)), "неудача ничего не меняет");
        assert_eq!(w.undo().unwrap().as_deref(), Some("Цена"));
        assert_eq!(w.text("data/items.json").unwrap(), before);
        w.redo().unwrap();
        assert_eq!(w.save_all().unwrap(), 1);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("data/items.json"), "[]").unwrap();
        assert_eq!(w.refresh(), ["data/items.json"]);
        assert_eq!(w.undo().unwrap(), None);
        for bad in ["../x.json", "C:/x.json", "/etc/passwd", "data/../../x", ""] { assert!(w.edit("взлом", vec![Op::Text { file: bad.into(), text: "x".into() }]).is_err(), "{bad}"); }
        w.edit("Код", vec![Op::Text { file: "a/b.py".into(), text: "x = 1".into() }]).unwrap();
        w.save_all().unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a/b.py")).unwrap(), "x = 1");
    }

    #[test]
    fn authors_do_not_undo_or_miss_each_other() {
        let mut w = Workspace::open(place("authors")).unwrap();
        let (a, b) = ("data/items.json", "data/ships.json");
        let mut set = |w: &mut Workspace, who: &str, f: &str, path: &str, v: Value| { w.who = who.into(); w.edit("правка", vec![Op::set(f, path, v)]).unwrap() };
        let seen = w.version();
        set(&mut w, "А", a, "/0/price", json!(7));
        set(&mut w, "Б", b, "/0/ore", json!("ice"));
        assert_eq!((w.stranger(a, "Б", seen), w.stranger(a, "А", seen)), (Some("А"), None));
        assert_eq!(w.stranger(a, "Б", w.version()), None, "прочитал после правки");
        assert_eq!((w.unsaved_of("А"), w.unsaved_of("Б")), (vec![a.to_string()], vec![b.to_string()]));
        w.who = "А".into();
        assert_eq!(w.travel_mine(true).unwrap().as_deref(), Some("А: правка"));
        assert_eq!(w.doc(b).unwrap().get("/0/ore"), Some(json!("ice")), "чужая правка на месте");
        set(&mut w, "Б", b, "/0/name", json!("р"));
        w.who = "А".into();
        assert!(w.travel_mine(false).unwrap().is_some(), "чужая правка в другом файле не стирает возврат");
        set(&mut w, "Б", a, "/1/price", json!(9));
        w.who = "А".into();
        assert!(w.travel_mine(true).unwrap_err().contains("Б"));
        assert_eq!(w.doc(a).unwrap().get("/0/price"), Some(json!(7)));
        w.who = String::new();
        assert!(w.undo().unwrap().is_some(), "человек отменяет любую последнюю");
    }

    #[test]
    fn search_validate_and_rename_know_the_links() {
        let mut w = Workspace::open(place("find")).unwrap();
        assert_eq!(w.search("разведчик", 5)[0].title, "разведчик");
        assert!(w.search("цена>100", 5).iter().all(|h| h.title.contains("500")) && w.search("цена>100", 5).len() == 1);
        assert_eq!(w.search(";tktpj", 5)[0].title, "железо", "раскладка");
        let bad: Vec<_> = w.validate().into_iter().map(|p| p.what).collect();
        assert!(bad.iter().any(|b| b.contains("«gold» нет")) && bad.iter().any(|b| b.contains("500 вне пределов")) && bad.len() == 2, "{bad:?}");
        assert_eq!(w.rename_id("items", "iron", "ferrum").unwrap(), 2);
        assert_eq!(w.doc("data/ships.json").unwrap().get("/0"), Some(json!({"id": "scout", "name": "разведчик", "cost": {"ferrum": 80, "gold": 1}, "ore": "ferrum"})));
        w.undo().unwrap();
        assert_eq!(w.doc("data/items.json").unwrap().get("/0/id"), Some(json!("iron")));
        assert!(w.rename_id("items", "iron", "ice").is_err());
    }

    #[test]
    fn missing_fields_are_found_inside_nested_objects() {
        let belts: Field = serde_json::from_value(json!({ "key": "belts", "type": "list", "min": 1, "fields": [{ "type": "object", "fields": [{ "key": "ore", "type": "text", "required": true }] }] })).unwrap();
        let look = |v: Value| { let mut bad = vec![]; check(&belts, &v, "/belts", &HashMap::new(), &HashSet::new(), &mut bad); bad };
        assert!(look(json!([{ "ore": "iron" }])).is_empty());
        assert_eq!(look(json!([{ "ore": "iron" }, {}]))[0].0, "/belts/1");
        assert!(look(json!([]))[0].1.contains("не меньше 1"));
    }

    #[test]
    fn scene_edits_and_prefabs() {
        let mut w = Workspace::open(place("scene")).unwrap();
        let f = "s.scene.json";
        w.edit("Сцена", vec![Op::Text { file: f.into(), text: crate::doc::write(&scene::blank(), "", false) }]).unwrap();
        let a = scene::add(&mut w, f, "Ящик", "", json!({"transform": {"position": [1, 2, 3]}})).unwrap();
        let b = scene::add(&mut w, f, "Крышка", &a, json!({})).unwrap();
        assert!(scene::reparent(&mut w, f, &a, &b).is_err(), "круг");
        let copy = scene::duplicate(&mut w, f, &a).unwrap();
        assert_eq!(w.doc(f).unwrap().get("/entities").unwrap().as_array().unwrap().len(), 6);
        scene::remove(&mut w, f, &copy).unwrap();
        assert_eq!(w.doc(f).unwrap().get("/entities").unwrap().as_array().unwrap().len(), 4);

        let prefab = json!({"entities": [{"id": "root", "components": {"mesh": {"shape": "box", "size": 2}}}, {"id": "lamp", "parent": "root", "components": {"light": {}}}]});
        let scene = json!({"entities": [{"id": "x", "prefab": "p", "components": {"mesh": {"size": 5}}}, {"id": "y", "parent": "нет"}, {"id": "l", "prefab": "loop"}]});
        let (all, bad) = scene::expand(&scene, &mut |n| Some(if n == "p" { prefab.clone() } else { json!({"entities": [{"id": "l", "prefab": "loop"}]}) }));
        let x = all.iter().find(|e| e.id == "x").unwrap();
        assert_eq!(x.components["mesh"], json!({"shape": "box", "size": 5}));
        assert_eq!(all.iter().find(|e| e.id == "x/lamp").unwrap().parent.as_deref(), Some("x"));
        assert!(bad.len() >= 2 && all.len() < 20, "{bad:?}");
    }
}
