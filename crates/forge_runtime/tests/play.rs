//! Игра без окна: сцена, скрипты, физика, навигация, сообщения. Каждый модуль проверяется ещё и на отсутствие.
use bevy::prelude::*;
use forge_core::{Project, scene};
use forge_runtime::{ForgePlugin, Mode, Parts, level, log, script};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

fn place(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("forge-play-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (f, t) in files { std::fs::write(dir.join(f), t).unwrap() }
    dir
}
fn game(root: &std::path::Path, extra: &str) -> App {
    let project = Project::parse(&format!("{{ \"format\": \"forge.project/1\", \"name\": \"проба\" {extra} }}")).unwrap();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin, bevy::asset::AssetPlugin { file_path: root.to_string_lossy().into(), ..default() }, bevy::mesh::MeshPlugin, bevy::diagnostic::DiagnosticsPlugin));
    app.init_asset::<Image>();
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(1.0 / 60.0)));
    app.add_plugins(ForgePlugin { root: root.into(), project, mode: Mode { play: true, ..default() }, headless: true });
    app.finish();
    app.cleanup();
    app
}
fn show(app: &mut App, entities: Value) {
    let (all, bad) = scene::expand(&json!({ "entities": entities }), &mut |_| None);
    assert!(bad.is_empty(), "{bad:?}");
    level::show(app.world_mut(), &all);
}
fn at(app: &mut App, name: &str) -> Vec3 {
    let e = forge_runtime::host::find(app.world_mut(), name).unwrap();
    app.world().get::<Transform>(e).unwrap().translation
}
fn part(app: &mut App, name: &str, id: &str) -> Value {
    let e = forge_runtime::host::find(app.world_mut(), name).unwrap();
    app.world().get::<Parts>(e).unwrap().0.get(id).cloned().unwrap_or_default()
}

#[test]
fn scripts_physics_and_messages_work_together() {
    let root = place("all", &[
        ("ball.py", "class Ball(Script):\n  jumps = 0\n  def touch(self, who):\n    self.jumps += 1\n    forge.send(entity('счёт'), 'hit', by=who.name, n=self.jumps)"),
        ("score.py", "from helper import double\nclass Score(Script):\n  best = 0\n  list = []\n  def start(self): self.pos = double(vec(1, 2, 3))\n  def hit(self, d):\n    self.best = d.n\n    self.entity.set('tag', tags=f'{d.by} {d.n}')"),
        ("helper.py", "def double(x): return x * 2"),
    ]);
    let mut app = game(&root, "");
    show(&mut app, json!([
        { "id": "ground", "name": "пол", "components": { "transform": { "position": [0, -0.5, 0] }, "mesh": { "size": [20, 1, 20] }, "collider": {} } },
        { "id": "ball", "name": "мяч", "components": { "transform": { "position": [0, 3, 0] }, "mesh": { "shape": "sphere" }, "body": {}, "collider": {}, "script": { "file": "ball.py" } } },
        { "id": "s", "name": "счёт", "components": { "script": { "file": "score.py" } } }
    ]));
    for _ in 0..120 { app.update() }
    let y = at(&mut app, "мяч").y;
    assert!((y - 0.5).abs() < 0.05, "мяч лежит на полу: {y}, {:?}", log::since(0));
    assert_eq!(at(&mut app, "счёт"), Vec3::new(2.0, 4.0, 6.0));
    assert_eq!(part(&mut app, "счёт", "tag")["tags"], "пол 1");
    // Правка сцены на ходу: пола нет, мяч падает дальше.
    show(&mut app, json!([{ "id": "ball", "name": "мяч", "components": { "transform": { "position": [0, 3, 0] }, "mesh": { "shape": "sphere" }, "body": {}, "collider": {}, "script": { "file": "ball.py" } } }]));
    for _ in 0..60 { app.update() }
    assert!(at(&mut app, "мяч").y < -1.0);
}

#[test]
fn physics_2d_is_a_separate_world() {
    let mut app = game(&place("flat", &[]), "");
    show(&mut app, json!([
        { "id": "g", "name": "пол", "components": { "sprite": { "size": [20, 1, 0] }, "collider2d": {} } },
        { "id": "b", "name": "ящик", "components": { "transform": { "position": [0, 4, 0] }, "body2d": {}, "collider2d": { "size": [1, 1, 0], "shape": "box" } } }
    ]));
    for _ in 0..150 { app.update() }
    let p = at(&mut app, "ящик");
    assert!((p.y - 1.0).abs() < 0.05, "{p}");
}

#[test]
fn bad_scripts_do_not_stop_the_game() {
    let root = place("bad", &[
        ("loop.py", "class S(Script):\n  def update(self):\n    while True: pass"),
        ("err.py", "class S(Script):\n  def start(self): x = None; x.y = 1"),
        ("jail.py", "class S(Script):\n  def start(self):\n    bad = 0\n    for name in ['open', 'eval', 'exec', '__import__', 'compile', 'globals']:\n      bad += hasattr(forge, name)\n    try: import os\n    except ImportError: bad += 10\n    try: open('x')\n    except NameError: bad += 10\n    self.set('tag', tags=str(bad))"),
        ("good.py", "class S(Script):\n  n = 0\n  def update(self, dt):\n    self.n += 1\n    self.pos = vec(self.n)"),
    ]);
    let mut app = game(&root, "");
    show(&mut app, json!([
        { "id": "a", "components": { "script": { "file": "loop.py" } } }, { "id": "b", "components": { "script": { "file": "err.py" } } },
        { "id": "c", "components": { "script": { "file": "jail.py" } } }, { "id": "d", "components": { "script": { "file": "good.py" } } }, { "id": "e", "components": { "script": { "file": "../../secret.py" } } }
    ]));
    for _ in 0..10 { app.update() }
    assert!(at(&mut app, "d").x >= 9.0);
    assert_eq!(part(&mut app, "c", "tag")["tags"], "20");
    let all: String = log::since(0).into_iter().map(|l| format!("{}: {}\n", l.from, l.text)).collect();
    assert!(all.contains("бесконечный цикл") && all.contains("err.py:2") && all.contains("внутри проекта"), "{all}");
}

#[test]
fn code_changes_without_losing_state() {
    let root = place("hot", &[("s.py", "class S(Script):\n  n = 0\n  def update(self): self.n += 1")]);
    let mut app = game(&root, "");
    show(&mut app, json!([{ "id": "x", "components": { "script": { "file": "s.py" } } }]));
    for _ in 0..41 { app.update() }
    std::thread::sleep(Duration::from_millis(30));
    std::fs::write(root.join("s.py"), "class S(Script):\n  n = 0\n  def update(self): self.pos = vec(self.n, 7, 0)").unwrap();
    for _ in 0..41 { app.update() }
    let p = at(&mut app, "x");
    assert!(p.y == 7.0 && p.x > 30.0, "счёт сохранился: {p}");
}

#[test]
fn debugger_stops_on_a_line_and_goes_on() {
    let root = place("debug", &[("s.py", "class S(Script):\n  hp = 5\n  def update(self, dt):\n    a = 2; b = 0\n    b = a * 3\n    self.pos = vec(b, a, 0)")]);
    let mut app = game(&root, "");
    script::debug(app.world_mut(), script::Debug::Points([("s.py".to_string(), vec![5])].into()));
    show(&mut app, json!([{ "id": "x", "components": { "script": { "file": "s.py" } } }]));
    for _ in 0..5 { app.update() }
    let w = script::debug(app.world_mut(), script::Debug::Where).unwrap_or_else(|| panic!("{:?} {:?}", log::since(0), app.world().resource::<Mode>()));
    assert_eq!((w["file"].as_str(), w["line"].as_i64(), w["vars"]["a"].as_i64(), w["vars"]["self"]["hp"].as_i64()), (Some("s.py"), Some(5), Some(2), Some(5)), "{w}");
    assert!(app.world().resource::<Mode>().paused);
    assert_eq!(at(&mut app, "x"), Vec3::ZERO);
    script::debug(app.world_mut(), script::Debug::Next);
    let w = script::debug(app.world_mut(), script::Debug::Where).unwrap();
    assert_eq!((w["line"].as_i64(), w["vars"]["b"].as_i64()), (Some(6), Some(6)));
    script::debug(app.world_mut(), script::Debug::Points(Default::default()));
    script::debug(app.world_mut(), script::Debug::Resume);
    app.update();
    assert_eq!(at(&mut app, "x"), Vec3::new(6.0, 2.0, 0.0));
}

#[test]
fn agent_walks_around_the_wall() {
    let root = place("nav", &[("go.py", "class S(Script):\n  t = 0\n  side = 0\n  def update(self, dt):\n    self.t += 1\n    if self.t == 10: self.go(vec(6, 0, 0))\n    self.side = max(self.side, abs(self.pos.z))\n  def arrived(self): self.set('tag', tags=f'дошёл {int(self.side)}')")]);
    let mut app = game(&root, "");
    show(&mut app, json!([
        { "id": "ground", "components": { "transform": { "position": [0, -0.5, 0] }, "mesh": { "size": [20, 1, 20] }, "collider": {} } },
        { "id": "wall", "components": { "transform": { "position": [0, 1, 0] }, "mesh": { "size": [1, 2, 10] }, "collider": {} } },
        { "id": "nav", "components": { "navmap": { "size": [20, 6, 20] } } },
        { "id": "bot", "components": { "transform": { "position": [-6, 0, 0] }, "agent": { "speed": 6 }, "script": { "file": "go.py" } } }
    ]));
    for _ in 0..400 { app.update() }
    let p = at(&mut app, "bot");
    let t = part(&mut app, "bot", "tag")["tags"].as_str().unwrap_or("").to_string();
    assert!(p.distance(Vec3::new(6.0, 0.0, 0.0)) < 0.5 && t.starts_with("дошёл 5"), "{p} {t} {:?}", log::since(0));
}

#[test]
fn every_module_can_be_removed() {
    let scene = json!([
        { "id": "x", "components": { "mesh": {}, "collider": {}, "body": {}, "body2d": {}, "agent": {}, "mind": {}, "animator": {}, "stars": {}, "scatter": { "ground": true }, "script": { "file": "s.py" }, "неизвестный": {} } }
    ]);
    for m in ["physics3d", "physics2d", "python", "native", "csharp", "nav", "net", "ai", "jobs", "animation", "stars", "terrain"] {
        let root = place(&format!("off-{m}"), &[("s.py", "class S(Script): pass")]);
        let mut app = game(&root, &format!(", \"modules\": {{ \"{m}\": false }}"));
        show(&mut app, scene.clone());
        for _ in 0..5 { app.update() }
        assert_eq!(at(&mut app, "x").x, 0.0, "{m}");
    }
}

#[test]
fn scene_can_be_edited_while_the_game_runs() {
    let root = place("change", &[("s.py", "class S(Script):\n  def start(self): self.pos = vec(9, 0, 0)")]);
    let mut app = game(&root, "");
    let list = |v: Value| { let (all, bad) = scene::expand(&json!({ "entities": v }), &mut |_| None); assert!(bad.is_empty(), "{bad:?}"); all };
    let old = list(json!([
        { "id": "a", "name": "а", "components": { "tag": { "tags": "раз" } } },
        { "id": "p", "name": "отец", "components": {} }, { "id": "k", "name": "сын", "parent": "p", "components": {} },
        { "id": "dead", "name": "съедено игрой", "components": {} }
    ]));
    level::show(app.world_mut(), &old);
    let find = |app: &mut App, n: &str| forge_runtime::host::find(app.world_mut(), n);
    let (a, dead) = (find(&mut app, "а").unwrap(), find(&mut app, "съедено игрой").unwrap());
    // Игра живёт: сама сдвинула одно и убрала другое.
    app.world_mut().get_mut::<Transform>(a).unwrap().translation.x = 5.0;
    app.world_mut().entity_mut(dead).despawn();
    let new = list(json!([
        { "id": "n", "name": "новый", "parent": "a", "components": { "script": { "file": "s.py" } } },
        { "id": "a", "name": "б", "components": { "tag": { "tags": "два" } } },
        { "id": "k", "name": "сын", "components": {} },
        { "id": "dead", "name": "другое имя", "components": {} }
    ]));
    level::change(app.world_mut(), &old, &new);
    for _ in 0..3 { app.update() }
    assert_eq!(find(&mut app, "б"), Some(a));
    assert_eq!(at(&mut app, "б").x, 5.0, "место, которое выбрала игра, не тронуто");
    assert_eq!(part(&mut app, "б", "tag")["tags"], "два");
    assert_eq!(at(&mut app, "новый").x, 9.0, "у новой сущности заработал скрипт");
    let n = find(&mut app, "новый").unwrap();
    assert_eq!(app.world().get::<ChildOf>(n).unwrap().parent(), a);
    let k = find(&mut app, "сын").unwrap();
    assert!(app.world().get::<ChildOf>(k).is_none() && find(&mut app, "отец").is_none());
    assert!(find(&mut app, "другое имя").is_none(), "убранное игрой не возвращается");
}

#[test]
fn heavy_work_goes_to_other_cores() {
    let root = place("jobs", &[
        ("calc.py", "from near import twice\ndef sum_to(n):\n  s = 0\n  for i in range(n): s += i\n  return twice(s)\ndef forever(x):\n  while True: pass\ndef world(x): return forge.find('x')\ndef shift(p): return p + vec(1, 0, 0)"),
        ("near.py", "def twice(x): return x * 2"),
        ("s.py", "class S(Script):\n  got = {}\n  def start(self):\n    forge.job('calc.py', 'sum_to', 1000, answer='one')\n    forge.job_each('calc.py', 'sum_to', list(range(50)), answer='many')\n    forge.job('calc.py', 'forever', 1, answer='slow', seconds=0.1)\n    forge.job('calc.py', 'world', 1, answer='bad')\n    forge.job('calc.py', 'shift', vec(1, 2, 3), answer='place')\n    forge.job_stop(forge.job('calc.py', 'forever', 1, answer='never', seconds=600))\n  def keep(self, k, v):\n    self.got[k] = v\n    self.set('tag', tags=str(self.got))\n  def one(self, d): self.keep('one', d.result)\n  def many(self, d): self.keep('many', [len(d.result), d.result[3], d.result[49]])\n  def slow(self, d): self.keep('slow', 'долго' in d.error)\n  def bad(self, d): self.keep('bad', 'нет мира' in d.error)\n  def never(self, d): self.keep('never', 1)\n  def place(self, d): self.pos = d.result"),
    ]);
    let mut app = game(&root, "");
    show(&mut app, json!([{ "id": "x", "components": { "script": { "file": "s.py" } } }]));
    let mut worst = 0.0f64;
    for _ in 0..400 {
        let t = std::time::Instant::now();
        app.update();
        worst = worst.max(t.elapsed().as_secs_f64());
        std::thread::sleep(Duration::from_millis(3));
        if app.world().resource::<forge_runtime::jobs::Jobs>().count() == (0, 0) { break }
    }
    for _ in 0..3 { app.update() }
    let t = part(&mut app, "x", "tag")["tags"].as_str().unwrap_or("").to_string();
    for s in ["'one': 999000", "'many': [50, 6, 2352]", "'slow': True", "'bad': True"] { assert!(t.contains(s), "{s}: {t} {:?}", log::since(0)) }
    assert!(!t.contains("never"), "{t}");
    assert_eq!(at(&mut app, "x"), Vec3::new(2.0, 2.0, 3.0));
    assert!(worst < 0.09, "кадр не ждёт задачу: {worst}");
}

#[test]
fn network_game_runs_over_real_udp() {
    let port = 20000 + (std::process::id() % 20000) as u16;
    let player = r#"{ "entities": [{ "id": "p", "components": { "mesh": {} } }] }"#;
    let root = place("net", &[
        ("p.prefab.json", player),
        ("server.py", &format!("class S(Script):\n  def start(self): forge.host_game({port}, 'p.prefab.json')\n  def joined(self, d): self.set('tag', tags=d.name)")),
        ("client.py", &format!("class S(Script):\n  def start(self): forge.join_game('127.0.0.1:{port}', 'p.prefab.json', 'Ким')\n  def update(self):\n    forge.net_input(vec(1, 0, 0), 0, 0, False)\n    m = forge.net_me()\n    if m: self.pos = m.pos")),
    ]);
    let floor = json!({ "id": "f", "components": { "transform": { "position": [0, -0.5, 0] }, "mesh": { "size": [400, 1, 400] }, "collider": {} } });
    let (mut a, mut b) = (game(&root, ""), game(&root, ""));
    show(&mut a, json!([floor, { "id": "s", "components": { "script": { "file": "server.py" } } }]));
    show(&mut b, json!([floor, { "id": "c", "components": { "script": { "file": "client.py" } } }]));
    for _ in 0..240 { a.update(); b.update(); std::thread::sleep(Duration::from_millis(1)) }
    assert_eq!(part(&mut a, "s", "tag")["tags"], "Ким", "{:?}", log::since(0));
    let p = at(&mut b, "c");
    assert!(p.x > 10.0 && p.y.abs() < 0.05, "{p}");
}

/// Мост собирается отдельно (dotnet build csharp), путь к нему в FORGE_CSHARP. Без него проверять нечего.
#[test]
fn csharp_runs_reloads_and_reports_errors() {
    if std::env::var_os("FORGE_CSHARP").is_none() { return eprintln!("пропуск: нет FORGE_CSHARP") }
    let code = |k: &str| format!("public class Mover : Behaviour {{\n  public float Speed = 1; int frames;\n  public override void Start() {{ Entity.Pos = new Vec(1, 0, 0); }}\n  public override void Update(float dt) {{ frames++; Entity.Pos += new Vec(0, {k}, 0); }}\n  void Hit(int n) {{ Entity.Do(\"set\", \"tag\", new {{ tags = $\"{{Entity.Name}} {{n}} {{Speed}} {{frames > 5}}\" }}); }}\n}}") ;
    let root = place("net", &[("mover.cs", &code("1")), ("bad.cs", "class Bad : Behaviour {\n  int x = \"нет\";\n}"), ("boom.cs", "class Boom : Behaviour { public override void Update(float dt) => throw new System.Exception(\"бум\"); }")]);
    let mut app = game(&root, "");
    show(&mut app, json!([
        { "id": "a", "name": "ящик", "components": { "transform": {}, "script": { "file": "mover.cs", "params": { "Speed": 7 } } } },
        { "id": "b", "name": "плохой", "components": { "script": { "file": "bad.cs" } } },
        { "id": "c", "name": "взрыв", "components": { "script": { "file": "boom.cs" } } }
    ]));
    for _ in 0..25 { app.update() }
    let y = at(&mut app, "ящик");
    assert!(y.x == 1.0 && y.y > 5.0, "{y} {:?}", log::since(0));
    std::fs::write(root.join("mover.cs"), code("-100")).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    for _ in 0..50 { app.update() }
    assert!(at(&mut app, "ящик").y < -300.0, "код сменился на ходу {:?}", log::since(0));
    let e = forge_runtime::host::find(app.world_mut(), "ящик").unwrap();
    forge_runtime::host::call(app.world_mut(), "send", &[json!(e.to_bits()), json!("hit"), json!(3)], None).unwrap();
    app.update();
    app.update();
    assert_eq!(part(&mut app, "ящик", "tag")["tags"], "ящик 3 7 True", "{:?}", log::since(0));
    let all = format!("{:?}", log::since(0));
    assert!(all.contains("bad.cs:2") && all.contains("бум") && all.contains("boom.cs:line 1"), "{all}");
}

#[test]
fn a_plugin_in_c_moves_things() {
    let dir = place("c", &[]);
    let end = std::env::consts::DLL_SUFFIX;
    let sdk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/orbit.c");
    let out = dir.join(format!("orbit{end}"));
    let made = if let Some(mut cl) = cc::windows_registry::find("x86_64-pc-windows-msvc", "cl.exe") {
        cl.current_dir(&dir).args(["/nologo", "/LD", "/utf-8"]).arg(&sdk).arg(format!("/Fe{}", out.display())).status()
    } else {
        std::process::Command::new("cc").args(["-shared", "-fPIC", "-O2", "-o"]).arg(&out).arg(&sdk).arg("-lm").status()
    };
    let made = made.is_ok_and(|s| s.success());
    if !made { return eprintln!("пропуск: нет компилятора C") }
    let mut app = game(&dir, "");
    show(&mut app, json!([{ "id": "a", "name": "спутник", "components": { "transform": { "position": [5, 1, 0] }, "script": { "file": format!("orbit{end}") } } }]));
    for _ in 0..60 { app.update() }
    let p = at(&mut app, "спутник");
    assert!((p.distance(Vec3::new(5.0, 1.0, 0.0)) - 2.0).abs() < 0.01 && p.y == 1.0, "{p} {:?}", log::since(0));
}

#[test]
fn a_server_has_ground_and_knows_every_component() {
    let mut app = game(&place("land", &[]), "");
    show(&mut app, json!([
        { "id": "land", "name": "земля", "components": { "terrain": { "seed": 5, "height": 10 } } },
        { "id": "a", "name": "ходок", "components": { "transform": { "position": [500, 60, 300] }, "character": {}, "collider": { "shape": "capsule", "size": [0.8, 1.8, 0.8] }, "particles": {}, "audio": { "file": "x.wav" }, "ui": { "text": "привет" } } }
    ]));
    let id = json!(forge_runtime::host::find(app.world_mut(), "ходок").unwrap().to_bits());
    for _ in 0..400 {
        forge_runtime::host::call(app.world_mut(), "walk", &[id.clone(), json!([1, 0, 0])], None).unwrap();
        app.update();
    }
    let p = at(&mut app, "ходок");
    let ground = forge_runtime::host::call(app.world_mut(), "ground", &[json!(p.x), json!(p.z)], None).unwrap().as_f64().unwrap() as f32;
    assert!((p.y - ground - 0.9).abs() < 0.6, "стоит на земле: {p}, земля {ground}, {:?}", log::since(0));
}

#[test]
fn economy_is_counted_tuned_and_simulated() {
    let shop = "class Shop(Script):\n  gold = 0\n  t = 0\n  def update(self, dt):\n    self.t += dt\n    if self.t < 1: return\n    self.t -= 1\n    pay = forge.knob('награда', 10, 0, 100)\n    self.gold += pay\n    forge.flow('money', 'квесты', pay)\n    forge.flow('money', 'починка', -1)\n    forge.gauge('money.each', 'На игрока', 'Деньги', self.gold)";
    let root = place("economy", &[("shop.py", shop), ("main.scene.json", r#"{ "format": "forge.scene/1", "entities": [{ "id": "s", "name": "лавка", "components": { "script": { "file": "shop.py" } } }] }"#)]);
    let project = Project::parse(r#"{ "format": "forge.project/1", "name": "проба", "main": "main.scene.json" }"#).unwrap();
    let run = |v: Value| forge_runtime::economy::play(&root, &project, "main.scene.json", 0.1, 0.1, &v, &mut |_| true).unwrap();
    let (a, b) = (run(json!({})), run(json!({ "knobs": { "награда": 50 } })));
    let got = |v: &Value| v["flows"].as_array().unwrap().iter().find(|f| f["reason"] == "квесты").unwrap()["in"].as_f64().unwrap();
    assert!((3400.0..=3600.0).contains(&got(&a)), "{a}");
    assert_eq!(got(&b), got(&a) * 5.0);
    assert!(a["history"]["at"].as_array().unwrap().len() >= 6);
    // Без модуля игра живёт, а слова скрипта просто не работают.
    let mut app = game(&root, r#", "modules": { "economy": false }"#);
    show(&mut app, json!([{ "id": "s", "name": "лавка", "components": { "script": { "file": "shop.py" } } }]));
    for _ in 0..90 { app.update() }
    assert!(forge_runtime::host::find(app.world_mut(), "лавка").is_some());
}

#[test]
fn resale_is_not_an_income() {
    let code = "class T(Script):\n  def start(self):\n    forge.active('Аня', 'гараж', 600)\n    forge.deal('Аня', 'мопед', 1, 3500, 'покупка')\n    forge.improve('Аня', 'мопед', 1294, 'ремонт')\n    forge.deal('Аня', 'мопед', -1, 4793, 'продажа')\n    forge.flow('money', 'квест', 21, 'Аня')";
    let root = place("resale", &[("t.py", code)]);
    let mut app = game(&root, r#", "settings": { "economy": { "roles": { "покупка": "capital", "продажа": "sale", "ремонт": "upkeep", "квест": "reward" } } }"#);
    show(&mut app, json!([{ "id": "t", "name": "т", "components": { "script": { "file": "t.py" } } }]));
    app.update();
    let v = app.world().resource::<forge_runtime::economy::People>().look(true);
    assert_eq!((&v["net"], &v["players"]), (&json!(2.0), &json!(1)), "{v}");
    assert_eq!(app.world().resource::<forge_runtime::economy::Economy>().0.net("money"), 20.0);
}

#[test]
fn a_server_answers_the_editor() {
    use forge_live::client::Link;
    let key = forge_live::secret();
    // Порт 0 нельзя: ответ о нём придёт в журнал, а тесту он нужен сразу.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let root = place("live", &[("a.py", "class A(Script):\n  def start(self): self.tax = forge.knob('налог', 0.1, 0, 1)\n  def update(self, dt): forge.flow('money', 'дождь', 1)\n  def hello(self, d): self.pos = vec(d.x, 0, 0)"), ("main.scene.json", r#"{ "format": "forge.scene/1", "entities": [{ "id": "s", "name": "куб", "components": { "script": { "file": "a.py" } } }] }"#)]);
    let mut app = game(&root, r#", "main": "main.scene.json", "settings": { "economy": { "scene": "main.scene.json" } }"#);
    forge_runtime::economy::live::open(&mut app, port, &key);
    show(&mut app, json!([{ "id": "s", "name": "куб", "components": { "transform": {}, "script": { "file": "a.py" } } }]));
    for _ in 0..5 { app.update() }
    let link = Link::new(&format!("http://127.0.0.1:{port}/forge"), &key).unwrap();
    let mut ask = |q: Value| { let r = link.send(q); loop { app.update(); if let Ok(v) = r.try_recv() { return v } } };
    assert_eq!(ask(json!({ "op": "hello" })).unwrap()["knobs"][0]["key"], "налог");
    let row = ask(json!({ "op": "rows", "table": "entities" })).unwrap()["rows"][0].clone();
    assert_eq!(row["name"], "куб");
    ask(json!({ "op": "act", "action": "send", "args": { "to": "куб", "name": "hello", "data": "{\"x\": 7}" } })).unwrap();
    ask(json!({ "op": "tune", "key": "налог", "value": 0.5 })).unwrap();
    assert!(ask(json!({ "op": "tune", "key": "налог", "value": 5 })).is_err());
    assert_eq!(ask(json!({ "op": "rows", "table": "entities" })).unwrap()["rows"][0]["x"], 7.0);
    let id = ask(json!({ "op": "simulate", "hours": 0.05, "step": 0.5, "variants": [{ "name": "а" }, { "name": "б" }] })).unwrap();
    let v = loop { let v = ask(json!({ "op": "job", "id": id })).unwrap(); if v["state"] != "run" { break v } };
    assert_eq!(v["variants"].as_array().map(Vec::len), Some(2), "{v}");
}

/// Замер, а не проверка: cargo test -p forge_runtime --test play cores -- --ignored --nocapture
#[test]
#[ignore]
fn cores_make_it_faster() {
    let root = place("cores", &[
        ("calc.py", "def work(n):\n  s = 0\n  for i in range(n): s += i % 7\n  return s\ndef all(l): return [work(n) for n in l]"),
        ("s.py", "class S(Script):\n  def start(self): forge.job('calc.py', 'all', [200000] * 24, seconds=60)\n  def job(self, d):\n    print('один кусок', d.seconds, d.error)\n    forge.job_each('calc.py', 'work', [200000] * 24, answer='each', seconds=60)\n  def each(self, d): print('списком', d.seconds, d.error)"),
    ]);
    let mut app = game(&root, "");
    // Потоков столько же, сколько в настоящей игре: пробное приложение берёт те же настройки.
    show(&mut app, json!([{ "id": "x", "components": { "script": { "file": "s.py" } } }]));
    let mut seen = 0;
    for _ in 0..20000 {
        app.update();
        std::thread::sleep(Duration::from_millis(2));
        for l in log::since(seen) { seen = l.n; println!("{}: {}", l.from, l.text); }
        if app.world().resource::<forge_runtime::jobs::Jobs>().count() == (0, 0) && log::since(0).iter().any(|l| l.text.starts_with("списком")) { break }
    }
    println!("потоков: {}", bevy::tasks::AsyncComputeTaskPool::get().thread_num());
}
