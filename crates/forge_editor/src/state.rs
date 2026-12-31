//! Состояние редактора: проект, выбор, вкладки, команды. Рисованием занимаются другие файлы.
use forge_core::{lang::tl, tf};
use crate::fields::{Go, Names};
use crate::theme::Skin;
use bevy::prelude::{Entity, Handle, Image, Resource};
use bevy_egui::egui;
use egui_dock::{DockState, NodeIndex};
use forge_core::{Field, Op, Problem, Workspace, scene};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Tab {
    Hierarchy,
    Inspector,
    Assets,
    Scene,
    Game,
    /// Все таблицы игры одним списком.
    Data,
    Table(String),
    Search,
    Console,
    Problems,
    Profiler,
    Debugger,
    History,
    Git,
    Run,
    /// Живой сервер игры.
    Server,
    Economy,
    /// Готовая игра для разных систем.
    Build,
    Settings,
    Help,
    Code(String),
    Graph(String),
    /// Любой JSON полями, без описания.
    Json(String),
    Plugin(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Pick {
    #[default]
    None,
    Entities(Vec<String>),
    Record(String, String),
    File(String),
    /// Сущность, которую создала игра: её нет в файле.
    Live(Entity),
}

/// Настройки человека, общие для всех проектов.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub skin: Skin,
    pub scale: f32,
    /// Код языка. Пустой в старом файле: человек уже работал на русском.
    pub lang: String,
    pub recent: Vec<String>,
    pub snap: [f32; 3],
    pub grid: bool,
    pub spaces: BTreeMap<String, DockState<Tab>>,
}
impl Default for Prefs {
    fn default() -> Self {
        Prefs { skin: Skin::Dark, scale: 1.0, lang: String::new(), recent: vec![], snap: [0.5, 15.0, 0.1], grid: true, spaces: BTreeMap::new() }
    }
}
/// Словари проекта: папка `lang` или та, что названа в settings.lang. Файл `en.json` переводит названия таблиц, полей и записей.
fn languages(root: &Path) {
    let Ok(p) = forge_core::Project::load(root) else { return };
    let dir = root.join(p.settings.get("lang").and_then(Value::as_str).unwrap_or("lang"));
    for (code, _) in forge_core::lang::KNOWN {
        if let Ok(t) = std::fs::read_to_string(dir.join(format!("{code}.json"))) && let Err(e) = forge_core::lang::add(code, &t) { forge_runtime::log::push("error", "lang", format!("{code}.json: {e}")) }
    }
}
fn prefs_file() -> Option<PathBuf> {
    let home = std::env::var_os("FORGE_HOME").or_else(|| std::env::var_os("USERPROFILE")).or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".forge").join("prefs.json"))
}
impl Prefs {
    pub fn load() -> Prefs {
        let old: Option<Prefs> = prefs_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok());
        let system = || if old.is_some() { "ru" } else { forge_core::lang::guess(&sys_locale::get_locale().unwrap_or_default()) };
        let lang = old.as_ref().map(|p| p.lang.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| system().into());
        Prefs { lang, ..old.unwrap_or_default() }
    }
    pub fn save(&self) {
        if let Some(f) = prefs_file() {
            let _ = std::fs::create_dir_all(f.parent().unwrap());
            let _ = std::fs::write(f, serde_json::to_string_pretty(self).unwrap_or_default());
        }
    }
}

/// Что было открыто в этом проекте.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Session {
    scene: String,
    dock: Option<DockState<Tab>>,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tool {
    #[default]
    Move,
    Turn,
    Scale,
}

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub text: String,
    pub pick: usize,
}

#[derive(Default, Clone)]
pub struct TableView {
    pub filter: String,
    pub sort: Option<(String, bool)>,
    pub view: String,
    pub marked: HashSet<String>,
    pub pan: egui::Vec2,
    pub zoom: f32,
    pub link: Option<String>,
    pub math: String,
}
#[derive(Default, Clone)]
pub struct CodeView {
    pub line: Option<usize>,
    pub find: String,
    pub finding: bool,
}
#[derive(Default, Clone)]
pub struct GraphView {
    pub pan: egui::Vec2,
    pub picked: HashSet<String>,
    /// Протягиваемая связь: узел, гнездо, выход ли это.
    pub wire: Option<(String, String, bool)>,
    pub menu: Option<egui::Pos2>,
    pub find: String,
}

#[derive(Resource)]
pub struct Ed {
    pub ws: Workspace,
    pub prefs: Prefs,
    pub dock: DockState<Tab>,
    pub want: Vec<Tab>,
    pub pick: Pick,
    pub scene: String,
    pub note: Option<(String, bool, Instant)>,
    pub palette: Palette,
    pub tool: Tool,
    pub local: bool,

    pub scene_image: Handle<Image>,
    pub game_image: Handle<Image>,
    /// Размеры панелей в точках экрана. Ноль: панель скрыта, рисовать её незачем.
    pub scene_size: [u32; 2],
    pub game_size: [u32; 2],
    pub game_focus: bool,
    pub game_rect: Option<egui::Rect>,
    pub aspect: usize,

    pub seen: u64,
    pub shown: Vec<scene::Entity>,
    /// Вместо сцены показана запись таблицы, её собрал плагин.
    pub preview: Option<(String, String, Vec<scene::Entity>)>,
    pub want_preview: bool,
    pub frame: Option<Instant>,
    pub framed: (String, String),

    pub tables: HashMap<String, TableView>,
    pub codes: HashMap<String, CodeView>,
    pub graphs: HashMap<String, GraphView>,
    pub filters: HashMap<&'static str, String>,
    pub points: HashMap<String, Vec<u32>>,
    pub problems: Vec<Problem>,
    pub problems_at: u64,
    names: Option<(u64, Arc<Names>)>,
    pub found: (String, u64, Vec<forge_core::Hit>, Vec<(String, usize, String)>),
    pub git: crate::panels::Git,
    pub run: crate::run::Runner,
    pub build: crate::build::State,
    pub live: crate::live::Live,
    pub economy: crate::economy::State,
    pub plugins: crate::plugins::Plugins,
    pub frames: std::collections::VecDeque<f32>,
    pub awake: Instant,
    pub busy: Option<String>,
    pub closing: bool,
    pub quit: bool,
    /// Открыто одно меню (`--menu build`), а не весь редактор: другие вкладки не открываются, расположение окон не запоминается.
    pub only: bool,
    pub params: HashMap<String, (std::time::SystemTime, Vec<Field>)>,
}

pub fn dock(space: &str) -> DockState<Tab> {
    let mut d = match space {
        "Данные" => DockState::new(vec![Tab::Data, Tab::Scene, Tab::Game]),
        "Сервер" => DockState::new(vec![Tab::Economy, Tab::Server, Tab::Data, Tab::Game]),
        _ => DockState::new(vec![Tab::Scene, Tab::Game, Tab::Data]),
    };
    let t = d.main_surface_mut();
    let half = |x: f32| x;
    let [mid, _] = t.split_right(NodeIndex::root(), half(if space == "Сервер" { 0.8 } else if space == "Данные" { 0.68 } else { 0.78 }), vec![Tab::Inspector]);
    let low = match space {
        "Сервер" => vec![Tab::Run, Tab::Console, Tab::Problems],
        "Отладка" => vec![Tab::Debugger, Tab::Console, Tab::Profiler, Tab::Problems],
        _ => vec![Tab::Assets, Tab::Console, Tab::Problems, Tab::Search, Tab::Profiler, Tab::Git, Tab::Run],
    };
    let [mid, _] = t.split_below(mid, half(if space == "Сервер" { 0.82 } else if space == "Данные" { 0.76 } else { 0.7 }), low);
    if !matches!(space, "Данные" | "Сервер") { t.split_left(mid, half(0.21), vec![Tab::Hierarchy]); }
    d
}
pub const SPACES: [&str; 4] = ["Сцена", "Данные", "Сервер", "Отладка"];

impl Ed {
    pub fn new(root: &Path, scene_image: Handle<Image>, game_image: Handle<Image>) -> Result<Ed, String> {
        let mut prefs = Prefs::load();
        let me = root.to_string_lossy().to_string();
        prefs.recent.retain(|r| *r != me && Path::new(r).join(forge_core::project::FILE).exists());
        prefs.recent.insert(0, me);
        prefs.recent.truncate(12);
        prefs.save();
        Ed::with(root, scene_image, game_image, prefs)
    }
    /// То же, но настройки человека уже прочитаны: личные файлы не трогает.
    pub fn with(root: &Path, scene_image: Handle<Image>, game_image: Handle<Image>, prefs: Prefs) -> Result<Ed, String> {
        let ws = Workspace::open(root)?;
        languages(root);
        let old: Session = std::fs::read_to_string(root.join(".forge/session.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let scene = if ws.files.contains(&old.scene) { old.scene } else { ws.project.main.clone() };
        let start = if ws.project.main.is_empty() && !ws.project.data.is_empty() { tl("Данные") } else { tl("Сцена") };
        Ok(Ed {
            scene, prefs, dock: old.dock.unwrap_or_else(|| dock(start)), want: vec![], pick: Pick::None, note: None, palette: Palette::default(), tool: Tool::Move, local: false,
            scene_image, game_image, scene_size: [0, 0], game_size: [0, 0], game_focus: false, game_rect: None, aspect: 0,
            seen: 0, shown: vec![], preview: None, want_preview: false, frame: None, framed: Default::default(), tables: HashMap::new(), codes: HashMap::new(), graphs: HashMap::new(), filters: HashMap::new(), build: Default::default(), live: Default::default(), economy: Default::default(), points: HashMap::new(),
            problems: vec![], problems_at: 0, names: None, found: Default::default(), git: Default::default(), run: Default::default(), plugins: crate::plugins::Plugins::default(), frames: Default::default(),
            awake: Instant::now(), busy: None, closing: false, quit: false, only: false, params: HashMap::new(), ws,
        })
    }
    /// Оставляет от редактора одно меню и вывод запусков. Сцену не грузит.
    pub fn menu(&mut self, name: &str) -> Result<(), String> {
        let t = match name { "build" => Tab::Build, x => return Err(tf!("меню «{x}» нет, есть: build")) };
        self.dock = DockState::new(vec![t]);
        self.dock.main_surface_mut().split_below(NodeIndex::root(), 0.7, vec![Tab::Run]);
        (self.only, self.scene, self.pick) = (true, String::new(), Pick::None);
        Ok(())
    }
    pub fn remember(&self) {
        if self.only { return }
        let dir = self.ws.root.join(".forge");
        let _ = std::fs::create_dir_all(&dir);
        // Рабочие файлы редактора в Git не нужны.
        let _ = std::fs::write(dir.join(".gitignore"), "*\n");
        let s = Session { scene: self.scene.clone(), dock: Some(self.dock.clone()) };
        let _ = std::fs::write(dir.join("session.json"), serde_json::to_string(&s).unwrap_or_default());
        self.prefs.save();
    }
    pub fn say(&mut self, text: impl Into<String>) {
        self.note = Some((text.into(), false, Instant::now()));
    }
    pub fn fail(&mut self, text: impl Into<String>) {
        let t = text.into();
        forge_runtime::log::push("error", tl("редактор"), t.clone());
        self.note = Some((t, true, Instant::now()));
    }
    pub fn check<T>(&mut self, r: Result<T, String>) -> Option<T> {
        match r { Ok(v) => Some(v), Err(e) => { self.fail(e); None } }
    }
    pub fn edit(&mut self, label: &str, ops: Vec<Op>) -> bool {
        if ops.is_empty() { return true }
        let r = self.ws.edit(label, ops);
        self.check(r).is_some()
    }

    pub fn names(&mut self) -> Arc<Names> {
        let v = self.ws.version();
        if let Some((n, x)) = &self.names && *n == v && x.files.len() == self.ws.files.len() {
            return x.clone();
        }
        let refs = self.ws.project.data.clone().iter().map(|c| (c.id.clone(), self.ws.rows(c).into_iter().map(|r| (r.0, r.1)).collect())).collect();
        let n = Arc::new(Names { refs, files: self.ws.files.clone() });
        self.names = Some((v, n.clone()));
        n
    }
    pub fn check_all(&mut self) {
        if self.problems_at != self.ws.version() {
            self.problems = self.ws.validate();
            self.problems_at = self.ws.version();
        }
    }

    // --- Вкладки ---

    pub fn open(&mut self, tab: Tab) {
        self.want.push(tab);
    }
    /// Открывает ожидающие вкладки. Вызывается, когда окна не рисуются.
    pub fn settle(&mut self) {
        for tab in std::mem::take(&mut self.want) {
            if let Some(p) = self.dock.find_tab(&tab) {
                let _ = self.dock.set_active_tab(p);
                self.dock.set_focused_node_and_surface(p.node_path());
                continue;
            }
            if self.only { continue }
            // Документы встают к сцене, служебные окна вниз.
            let low = matches!(tab, Tab::Assets | Tab::Console | Tab::Problems | Tab::Search | Tab::Profiler | Tab::Debugger | Tab::Git | Tab::Run | Tab::History);
            let near = |t: &Tab| if low { matches!(t, Tab::Console | Tab::Assets | Tab::Problems) } else { matches!(t, Tab::Scene | Tab::Game | Tab::Data | Tab::Table(_) | Tab::Code(_)) };
            if let Some(p) = self.dock.find_tab_from(near) {
                self.dock.set_focused_node_and_surface(p.node_path());
            }
            self.dock.push_to_focused_leaf(tab);
        }
    }

    pub fn go(&mut self, go: Go) {
        match go {
            Go::Record(t, id) => { self.open(Tab::Table(t.clone())); self.pick = Pick::Record(t, id) }
            Go::File(f) => self.open_file(&f, None),
            Go::Find(s) => { self.filters.insert("search", s); self.open(Tab::Search) }
        }
    }
    pub fn open_scene(&mut self, file: &str) {
        self.scene = file.into();
        self.pick = Pick::None;
        self.preview = None;
        self.seen = 0;
        self.open(Tab::Scene);
    }
    pub fn open_file(&mut self, file: &str, line: Option<usize>) {
        if file.ends_with(".scene.json") || file.ends_with(".prefab.json") {
            self.open_scene(file);
        } else if file.ends_with(".graph.json") || forge_runtime::visual_shader::is(file) {
            self.open(Tab::Graph(file.into()));
        } else if file == forge_core::project::FILE {
            self.open(Tab::Settings);
        } else if let Some(c) = self.ws.project.data.iter().find(|c| c.file == file && line.is_none()).map(|c| c.id.clone()) {
            self.open(Tab::Table(c));
        } else if file.ends_with(".json") && line.is_none() && self.ws.doc(file).is_ok() {
            self.open(Tab::Json(file.into()));
        } else if text_file(file) {
            self.codes.entry(file.into()).or_default().line = line;
            self.open(Tab::Code(file.into()));
        } else {
            self.pick = Pick::File(file.into());
        }
    }
    /// К месту внутри файла: из поиска, из списка ошибок.
    pub fn jump(&mut self, file: &str, path: &str) {
        for c in self.ws.project.data.clone().iter().filter(|c| c.file == file) {
            if let Some((id, ..)) = self.ws.rows(c).into_iter().find(|r| path == r.2 || path.starts_with(&format!("{}/", r.2))) {
                self.open(Tab::Table(c.id.clone()));
                self.pick = Pick::Record(c.id.clone(), id);
                return;
            }
        }
        if (file.ends_with(".scene.json") || file.ends_with(".prefab.json")) && let Some(i) = path.strip_prefix("/entities/").and_then(|p| p.split('/').next()?.parse::<usize>().ok()) {
            if self.scene != file { self.open_scene(file) }
            let id = self.ws.doc(file).ok().and_then(|d| d.get(&format!("/entities/{i}/id"))).and_then(|v| v.as_str().map(String::from));
            self.pick = id.map_or(Pick::None, |i| Pick::Entities(vec![i]));
            return;
        }
        if file == forge_core::project::FILE && !path.is_empty() && let Some(c) = self.ws.project.collection(path).map(|c| c.id.clone()) {
            return self.open(Tab::Table(c));
        }
        self.open_file(file, None);
    }

    // --- Сущности ---

    pub fn chosen(&self) -> Vec<String> {
        if let Pick::Entities(v) = &self.pick { v.clone() } else { vec![] }
    }
    pub fn add_entity(&mut self, name: &str, parent: &str, parts: Value) {
        if self.scene.is_empty() {
            return self.fail(tl("сначала откройте или создайте сцену"));
        }
        let r = scene::add(&mut self.ws, &self.scene.clone(), name, parent, parts);
        if let Some(id) = self.check(r) { self.pick = Pick::Entities(vec![id]) }
    }
    pub fn delete_picked(&mut self) {
        match self.pick.clone() {
            Pick::Entities(ids) => {
                let file = self.scene.clone();
                for id in &ids {
                    // Ребёнок мог уйти вместе с родителем.
                    if scene::index(&mut self.ws, &file, id).is_ok() { let r = scene::remove(&mut self.ws, &file, id); self.check(r); }
                }
            }
            Pick::Record(t, id) => {
                let Some(c) = self.ws.project.collection(&t).cloned() else { return };
                let uses = self.ws.usages(&t, &id).len();
                if let Some(r) = self.ws.rows(&c).into_iter().find(|r| r.0 == id) {
                    self.edit(&tf!("Удалить {id}"), vec![Op::remove(&c.file, &r.2)]);
                    self.say(if uses > 0 { tf!("Удалено: {id}. На запись ещё ссылаются: {uses}. Места в «Проблемах», вернуть: Ctrl+Z") } else { tf!("Удалено: {id}. Вернуть: Ctrl+Z") });
                }
            }
            _ => return,
        }
        self.pick = Pick::None;
    }
    pub fn copy_picked(&mut self) {
        match self.pick.clone() {
            Pick::Entities(ids) => {
                let file = self.scene.clone();
                let new: Vec<String> = ids.iter().filter_map(|id| { let r = scene::duplicate(&mut self.ws, &file, id); self.check(r) }).collect();
                self.pick = Pick::Entities(new);
            }
            Pick::Record(t, id) => self.new_record(&t, Some(&id), None),
            _ => {}
        }
    }
    /// Новая запись: пустая или копия. Поля с порядком и id подбираются сами.
    pub fn new_record(&mut self, table: &str, from: Option<&str>, place: Option<[f64; 2]>) {
        let Some(c) = self.ws.project.collection(table).cloned() else { return };
        let rows = self.ws.rows(&c);
        let base = from.map_or_else(|| c.id.trim_end_matches('s').to_string(), |f| f.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('-').to_string());
        let id = (2..).map(|n| format!("{base}-{n}")).find(|i| rows.iter().all(|r| r.0 != *i)).unwrap();
        let mut v = match from.and_then(|f| rows.iter().find(|r| r.0 == f)) {
            Some(r) => self.ws.doc(&c.file).ok().and_then(|d| d.get(&r.2)).unwrap_or(json!({})),
            None => Value::Object(c.fields.iter().filter(|f| f.required || f.default.is_some()).map(|f| (f.key.clone(), f.blank())).collect()),
        };
        if !c.key.is_empty() {
            let mut m = serde_json::Map::from_iter([(c.key.clone(), json!(id))]);
            m.extend(v.as_object().cloned().unwrap_or_default().into_iter().filter(|(k, _)| *k != c.key));
            v = Value::Object(m);
        }
        if !c.label.is_empty() && c.label != c.key { v[&c.label] = json!(from.map_or(id.clone(), |_| tf!("{} (копия)", v[&c.label].as_str().unwrap_or("")))) }
        if !c.place.is_empty() {
            let old: Vec<[f64; 2]> = rows.iter().filter_map(|r| { let p = self.ws.doc(&c.file).ok()?.get(&forge_core::doc::join(&r.2, &c.place))?; Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?]) }).collect();
            let p = free_place(&old, place);
            v[&c.place] = json!(p);
            // Копия тоже без связей: у соседей обратных нет.
            if !c.links.is_empty() { v[&c.links] = json!([]) }
        }
        let array = c.key.is_empty();
        let op = if array { Op::set(&c.file, &forge_core::doc::join(&c.at, &id), v) } else { Op::set(&c.file, &format!("{}/-", c.at), v) };
        if self.edit(&tf!("Создать {id}"), vec![op]) { self.pick = Pick::Record(table.into(), id) }
    }

    // --- Команды ---

    pub fn save(&mut self) {
        let r = self.ws.save_all();
        if let Some(n) = self.check(r) { self.say(if n == 0 { tl("Всё уже сохранено").into() } else { tf!("Сохранено файлов: {n}") }) }
    }
    pub fn undo(&mut self, back: bool) {
        let r = if back { self.ws.undo() } else { self.ws.redo() };
        if let Some(r) = self.check(r) {
            self.say(match (r, back) { (Some(l), true) => tf!("Отменено: {l}"), (Some(l), false) => tf!("Возвращено: {l}"), (None, true) => tl("Отменять нечего").into(), (None, false) => tl("Возвращать нечего").into() });
        }
    }
}

pub fn text_file(f: &str) -> bool {
    matches!(f.rsplit('.').next().unwrap_or(""), "py" | "lua" | "cs" | "rs" | "wesl" | "wgsl" | "glsl" | "frag" | "vert" | "comp" | "json" | "md" | "txt" | "toml" | "ps1" | "h" | "c" | "cpp" | "yml" | "yaml" | "csproj" | "gitignore" | "sculta" | "css" | "html" | "js" | "xml" | "ini" | "cfg")
}

/// Команды: меню, клавиши, поиск и нейросеть пользуются одним списком.
pub const COMMANDS: &[(&str, &str, &str, &str)] = &[
    ("play", "Запустить или остановить игру", "Игра", "F5"),
    ("pause", "Пауза", "Игра", "F6"),
    ("step", "Один кадр", "Игра", "F10"),
    ("save", "Сохранить всё", "Файл", "Ctrl+S"),
    ("scene_new", "Новая сцена", "Файл", ""),
    ("script_new", "Новый скрипт", "Файл", ""),
    ("graph_new", "Новый граф", "Файл", ""),
    ("rescan", "Перечитать файлы", "Файл", ""),
    ("undo", "Отменить", "Правка", "Ctrl+Z"),
    ("redo", "Вернуть", "Правка", "Ctrl+Y"),
    ("copy", "Сделать копию", "Правка", "Ctrl+D"),
    ("delete", "Удалить", "Правка", "Delete"),
    ("find", "Найти что угодно", "Правка", "Ctrl+K"),
    ("search", "Окно поиска", "Правка", "Ctrl+Shift+F"),
    ("focus", "Показать выбранное", "Вид", "F"),
    ("move", "Двигать", "Вид", "W"),
    ("turn", "Вращать", "Вид", "E"),
    ("scale", "Менять размер", "Вид", "R"),
    ("grid", "Сетка", "Вид", "G"),
    ("skin", "Светлый или тёмный режим", "Вид", ""),
    ("bigger", "Крупнее", "Вид", "Ctrl+="),
    ("smaller", "Мельче", "Вид", "Ctrl+-"),
    ("tab:Scene", "Сцена", "Окна", ""),
    ("tab:Game", "Игра", "Окна", ""),
    ("tab:Hierarchy", "Состав сцены", "Окна", ""),
    ("tab:Inspector", "Свойства", "Окна", ""),
    ("tab:Assets", "Файлы", "Окна", ""),
    ("tab:Data", "Данные игры", "Окна", ""),
    ("tab:Console", "Консоль", "Окна", ""),
    ("tab:Problems", "Проблемы", "Окна", ""),
    ("tab:Profiler", "Производительность", "Окна", ""),
    ("tab:Debugger", "Отладчик", "Окна", ""),
    ("tab:Git", "Git", "Окна", ""),
    ("tab:Run", "Запуски", "Окна", ""),
    ("tab:Server", "Сервер", "Окна", ""),
    ("tab:Economy", "Экономика", "Окна", ""),
    ("tab:Build", "Сборка игры", "Окна", "Ctrl+Shift+B"),
    ("tab:History", "История правок", "Окна", ""),
    ("tab:Settings", "Настройки проекта", "Окна", ""),
    ("tab:Help", "Справка", "Окна", "F1"),
];

/// Место новой точки на карте. Без щелчка: правее всех, чтобы не лечь на готовую. Точность по размаху карты.
fn free_place(old: &[[f64; 2]], click: Option<[f64; 2]>) -> [f64; 2] {
    let edge = |i: usize, by: f64, f: fn(f64, f64) -> f64| old.iter().map(|p| p[i]).reduce(f).unwrap_or(by);
    let wide = (edge(0, 0.0, f64::max) - edge(0, 0.0, f64::min)).max(edge(1, 0.0, f64::max) - edge(1, 0.0, f64::min));
    let middle = (edge(1, 0.0, f64::max) + edge(1, 0.0, f64::min)) / 2.0;
    let p = click.unwrap_or(if old.is_empty() { [0.0, 0.0] } else { [edge(0, 0.0, f64::max) + if wide > 0.0 { wide / 4.0 } else { 1.0 }, middle] });
    let k = if wide > 100.0 { 1.0 } else { 100.0 };
    p.map(|x| (x * k).round() / k)
}

#[cfg(test)]
mod tests {
    #[test]
    fn new_point_on_the_map_does_not_cover_an_old_one() {
        use super::free_place;
        let map = [[0.0, 0.0], [1.0, 0.4], [2.0, 0.8]];
        let p = free_place(&map, None);
        assert_eq!(p, [2.5, 0.4]);
        assert_eq!(free_place(&[], None), [0.0, 0.0]);
        assert_eq!(free_place(&[[0.0, 0.0]], None), [1.0, 0.0]);
        assert_eq!(free_place(&map, Some([0.123, 0.456])), [0.12, 0.46], "на мелкой карте щелчок не уезжает к целому числу");
        assert_eq!(free_place(&[[0.0, 0.0], [900.0, 0.0]], Some([10.4, 3.6])), [10.0, 4.0]);
    }
}
