//! Инструменты для нейросетей. Одни и те же и для открытого редактора, и для папки без редактора.
use forge_core::{lang::tl, tf};
use crate::state::{Ed, Pick, Tab};
use bevy::prelude::{Entity, Name, Transform, World};
use forge_core::{Op, Workspace, scene};
use forge_runtime::{Game, Level, Mode, Parts, Registry, host, level, log, script};
use serde_json::{Value, json};

pub enum Place<'a> {
    Editor(&'a mut World, &'a mut Ed),
    Folder(&'a mut Workspace),
}
pub enum Answer {
    Now(Value),
    /// Снимок появится в этом файле через несколько кадров.
    Shot(std::path::PathBuf),
    /// Редактор меняет вид: позвать ещё раз через несколько кадров.
    Again,
    /// Считает другой поток, редактор и остальные агенты не ждут.
    Soon(std::sync::mpsc::Receiver<Result<Value, String>>),
}

/// Имя, описание, поля (имя, вид, пояснение, обязательно ли).
type Tool = (&'static str, &'static str, &'static [(&'static str, &'static str, &'static str, bool)]);
pub const TOOLS: &[Tool] = &[
    ("agents", "Кто ещё работает в этом редакторе: последние действия, несохранённые файлы, кто ведёт игру и запуски.", &[]),
    ("project", "О проекте: таблицы с описанием полей, сцены, способы запуска, что открыто. С этого стоит начинать.", &[]),
    ("files", "Файлы проекта.", &[("filter", "string", "часть имени", false)]),
    ("read", "Содержимое файла целиком, по строкам или одно место в JSON.", &[("file", "string", "", true), ("path", "string", "место в JSON, например /entities/0", false), ("from", "integer", "с какой строки", false), ("lines", "integer", "сколько строк", false)]),
    ("write", "Записывает текстовый файл целиком. Код и шейдеры игра подхватывает сразу.", &[("file", "string", "", true), ("text", "string", "", true)]),
    ("edit", "Правит JSON-файлы одним шагом отмены. Каждая правка: {do: set|insert|remove|rename|shift, file, path, value, at, key, to}. set с путём …/- добавляет в конец списка.", &[("label", "string", "что делаем, человек увидит в истории", true), ("ops", "array", "", true)]),
    ("search", "Ищет по всему: данные, сцены, файлы, код. Понимает условия: hp>500.", &[("text", "string", "", true), ("limit", "integer", "", false)]),
    ("rows", "Записи таблицы.", &[("table", "string", "", true), ("filter", "string", "", false)]),
    ("record", "Одна запись: значение, путь для правки, кто на неё ссылается.", &[("table", "string", "", true), ("id", "string", "", true)]),
    ("rename", "Меняет id записи и все ссылки на неё.", &[("table", "string", "", true), ("id", "string", "", true), ("to", "string", "", true)]),
    ("check", "Проверяет все данные: битые ссылки, пределы, повторы id.", &[]),
    ("undo", "Отменяет ваш последний шаг. Чужие правки не трогает.", &[]),
    ("redo", "Возвращает отменённое вами.", &[]),
    ("save", "Сохраняет файлы с вашими правками.", &[("all", "boolean", "и чужие тоже", false)]),
    ("changes", "Изменения в Git: список или разница одного файла.", &[("file", "string", "", false)]),
    ("components", "Какие компоненты бывают у сущностей и какие у них поля.", &[("filter", "string", "", false)]),
    ("nodes", "Узлы графов: shader для *.shader.json, logic для *.graph.json. Гнёзда, значения сразу и пример файла.", &[("of", "string", "shader или logic", true)]),
    ("functions", "Функции движка для скриптов и как писать скрипт.", &[("filter", "string", "", false)]),
    ("entities", "Сущности сцены с компонентами.", &[("scene", "string", "по умолчанию открытая", false)]),
    ("add_entity", "Добавляет сущность в сцену.", &[("scene", "string", "", false), ("name", "string", "", true), ("parent", "string", "", false), ("prefab", "string", "", false), ("components", "object", "", false)]),
    ("remove_entity", "Удаляет сущность вместе с вложенными.", &[("scene", "string", "", false), ("id", "string", "", true)]),
    ("simulate", "Проигрывает сцену без окна быстрее настоящего времени и возвращает журнал и места всех сущностей. Удобно проверять логику.", &[("scene", "string", "", false), ("seconds", "number", "", true), ("press", "array", "[[кадр, клавиша, кадров], …]", false)]),
    ("play", "Запускает игру в редакторе. Она одна на всех: ведёт её тот, кто начал.", &[("force", "boolean", "забрать игру у другого", false)]),
    ("stop", "Останавливает игру.", &[("force", "boolean", "чужую тоже", false)]),
    ("pause", "Пауза или продолжение.", &[]),
    ("step", "Один кадр на паузе.", &[]),
    ("press", "Нажимает клавишу или действие в игре.", &[("key", "string", "W, Space, MouseLeft или имя действия", true), ("frames", "integer", "", false)]),
    ("state", "Живые сущности игры: места и компоненты.", &[("name", "string", "имя или id", false)]),
    ("call", "Вызывает функцию движка в работающей игре, как из скрипта.", &[("name", "string", "", true), ("args", "array", "", false)]),
    ("log", "Журнал: сообщения и ошибки.", &[("since", "integer", "номер, после которого нужны строки", false)]),
    ("screenshot", "Снимок: scene, game или window. Нужную вкладку и сцену открывает сам.", &[("what", "string", "", false), ("scene", "string", "файл сцены, по умолчанию открытая", false)]),
    ("profile", "Скорость: кадры, скрипты, проходы видеокарты.", &[]),
    ("open", "Показывает человеку файл, запись или сущность.", &[("file", "string", "", false), ("table", "string", "", false), ("id", "string", "", false), ("path", "string", "", false), ("preview", "boolean", "показать запись в 3D на вкладке сцены", false)]),
    ("command", "Команда редактора по имени. Без имени: список.", &[("id", "string", "", false)]),
    ("plugin", "Действие плагина редактора: генератор галактики и другие. Без action: список плагинов и их действий.", &[("file", "string", "", false), ("action", "string", "", false), ("args", "object", "", false)]),
    ("build", "Готовая игра. Без полей: какие системы доступны и чего не хватает. С for собирает в папку build, ход виден в run.", &[("for", "string", "системы через запятую: windows, linux, web, android", false), ("server", "boolean", "сервер без окна", false), ("zip", "boolean", "", false), ("run", "boolean", "сразу запустить", false)]),
    ("live", "Живой сервер игры и её экономика. Без полей: список серверов. connect подключает, ask это запрос протокола forge.live: {op: hello} покажет таблицы, действия и числа баланса; rows {table, filter}, look {table, id}, set {table, id, key, value}, act {action, args}, tune {key, value}, log, economy; simulate {hours, from: new|live, players: {стратегия: сколько}, variants: [{name, knobs, content}]} считает экономику на копии мира и возвращает номер, job {id} его итог.", &[("connect", "string", "имя сервера", false), ("ask", "object", "", false), ("show", "string", "что показать человеку: state, knobs, actions, log, имя таблицы, economy или trial", false), ("full", "boolean", "история по точкам, а не коротко", false)]),
    ("run", "Запускает профиль из проекта: сервер, клиент, сборку. Окно игры встаёт внутрь редактора. Уже запущенное второй раз не запускает. Без имени: вывод запущенных программ. stop: остановить.", &[("name", "string", "", false), ("vars", "object", "свои значения для ${имя} вместо vars из проекта, например {\"players\": 3}", false), ("again", "boolean", "перезапустить, если уже работает", false), ("force", "boolean", "остановить чужой запуск", false)]),
];
pub fn list() -> Value {
    TOOLS.iter().map(|(name, about, fields)| {
        let props: serde_json::Map<String, Value> = fields.iter().map(|(n, t, d, _)| {
            let mut v = json!({ "type": t, "description": d });
            if *t == "array" { v["items"] = json!({}) }
            (n.to_string(), v)
        }).collect();
        json!({ "name": name, "description": about, "inputSchema": { "type": "object", "properties": props, "required": fields.iter().filter(|f| f.3).map(|f| f.0).collect::<Vec<_>>() } })
    }).collect()
}

const NO: &str = "это умеет только открытый редактор. Попросите человека открыть проект, сами окно не запускайте: подключение произойдёт само";

pub fn call(p: &mut Place, name: &str, a: &Value) -> Result<Answer, String> {
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    let need = |k: &str| a[k].as_str().map(String::from).ok_or(tf!("нужно поле {k}"));
    let q = forge_core::Query::new(a["filter"].as_str().unwrap_or(""));
    let fits = |t: &str| q.is_empty() || q.score(t) > 0;
    let live = matches!(p, Place::Editor(..));
    // Сцена: названная, открытая или первая в проекте.
    let scene_file = match (a["scene"].as_str(), &*p) { (Some(f), _) => f.to_string(), (_, Place::Editor(_, e)) => e.scene.clone(), (_, Place::Folder(w)) => w.project.main.clone() };
    let ws: &mut Workspace = match p { Place::Editor(_, e) => &mut e.ws, Place::Folder(w) => w };
    let done = |ws: &mut Workspace| -> Result<Answer, String> {
        // Без редактора сохранять больше некому.
        if !live { ws.save_all()?; }
        Ok(Answer::Now(json!({ "ok": true, "problems": ws.validate().len(), "unsaved": ws.dirty_files() })))
    };
    let v = match name {
        "project" => {
            let j = &ws.project;
            let mut v = json!({ "name": j.name, "about": j.about, "root": ws.root.to_string_lossy(), "main": j.main, "tables": j.data, "run": j.run.iter().map(|r| json!({ "name": r.name, "about": r.about })).collect::<Vec<_>>(), "modules": j.modules, "scenes": ws.files.iter().filter(|f| f.ends_with(".scene.json") || f.ends_with(".prefab.json")).collect::<Vec<_>>(), "files": ws.files.len(), "unsaved": ws.dirty_files() });
            if let Place::Editor(w, e) = p { v["open"] = json!({ "scene": e.scene, "picked": format!("{:?}", e.pick), "play": w.resource::<Mode>().play, "paused": w.resource::<Mode>().paused }) }
            v
        }
        "files" => ws.files.iter().filter(|f| fits(f)).take(2000).cloned().collect(),
        "read" => {
            let f = need("file")?;
            if let Some(path) = a["path"].as_str() { return Ok(Answer::Now(ws.doc(&f)?.get(path).ok_or(tf!("в {f} нет {path}"))?)) }
            let t = ws.text(&f)?;
            let (from, n) = (a["from"].as_u64().unwrap_or(1).max(1) as usize, a["lines"].as_u64().unwrap_or(4000) as usize);
            json!(t.lines().skip(from - 1).take(n).collect::<Vec<_>>().join("\n"))
        }
        "write" => { let f = need("file")?; ws.edit(&tf!("Записать {f}"), vec![Op::Text { file: f.clone(), text: need("text")? }])?; ws.save(&f)?; return done(ws) }
        "edit" => {
            let ops: Vec<Op> = serde_json::from_value(a["ops"].clone()).map_err(|e| format!("ops: {e}"))?;
            ws.edit(&s("label"), ops)?;
            return done(ws);
        }
        "search" => json!({ "data": ws.search(&need("text")?, a["limit"].as_u64().unwrap_or(60) as usize), "code": ws.grep(&need("text")?, 60).into_iter().map(|(f, n, t)| format!("{f}:{n}: {t}")).collect::<Vec<_>>() }),
        "rows" => { let c = ws.project.collection(&need("table")?).cloned().ok_or(tl("такой таблицы нет"))?; ws.rows(&c).into_iter().filter(|r| fits(&format!("{} {}", r.1, r.0))).map(|r| json!({ "id": r.0, "label": r.1, "path": r.2 })).collect() }
        "record" => {
            let (t, id) = (need("table")?, need("id")?);
            let c = ws.project.collection(&t).cloned().ok_or(tl("такой таблицы нет"))?;
            let r = ws.rows(&c).into_iter().find(|r| r.0 == id).ok_or(tl("такой записи нет"))?;
            let v = ws.doc(&c.file)?.get(&r.2);
            json!({ "file": c.file, "path": r.2, "value": v, "used": ws.usages(&t, &id).into_iter().map(|u| format!("{}{}", u.0, u.1)).collect::<Vec<_>>() })
        }
        "rename" => { ws.rename_id(&need("table")?, &need("id")?, &need("to")?)?; return done(ws) }
        "check" => json!(ws.validate()),
        "undo" => { let l = ws.travel_mine(true)?; if !live { ws.save_all()?; } json!(l) }
        "redo" => { let l = ws.travel_mine(false)?; if !live { ws.save_all()?; } json!(l) }
        "save" => {
            let n = if a["all"] == true || !live { ws.save_all()? } else { let mine = ws.unsaved_of(&ws.who.clone()); for f in &mine { ws.save(f)? } mine.len() };
            json!({ "saved": n, "unsaved": ws.dirty_files() })
        }
        "changes" => match a["file"].as_str() { Some(f) => json!(forge_core::git::diff(&ws.root, f)?), None => forge_core::git::status(&ws.root)?.into_iter().map(|c| format!("{} {}", c.mark, c.file)).collect() },
        "entities" => {
            let doc = ws.doc(&scene_file)?.to_value();
            let (all, bad) = scene::expand(&doc, &mut |f| ws.doc(f).ok().map(|d| d.to_value()));
            json!({ "scene": scene_file, "problems": bad, "entities": all.iter().map(|e| json!({ "id": e.id, "name": e.name, "parent": e.parent, "on": e.on, "path": e.index.map(scene::path), "components": e.components })).collect::<Vec<_>>() })
        }
        "add_entity" => {
            let id = scene::add(ws, &scene_file, &need("name")?, &s("parent"), if a["components"].is_object() { a["components"].clone() } else { json!({ "transform": {} }) })?;
            if let Some(f) = a["prefab"].as_str() { let i = scene::index(ws, &scene_file, &id)?; ws.edit(tl("Поставить заготовку"), vec![Op::set(&scene_file, &format!("{}/prefab", scene::path(i)), json!(f))])?; }
            if !live { ws.save_all()?; }
            json!({ "id": id, "scene": scene_file })
        }
        "remove_entity" => { scene::remove(ws, &scene_file, &need("id")?)?; return done(ws) }
        "components" => {
            let of = |r: &Registry| r.list.iter().filter(|c| fits(&format!("{} {} {}", c.id, c.title, c.about))).map(|c| json!({ "id": c.id, "about": c.about, "fields": c.fields })).collect::<Value>();
            match p { Place::Editor(w, _) => of(w.resource::<Registry>()), Place::Folder(w) => of(forge_runtime::headless(&w.root, &w.project).world().resource::<Registry>()) }
        }
        "nodes" => {
            let shader = a["of"] != "logic";
            let kinds = if shader { forge_runtime::visual_shader::KINDS } else { forge_runtime::visual_graph::KINDS };
            let list: Vec<Value> = kinds.iter().map(|k| json!({ "kind": k.id, "title": k.title, "in": k.ins.iter().map(|i| (i.0.to_string(), json!(i.2))).collect::<serde_json::Map<_, _>>(), "out": k.outs.iter().map(|o| o.0.trim_start_matches('!')).collect::<Vec<_>>() })).collect();
            let example: Value = serde_json::from_str(include_str!("../templates/new.shader.json")).unwrap();
            json!({ "nodes": list, "note": if shader { tl("links: [узел, выход, узел, вход]. «?»: само подставит место, развёртку или нормаль. Конец графа: surface или plain.") } else { tl("links: [узел, выход, узел, вход]. Порядок действий входит в гнездо do.") }, "example": if shader { example } else { Value::Null } })
        }
        "functions" => {
            let of = |w: &World| w.resource::<host::Calls>().list.iter().filter(|c| fits(&format!("{} {}", c.name, c.help))).map(|c| format!("forge.{}({}): {}", c.name, c.args, c.help)).collect::<Vec<_>>();
            let list = match p { Place::Editor(w, _) => of(w), Place::Folder(w) => of(forge_runtime::headless(&w.root, &w.project).world()) };
            json!({ "functions": list, "example": tl("class Spinner(Script):\n    speed = 3  # поля видны в свойствах\n\n    def start(self): self.t = 0\n    def update(self, dt): self.turn(vec(0, self.speed * dt, 0))\n    def touch(self, who): print(who.name)"), "notes": tl("Поля сущности: pos, rot, scale, vel, name. Сообщения: forge.send(сущность, имя, поле=значение) вызывает функцию с этим именем и отдаёт ей данные.") })
        }
        "simulate" => {
            // Отдельный процесс: зависшая игра не заденет редактор.
            ws.save_all()?;
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let mut c = std::process::Command::new(exe);
            c.arg("simulate").arg(&ws.root).args(["--scene", &scene_file, "--seconds", &a["seconds"].as_f64().unwrap_or(5.0).to_string(), "--press", &a["press"].to_string()]);
            forge_core::git::quiet(&mut c);
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let r = c.output().map_err(|e| e.to_string()).and_then(|out| serde_json::from_slice(&out.stdout).map_err(|_| String::from_utf8_lossy(&out.stderr).chars().take(2000).collect::<String>()));
                let _ = tx.send(r);
            });
            return Ok(Answer::Soon(rx));
        }
        "log" => log::since(a["since"].as_u64().unwrap_or(0)).into_iter().map(|l| json!({ "n": l.n, "level": l.level, "from": l.from, "text": l.text, "times": l.times })).collect(),
        _ => return editor(p, name, a),
    };
    Ok(Answer::Now(v))
}

fn editor(p: &mut Place, name: &str, a: &Value) -> Result<Answer, String> {
    if !TOOLS.iter().any(|t| t.0 == name) { return Err(tf!("инструмента «{name}» нет")) }
    let Place::Editor(w, e) = p else { return Err(NO.into()) };
    let mode = *w.resource::<Mode>();
    let v = match name {
        "play" => { if !mode.play { crate::view::play(w, e) } json!(w.resource::<Mode>().play) }
        "stop" => { if mode.play { crate::view::stop(w, e) } json!(true) }
        "pause" | "step" => { crate::command(w, e, name); json!({ "paused": w.resource::<Mode>().paused }) }
        "press" => {
            if !mode.play { return Err(tl("игра не запущена").into()) }
            host::call(w, "press", &[a["key"].clone(), json!(a["frames"].as_u64().unwrap_or(10))], None)?;
            json!(true)
        }
        "state" => {
            let one = a["name"].as_str();
            if let Some(n) = one {
                let x = host::find(w, n).ok_or(tf!("сущности «{n}» нет"))?;
                return Ok(Answer::Now(show(w, x)));
            }
            let all: Vec<Entity> = w.query::<(Entity, &Parts)>().iter(w).map(|x| x.0).take(300).collect();
            json!({ "play": mode.play, "scene": w.resource::<Level>().file, "entities": all.into_iter().map(|x| json!({ "name": w.get::<Name>(x).map(|n| n.as_str().to_string()), "place": w.get::<Transform>(x).map(level::place) })).collect::<Vec<_>>() })
        }
        "call" => host::call(w, a["name"].as_str().ok_or(tl("нужно поле name"))?, a["args"].as_array().map(Vec::as_slice).unwrap_or(&[]), None)?,
        "screenshot" => {
            use bevy::render::view::screenshot::{Screenshot, save_to_disk};
            let dir = e.ws.root.join(".forge/shots");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let what = a["what"].as_str().unwrap_or("scene");
            if what == "scene" && let Some(s) = a["scene"].as_str() && e.scene != s {
                if !e.ws.files.iter().any(|f| f == s) { return Err(tf!("в проекте нет {s}")) }
                e.open_scene(s);
                return Ok(Answer::Again);
            }
            if what == "scene" && e.scene_size[0] == 0 { e.open(Tab::Scene); return Ok(Answer::Again) }
            if what == "game" && e.game_size[0] == 0 { e.open(Tab::Game); return Ok(Answer::Again) }
            // Имя своё у каждого снимка: двое могут снимать сразу.
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let f = dir.join(format!("{what}-{}.png", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
            let _ = std::fs::remove_file(&f);
            let shot = match what {
                "scene" if e.scene_size[0] > 0 => Screenshot::image(e.scene_image.clone()),
                "game" if e.game_size[0] > 0 => Screenshot::image(e.game_image.clone()),
                "window" => Screenshot::primary_window(),
                x => return Err(tf!("снимка «{x}» нет. Бывают scene, game и window")),
            };
            w.spawn(shot).observe(save_to_disk(f.clone()));
            return Ok(Answer::Shot(f));
        }
        "profile" => {
            let d = w.resource::<bevy::diagnostic::DiagnosticsStore>();
            let all: serde_json::Map<String, Value> = d.iter().filter_map(|d| Some((d.path().to_string(), json!((d.smoothed()? * 1000.0).round() / 1000.0)))).collect();
            json!({ "diagnostics": all, "scripts": w.resource::<script::Cost>().0.iter().map(|(k, v)| json!({ "file": k, "ms": v.0, "calls": v.1 })).collect::<Vec<_>>() })
        }
        "open" => {
            if let (Some(t), Some(id)) = (a["table"].as_str(), a["id"].as_str()) { e.open(Tab::Table(t.into())); e.pick = Pick::Record(t.into(), id.into()); if let Some(p) = a["preview"].as_bool() { (e.want_preview, e.preview, e.seen) = (p, None, 0); if p { e.open(Tab::Scene) } } }
            else if let Some(f) = a["file"].as_str() { match a["path"].as_str() { Some(p) => e.jump(f, p), None => e.open_file(f, None) } }
            else if let Some(id) = a["id"].as_str() { e.pick = Pick::Entities(vec![id.into()]); e.want_preview = false; crate::view::focus(w, e) }
            json!(true)
        }
        "command" => match a["id"].as_str() {
            Some(id) => { if !crate::commands(e).iter().any(|c| c.0 == id) { return Err(tl("такой команды нет").into()) } crate::command(w, e, id); json!(true) }
            None => crate::commands(e).into_iter().map(|c| json!({ "id": c.0, "title": c.1 })).collect(),
        },
        "plugin" => match a["action"].as_str() { Some(n) => crate::plugins::act(e, a["file"].as_str().unwrap_or(""), n, &a["args"])?, None => crate::plugins::abilities(e) },
        "live" => crate::live::tool(e, a)?,
        "build" => {
            if let Some(list) = a["for"].as_str() { crate::build::start(e, list, a["server"] == true, a["zip"] == true, a["run"] == true)? }
            json!(crate::build::look()?.into_iter().map(|r| json!({ "id": r.id, "state": r.state(), "tools": r.lines.iter().map(|l| format!("{} {}", l.0, l.1)).collect::<Vec<_>>() })).collect::<Vec<_>>())
        }
        "run" => {
            match a["name"].as_str() {
                Some("stop") => e.run.stop(),
                // Программы для запуска берутся только из файла проекта: придумать свою команду нейросеть здесь не может.
                Some(n) => { if !e.ws.project.run.iter().any(|r| r.name == n) { return Err(tl("такого запуска нет").into()) } if a["again"] == true || !(e.run.running() && e.run.profile.as_ref().is_some_and(|p| p.name == n)) { crate::run::start_with(e, n, crate::run::vars(&a["vars"])) } }
                None => {}
            }
            json!({ "embedded": e.run.embedded(), "jobs": e.run.jobs.iter().map(|j| json!({ "name": j.name, "ready": j.is_ready, "end": j.end, "tail": j.log.lock().unwrap().iter().rev().take(30).rev().cloned().collect::<Vec<_>>() })).collect::<Vec<_>>() })
        }
        _ => return Err(NO.into()),
    };
    let _ = w.resource::<Game>();
    Ok(Answer::Now(v))
}
fn show(w: &World, x: Entity) -> Value {
    json!({ "name": w.get::<Name>(x).map(|n| n.as_str().to_string()), "place": w.get::<Transform>(x).map(level::place), "components": w.get::<Parts>(x).map(|p| p.0.clone()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_tools_edit_check_and_undo() {
        let dir = std::env::temp_dir().join(format!("forge-tools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("forge.project.json"), r#"{ "format": "forge.project/1", "name": "п", "main": "a.scene.json", "data": [{ "id": "ships", "file": "ships.json", "title": "Корабли", "key": "id", "label": "name", "fields": [{ "key": "hp", "type": "int", "min": 1, "max": 100 }] }] }"#).unwrap();
        std::fs::write(dir.join("ships.json"), "[{ \"id\": \"a\", \"name\": \"А\", \"hp\": 5 }]").unwrap();
        std::fs::write(dir.join("a.scene.json"), r#"{ "format": "forge.scene/1", "entities": [] }"#).unwrap();
        let mut ws = Workspace::open(&dir).unwrap();
        let mut go = |n: &str, a: Value| match call(&mut Place::Folder(&mut ws), n, &a) { Ok(Answer::Now(v)) => Ok(v), Ok(_) => unreachable!(), Err(e) => Err(e) };
        assert_eq!(go("rows", json!({ "table": "ships" })).unwrap()[0]["label"], "А");
        let r = go("edit", json!({ "label": "x", "ops": [{ "do": "set", "file": "ships.json", "path": "/0/hp", "value": 500 }] })).unwrap();
        assert_eq!(r["problems"], 1);
        assert!(std::fs::read_to_string(dir.join("ships.json")).unwrap().contains("500"));
        go("undo", json!({})).unwrap();
        assert!(!std::fs::read_to_string(dir.join("ships.json")).unwrap().contains("500"));
        assert_eq!(go("add_entity", json!({ "name": "Куб", "components": { "mesh": {} } })).unwrap()["id"], "куб");
        assert_eq!(go("entities", json!({})).unwrap()["entities"][0]["name"], "Куб");
        assert!(go("components", json!({ "filter": "camera" })).unwrap().as_array().unwrap().len() > 0);
        assert!(go("write", json!({ "file": "../x.py", "text": "" })).is_err());
        assert!(go("play", json!({})).unwrap_err().contains("редактор"));
    }
}
