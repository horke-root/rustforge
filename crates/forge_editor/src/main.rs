//! forge [папка]: редактор. Остальное: `forge help`.
use forge_core::{lang::{self, say, tl}, tf};
use bevy::app::AppExit;
use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, WindowCloseRequested};
use bevy::winit::{UpdateMode, WinitSettings};
use bevy_egui::egui::{self, Key, KeyboardShortcut, Modifiers, RichText};
use bevy_egui::{EguiContext, EguiGlobalSettings, EguiPlugin, EguiPrimaryContextPass, EguiTextureHandle, EguiUserTextures, PrimaryEguiContext};
use egui_dock::{DockArea, DockState, TabViewer};
use forge_core::Project;
use forge_runtime::{ForgePlugin, Game, Mode, log};
use state::{COMMANDS, Ed, SPACES, Tab, Tool};
use std::path::PathBuf;
use std::time::{Duration, Instant};

mod agents;
mod build;
mod cli;
mod code;
mod data;
mod economy;
mod fields;
mod graph;
mod live;
mod live_map;
mod mcp;
mod panels;
mod plugins;
mod run;
mod state;
mod theme;
mod tools;
mod shader_ball;
mod view;

fn main() -> AppExit {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Справочник движка пишется на исходном языке: он лежит в репозитории.
    if args.first().is_none_or(|a| a != "api") { lang::set(&state::Prefs::load().lang) }
    if let Some(r) = cli::run(&args) {
        return match r { Ok(()) => AppExit::Success, Err(e) => { eprintln!("{}", say(e.to_string())); AppExit::error() } };
    }
    let after = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let root = match args.first().filter(|a| !a.starts_with("--")).map(PathBuf::from).or_else(cli::near).or_else(|| state::Prefs::load().recent.first().map(PathBuf::from)) {
        Some(r) => r,
        None => { eprintln!("{}", tl("Проект не найден. Создайте его: forge new папка --template 3d")); return AppExit::error() }
    };
    let (root, project) = match cli::root(&root).and_then(|r| Ok((r.clone(), Project::load(&r)?))) { Ok(x) => x, Err(e) => { eprintln!("{}", say(e.to_string())); return AppExit::error() } };

    // Одно меню данных не правит, поэтому живёт рядом с открытым редактором: замок и связь с нейросетью остаются ему.
    let menu = after("--menu");
    // Редактор на проект один: второй запуск показывает открытое окно и заканчивается.
    let Some(_only) = (if menu.is_some() { Some(None) } else { mcp::only(&root) }) else {
        let seen = mcp::show(&root, after("--open").as_deref(), Duration::from_secs(20));
        println!("{}", if seen { tl("Редактор с этим проектом уже открыт, показываю его") } else { tl("Редактор с этим проектом уже открыт") });
        return AppExit::Success;
    };

    let mut app = App::new();
    app.add_plugins(forge_runtime::base(&root, &project, &if menu.is_some() { tf!("Сборка: {}", project.name) } else { format!("{}: RustForgeEngine", project.name) }));
    app.insert_resource(ClearColor(Color::BLACK));
    app.add_plugins(ForgePlugin { root: root.clone(), project: project.clone(), mode: Mode::default(), headless: false });
    app.add_plugins((EguiPlugin::default(), FrameTimeDiagnosticsPlugin::default(), bevy::render::diagnostic::RenderDiagnosticsPlugin, bevy::diagnostic::SystemInformationDiagnosticsPlugin));
    app.world_mut().resource_mut::<EguiGlobalSettings>().auto_create_primary_context = false;
    let (a, b) = { let mut i = app.world_mut().resource_mut::<Assets<Image>>(); (view::blank(&mut i), view::blank(&mut i)) };
    let mut t = app.world_mut().resource_mut::<EguiUserTextures>();
    t.add_image(EguiTextureHandle::Strong(a.clone()));
    t.add_image(EguiTextureHandle::Strong(b.clone()));
    app.world_mut().resource_mut::<Game>().target = Some(b.clone());
    let mut ed = match Ed::new(&root, a, b) { Ok(e) => e, Err(e) => { eprintln!("{}", say(e.to_string())); return AppExit::error() } };
    if let Some(s) = after("--lang") { lang::set(&s) }
    if let Some(s) = after("--space") { ed.dock = state::dock(&s) }
    if let Some(s) = after("--skin") { ed.prefs.skin = if s == "light" { theme::Skin::Light } else { theme::Skin::Dark } }
    if let Some(f) = after("--open") { ed.open_file(&f, None) }
    if let Some(m) = &menu && let Err(e) = ed.menu(m) { eprintln!("{}", say(e)); return AppExit::error() }
    if menu.is_none() && project.module("mcp") { match mcp::open(&root) { Ok(b) => { app.insert_resource(b); } Err(e) => ed.fail(format!("MCP: {e}")) } }
    app.insert_resource(ed);
    app.add_plugins((view::plugin, shader_ball::plugin));
    let size: Option<Vec<u32>> = after("--size").or(menu.as_ref().map(|_| "900x760".into())).map(|s| s.split('x').filter_map(|n| n.parse().ok()).collect());
    app.add_systems(Startup, move |mut c: Commands, mut w: Query<&mut Window, With<PrimaryWindow>>| {
        c.spawn((forge_runtime::level::Keep, Camera2d, Camera { order: 1000, ..default() }, bevy::camera::visibility::RenderLayers::none(), PrimaryEguiContext));
        for mut w in &mut w { match size.as_deref() { Some([a, b]) => w.resolution.set_physical_resolution(*a, *b), _ => w.set_maximized(true) } }
    });
    app.add_systems(PreUpdate, tick);
    app.add_systems(EguiPrimaryContextPass, draw);
    let code = app.run();
    if menu.is_none() { mcp::close(&root) }
    code
}

pub fn texture(w: &World, h: &Handle<Image>) -> Option<egui::TextureId> {
    w.resource::<EguiUserTextures>().image_id(h)
}

/// Работа без рисования: процессы, нейросеть, файлы с диска, сцена.
fn tick(w: &mut World, mut last: Local<Option<Instant>>) {
    let Some(mut ed) = w.remove_resource::<Ed>() else { return };
    let e = &mut ed;
    let ms = w.resource::<Time<Real>>().delta_secs() * 1000.0;
    e.frames.push_back(ms);
    if e.frames.len() > 240 { e.frames.pop_front(); }
    if last.is_none_or(|t| t.elapsed().as_millis() > 700) {
        *last = Some(Instant::now());
        e.ws.refresh();
        plugins::refresh(e);
        if e.git.branch.is_empty() { let r = e.ws.root.clone(); e.git.branch = forge_core::git::branch(&r) }
    }
    mcp::tick(w, e);
    let root = e.ws.root.clone();
    let r = e.run.tick(&root);
    if let Some(Some(n)) = e.check(r) { e.say(n) }
    live::tick(e);
    if let Some(id) = e.busy.take() { command(w, e, &id) }
    view::sync(w, e);
    // Цена скриптов копится за кадр.
    w.resource_mut::<forge_runtime::script::Cost>().0.clear();
    // Пока человек ничего не делает, редактор спит и не греет видеокарту.
    let play = w.resource::<Mode>().runs();
    let hot = play || e.awake.elapsed().as_millis() < 1500 || w.resource::<view::Orbit>().to.is_some() || e.preview.is_some() && e.scene_size[0] > 0;
    let mode = if hot { UpdateMode::Continuous } else { UpdateMode::reactive(Duration::from_millis(if e.run.running() { 60 } else { 120 })) };
    let mut s = w.resource_mut::<WinitSettings>();
    if s.focused_mode != mode { s.focused_mode = mode; s.unfocused_mode = mode }
    if e.quit { e.remember(); w.write_message(AppExit::Success); }
    w.insert_resource(ed);
}

struct Shell<'a> {
    w: &'a mut World,
    ed: &'a mut Ed,
}
pub fn title(t: &Tab, ed: &Ed) -> String {
    let short = |f: &str| f.rsplit('/').next().unwrap().to_string();
    let dot = |f: &str| if ed.ws.dirty(f) { " •" } else { "" };
    match t {
        Tab::Table(id) => ed.ws.project.collection(id).map_or(id.clone(), |c| format!("{} {}", c.icon, say(&c.title))),
        Tab::Code(f) => format!("{}{}", short(f), dot(f)),
        Tab::Graph(f) => format!("🔀 {}{}", short(f).trim_end_matches(".graph.json").trim_end_matches(".shader.json"), dot(f)),
        Tab::Json(f) => format!("📑 {}{}", short(f), dot(f)),
        Tab::Plugin(f) => ed.plugins.all().into_iter().find(|p| p.0 == *f).map_or(short(f), |p| format!("⚙ {}", say(&p.1))),
        Tab::Problems => if ed.problems.is_empty() { tl("Проблемы").into() } else { tf!("Проблемы ({})", ed.problems.len()) },
        Tab::Search => tl("Поиск").into(),
        Tab::Scene => tf!("Сцена{}", if ed.scene.is_empty() { "" } else { dot(&ed.scene) }),
        t => COMMANDS.iter().find(|c| c.0 == format!("tab:{t:?}")).map_or("?".into(), |c| tl(c.1).into()),
    }
}
impl TabViewer for Shell<'_> {
    type Tab = Tab;
    fn id(&mut self, t: &mut Tab) -> egui::Id {
        egui::Id::new(format!("{t:?}"))
    }
    fn title(&mut self, t: &mut Tab) -> egui::WidgetText {
        title(t, self.ed).into()
    }
    fn scroll_bars(&self, _: &Tab) -> [bool; 2] {
        [false, false]
    }
    fn ui(&mut self, ui: &mut egui::Ui, t: &mut Tab) {
        let (w, ed) = (&mut *self.w, &mut *self.ed);
        match t {
            Tab::Hierarchy => panels::hierarchy(ui, w, ed),
            Tab::Inspector => panels::inspector(ui, w, ed),
            Tab::Assets => panels::assets(ui, ed),
            Tab::Scene => view::panel(ui, w, ed),
            Tab::Game => view::game(ui, w, ed),
            Tab::Data => data::index(ui, ed),
            Tab::Table(id) => data::table(ui, ed, id),
            Tab::Search => panels::search(ui, ed),
            Tab::Console => panels::console(ui, ed),
            Tab::Problems => panels::problems(ui, w, ed),
            Tab::Profiler => panels::profiler(ui, w, ed),
            Tab::Debugger => panels::debugger(ui, w, ed),
            Tab::History => panels::history(ui, ed),
            Tab::Git => panels::git_panel(ui, ed),
            Tab::Run => run::panel(ui, ed),
            Tab::Server => live::panel(ui, ed),
            Tab::Economy => economy::panel(ui, ed),
            Tab::Build => build::panel(ui, ed),
            Tab::Settings => panels::settings(ui, w, ed),
            Tab::Help => panels::help(ui, w, ed),
            Tab::Code(f) => code::panel(ui, w, ed, f),
            Tab::Graph(f) => graph::panel(ui, w, ed, f),
            Tab::Json(f) => panels::json_form(ui, ed, f),
            Tab::Plugin(f) => plugins::draw(ui, ed, f),
        }
    }
}

fn draw(w: &mut World, mut skin: Local<Option<(theme::Skin, f32)>>, mut moved: Local<Option<egui::Pos2>>) {
    let Some(ctx) = w.query_filtered::<&mut EguiContext, With<PrimaryEguiContext>>().iter_mut(w).next().map(|mut c| c.get_mut().clone()) else { return };
    let Some(mut ed) = w.remove_resource::<Ed>() else { return };
    let e = &mut ed;
    if skin.is_none() { ctx.set_fonts(theme::fonts()) }
    if *skin != Some((e.prefs.skin, e.prefs.scale)) { *skin = Some((e.prefs.skin, e.prefs.scale)); theme::apply(&ctx, e.prefs.skin, e.prefs.scale) }
    let now = ctx.input(|i| i.pointer.latest_pos());
    if *moved != now || ctx.input(|i| !i.events.is_empty()) { *moved = now; e.awake = Instant::now() }
    if !w.resource_mut::<Messages<WindowCloseRequested>>().drain().collect::<Vec<_>>().is_empty() { command(w, e, "quit") }

    if !e.only { keys(&ctx, w, e) }
    let mut root = egui::Ui::new(ctx.clone(), tl("редактор").into(), egui::UiBuilder::new().layer_id(egui::LayerId::background()).max_rect(ctx.viewport_rect()));
    // Под скруглёнными углами вкладок иначе видна чернота.
    root.painter().rect_filled(ctx.viewport_rect(), 0.0, ctx.global_style().visuals.panel_fill);
    egui::Panel::top(tl("меню")).show(&mut root, |ui| top(ui, w, e));
    egui::Panel::bottom(tl("состояние")).show(&mut root, |ui| bottom(ui, w, e));

    e.settle();
    (e.scene_size, e.game_size, e.game_rect) = ([0, 0], [0, 0], None);
    let mut dock = std::mem::replace(&mut e.dock, DockState::new(vec![]));
    let style = egui_dock::Style::from_egui(&ctx.global_style());
    egui::CentralPanel::no_frame().show(&mut root, |ui| DockArea::new(&mut dock).style(style).show_leaf_collapse_buttons(false).show_leaf_close_all_buttons(false).show_close_buttons(!e.only).draggable_tabs(!e.only).show_inside(ui, &mut Shell { w, ed: e }));
    e.dock = dock;

    let popup = e.palette.open || e.closing || egui::Popup::is_any_open(&ctx);
    panels::palette(&ctx, w, e);
    if e.closing { closing(&ctx, e) }
    // Окно игры лежит поверх редактора: под меню и списками его прячем.
    let k = ctx.pixels_per_point();
    let area = e.game_rect.filter(|_| !popup).map(|r| [(r.left() * k) as i32, (r.top() * k) as i32, (r.width() * k) as i32, (r.height() * k) as i32]);
    e.run.place(area);
    w.insert_resource(ed);
}

fn keys(ctx: &egui::Context, w: &mut World, e: &mut Ed) {
    let play = w.resource::<Mode>().play;
    if e.game_focus {
        if ctx.input(|i| i.key_pressed(Key::Escape)) { e.game_focus = false }
        // Пока управляет игра, у редактора остаются только F-клавиши.
        for (id, k) in [("play", Key::F5), ("pause", Key::F6), ("step", Key::F10)] { if ctx.input(|i| i.key_pressed(k)) { command(w, e, id) } }
        if play { return }
        e.game_focus = false;
    }
    let typing = ctx.egui_wants_keyboard_input();
    let hit = |c: &str| -> bool {
        let mut m = Modifiers::NONE;
        let mut key = None;
        for p in c.split('+') { match p { "Ctrl" => m = m | Modifiers::COMMAND, "Shift" => m = m | Modifiers::SHIFT, "=" => key = Some(Key::Equals), p => key = Key::from_name(p) } }
        let Some(key) = key else { return false };
        // Простые буквы не должны мешать печатать, отмена текста принадлежит полю ввода.
        if typing && (m == Modifiers::NONE && !c.starts_with('F') || matches!(c, "Ctrl+Z" | "Ctrl+Y" | "Ctrl+D" | "Delete")) { return false }
        // С правой кнопкой мыши WASD летает по сцене.
        if m == Modifiers::NONE && ctx.input(|i| i.pointer.secondary_down()) { return false }
        ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, key)))
    };
    // Длинные сочетания раньше коротких: Ctrl+Shift+F не должен сработать как Ctrl+F.
    let mut list: Vec<_> = COMMANDS.iter().filter(|c| !c.3.is_empty()).collect();
    list.sort_by_key(|c| std::cmp::Reverse(c.3.len()));
    let found = list.into_iter().find(|c| hit(c.3)).map(|c| c.0);
    if let Some(id) = found { command(w, e, id) } else if hit("Ctrl+P") { command(w, e, "find") } else if hit("Ctrl+Shift+Z") { command(w, e, "redo") }
}

/// Все команды вместе с тем, что есть только в этом проекте.
pub fn commands(e: &Ed) -> Vec<(String, String, String, String)> {
    let mut v: Vec<_> = COMMANDS.iter().map(|c| (c.0.to_string(), tl(c.1).to_string(), tl(c.2).to_string(), c.3.to_string())).collect();
    v.extend(e.ws.project.data.iter().map(|c| (format!("table:{}", c.id), c.title.clone(), tf!("Данные: {}", c.group), String::new())));
    v.extend(e.plugins.all().into_iter().map(|(f, t)| (format!("plugin:{f}"), t, tl("Плагины").into(), String::new())));
    v.extend(e.ws.project.run.iter().map(|p| (format!("run:{}", p.name), tf!("Запуск: {}", p.name), tl("Игра").into(), String::new())));
    v.extend(SPACES.iter().map(|s| (format!("space:{s}"), tf!("Расположение: {s}"), tl("Окна").into(), String::new())));
    v
}
pub fn command(w: &mut World, e: &mut Ed, id: &str) {
    if let Some((kind, x)) = id.split_once(':') {
        match kind {
            "table" => e.open(Tab::Table(x.into())),
            "plugin" => e.open(Tab::Plugin(x.into())),
            "run" => run::start(e, x),
            "lang" => { e.prefs.lang = x.into(); lang::set(x); e.prefs.save() }
            "space" => e.dock = e.prefs.spaces.get(x).cloned().unwrap_or_else(|| state::dock(x)),
            "tab" => if let Ok(t) = serde_json::from_value(serde_json::json!(x)) { e.open(t) },
            _ => {}
        }
        return;
    }
    let mode = *w.resource::<Mode>();
    match id {
        "play" => if mode.play { view::stop(w, e) } else { view::play(w, e) },
        "pause" => if mode.play { w.resource_mut::<Mode>().paused = !mode.paused },
        "step" => if mode.play { let mut m = w.resource_mut::<Mode>(); (m.paused, m.step) = (true, true) },
        "save" => e.save(),
        "scene_new" => { panels::new_file(e, "scene"); }
        "script_new" => { panels::new_file(e, "script"); }
        "graph_new" => { panels::new_file(e, "graph"); }
        "rescan" => e.ws.rescan(),
        "undo" => e.undo(true),
        "redo" => e.undo(false),
        "copy" => e.copy_picked(),
        "delete" => e.delete_picked(),
        "find" => e.palette = state::Palette { open: true, ..default() },
        "search" => e.open(Tab::Search),
        "focus" => view::focus(w, e),
        "move" => e.tool = Tool::Move,
        "turn" => e.tool = Tool::Turn,
        "scale" => e.tool = Tool::Scale,
        "grid" => e.prefs.grid = !e.prefs.grid,
        "skin" => { e.prefs.skin = if e.prefs.skin == theme::Skin::Dark { theme::Skin::Light } else { theme::Skin::Dark }; e.prefs.save() }
        "bigger" => e.prefs.scale = (e.prefs.scale + 0.1).min(2.5),
        "smaller" => e.prefs.scale = (e.prefs.scale - 0.1).max(0.6),
        "quit" => if e.ws.dirty_files().is_empty() { e.quit = true } else { e.closing = true },
        _ => {}
    }
}

fn top(ui: &mut egui::Ui, w: &mut World, e: &mut Ed) {
    if e.only { return only(ui, w, e) }
    let mode = *w.resource::<Mode>();
    let mut go: Option<String> = None;
    ui.horizontal(|ui| {
        egui::MenuBar::new().ui(ui, |ui| {
            for g in ["Файл", "Правка", "Вид", "Игра", "Окна"] {
                ui.menu_button(say(g), |ui| {
                    for c in COMMANDS.iter().filter(|c| c.2 == g) { if ui.add(egui::Button::new(say(c.1)).shortcut_text(c.3)).clicked() { go = Some(c.0.into()); ui.close() } }
                    if g == "Вид" {
                        ui.menu_button("Язык / Language", |ui| for (code, name) in lang::all() { if ui.radio(lang::now() == code, name).clicked() { go = Some(format!("lang:{code}")); ui.close() } });
                    }
                    if g == "Файл" {
                        ui.separator();
                        ui.menu_button(tl("Открыть проект"), |ui| for r in e.prefs.recent.clone().into_iter().skip(1) { if ui.button(say(&r)).clicked() { open_other(e, &r); ui.close() } });
                        if ui.button(tl("Выйти")).clicked() { go = Some("quit".into()); ui.close() }
                    }
                    if g == "Окна" {
                        for (f, t) in e.plugins.all() { if ui.button(say(format!("⚙ {t}"))).clicked() { go = Some(format!("plugin:{f}")); ui.close() } }
                        ui.separator();
                        ui.label(tl("Расположение"));
                        let own: Vec<String> = e.prefs.spaces.keys().filter(|k| !SPACES.contains(&k.as_str())).cloned().collect();
                        for s in SPACES.iter().map(|s| s.to_string()).chain(own) { if ui.button(say(&s)).clicked() { go = Some(format!("space:{s}")); ui.close() } }
                        let n = e.filters.entry("space").or_default();
                        ui.horizontal(|ui| { ui.add(egui::TextEdit::singleline(n).hint_text(tl("своё имя")).desired_width(110.0)); if ui.add_enabled(!n.is_empty(), egui::Button::new(tl("Запомнить"))).clicked() { let n = std::mem::take(n); e.prefs.spaces.insert(n, e.dock.clone()); e.prefs.save() } });
                    }
                });
            }
            ui.menu_button(tl("Создать"), |ui| panels::create_menu(ui, e, ""));
            if ui.button(tl("Справка")).clicked() { go = Some("tab:Help".into()) }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(say(if e.prefs.skin == theme::Skin::Dark { "☀" } else { "🌙" })).on_hover_text(tl("Светлый или тёмный режим")).clicked() { go = Some("skin".into()) }
            if ui.add(egui::Button::new(RichText::new(tl("🔍 Найти что угодно")).weak()).shortcut_text("Ctrl+K").min_size(egui::vec2(230.0, 0.0))).clicked() { go = Some("find".into()) }
            if !e.ws.project.run.is_empty() {
                if e.run.running() { if ui.button(tl("⏹ Остановить запуск")).clicked() { e.run.stop() } }
                else { ui.menu_button(tl("🚀 Запуск"), |ui| for p in e.ws.project.run.clone() { if ui.button(say(&p.name)).on_hover_text(say(&p.about)).clicked() { go = Some(format!("run:{}", p.name)); ui.close() } }); }
            }
            ui.separator();
            let c = theme::colors(ui);
            if ui.add_enabled(mode.play, egui::Button::new("⏭")).on_hover_text(tl("Один кадр, F10")).clicked() { go = Some("step".into()) }
            if ui.add_enabled(mode.play, egui::Button::new("⏸").selected(mode.paused)).on_hover_text(tl("Пауза, F6")).clicked() { go = Some("pause".into()) }
            if ui.button(if mode.play { RichText::new(tl("⏹ Стоп")).color(c.bad) } else { RichText::new(tl("▶ Играть")).color(c.good) }).on_hover_text(tl("Играть открытую сцену, F5")).clicked() { go = Some("play".into()) }
        });
    });
    if let Some(g) = go { command(w, e, &g) }
}
/// Верх окна, в котором открыто одно меню.
fn only(ui: &mut egui::Ui, w: &mut World, e: &mut Ed) {
    ui.horizontal(|ui| {
        ui.strong(say(e.ws.project.name.clone()));
        if e.run.running() && ui.button(tl("⏹ Остановить запуск")).clicked() { e.run.stop() }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| if ui.button(say(if e.prefs.skin == theme::Skin::Dark { "☀" } else { "🌙" })).on_hover_text(tl("Светлый или тёмный режим")).clicked() { command(w, e, "skin") });
    });
}
fn open_other(e: &mut Ed, root: &str) {
    if !e.ws.dirty_files().is_empty() { return e.fail(tl("сначала сохраните правки: Ctrl+S")) }
    let r = std::env::current_exe().and_then(|x| std::process::Command::new(x).arg(root).spawn()).map_err(|x| x.to_string());
    if e.check(r).is_some() { e.quit = true }
}

fn bottom(ui: &mut egui::Ui, w: &mut World, e: &mut Ed) {
    let c = theme::colors(ui);
    if e.only {
        // Ссылки обычной строки ведут во вкладки, которых здесь нет.
        if let Some((t, bad, _)) = &e.note { ui.label(RichText::new(say(t)).color(if *bad { c.bad } else { c.text })); } else { ui.weak(tl("Закроете окно: сборка остановится")); }
        return;
    }
    ui.horizontal(|ui| {
        match &e.note {
            Some((t, bad, at)) if at.elapsed().as_secs() < 8 => { ui.add(egui::Label::new(RichText::new(say(t)).color(if *bad { c.bad } else { c.text })).truncate()); }
            _ => { let last = log::since(log::last().saturating_sub(1)).into_iter().rev().find(|l| l.level == "error"); if let Some(l) = last && ui.add(egui::Label::new(RichText::new(say(format!("✖ {}: {}", l.from, l.text.lines().next().unwrap_or("")))).color(c.bad)).truncate().sense(egui::Sense::click())).clicked() { e.open(Tab::Console) } }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(b) = w.get_resource::<mcp::Bridge>() {
                let names: Vec<&str> = b.agents.list.values().map(|a| a.name.as_str()).collect();
                let tip = tf!("Нейросеть может подключиться: forge mcp \"{}\"\nПорт {} открыт только для этого компьютера", e.ws.root.display(), b.port);
                if names.is_empty() { ui.weak("MCP").on_hover_text(tip); } else { ui.colored_label(c.good, format!("MCP: {}", names.len())).on_hover_text(format!("{}\n{tip}", names.join("\n"))); }
            }
            ui.weak(say(e.ws.project.name.clone()));
            if !e.git.branch.is_empty() && ui.link(say(&e.git.branch)).clicked() { e.open(Tab::Git) }
            e.check_all();
            if e.problems.is_empty() { ui.colored_label(c.good, "✔"); } else if ui.link(RichText::new(say(format!("⚠ {}", e.problems.len()))).color(c.warn)).clicked() { e.open(Tab::Problems) }
            let n = e.ws.dirty_files().len();
            if n > 0 && ui.link(tf!("не сохранено: {n}")).clicked() { e.save() }
            if w.resource::<Mode>().play { let d = w.resource::<bevy::diagnostic::DiagnosticsStore>().get(&FrameTimeDiagnosticsPlugin::FPS).and_then(|d| d.smoothed()).unwrap_or(0.0); ui.label(tf!("{d:.0} к/с")); }
        });
    });
}
fn closing(ctx: &egui::Context, e: &mut Ed) {
    let m = egui::Modal::new(tl("выход").into()).show(ctx, |ui| {
        ui.heading(tl("Есть несохранённые правки"));
        for f in e.ws.dirty_files() { ui.label(say(f)); }
        ui.horizontal(|ui| {
            if ui.button(tl("Сохранить и выйти")).clicked() { e.save(); e.quit = e.ws.dirty_files().is_empty(); e.closing = false }
            if ui.button(tl("Выйти без сохранения")).clicked() { e.quit = true }
            if ui.button(tl("Остаться")).clicked() { e.closing = false }
        });
    });
    if m.should_close() { e.closing = false }
}
