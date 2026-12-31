//! Командная строка: новый проект, проверка, симуляция, сборка, пакеты, MCP.
use forge_core::{lang::{say, tl}, tf};
use forge_core::{Project, Workspace, packages, project};
use serde_json::Value;
use std::path::{Path, PathBuf};

const HELP: &str = "forge [папка]                                редактор
forge [папка] --menu build                    только окно сборки, рядом с редактором
forge new папка [--template empty|3d|2d|net|csharp]  новый проект
forge check [папка]                           проверить данные
forge simulate [папка] --scene файл --seconds 10 [--press '[[60,\"Space\",5]]']
forge run папка имя [ключ=значение…]           запуск из проекта без редактора: сервер, несколько клиентов
forge export папка куда                       собрать готовую игру
             [--for windows,linux,web,android] для каких систем
             [--server] сервер без окна  [--zip] архив  [--strict] не собирать с ошибками в данных
             [--rebuild] собрать проигрыватель заново  [--debug]  [--abi x86_64]  [--run] запустить
forge platforms                               системы и чего не хватает для сборки
forge build система [--debug] [--abi x86_64]  собрать проигрыватель
forge tool имя [папка]                        указать, где лежит инструмент
forge serve папка                             показать игру для браузера
forge add имя адрес_git [версия]              подключить пакет
forge install                                 скачать пакеты из проекта
forge mcp [папка]                             сервер MCP для нейросети
forge show [папка]                            показать уже открытый редактор, новый не запускать
forge api                                     справочник функций и компонентов";

/// Полный путь без «\\\\?\\», который понимают не все программы.
pub fn root(p: &Path) -> Result<PathBuf, String> {
    let r = p.canonicalize().map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(r.to_str().and_then(|s| s.strip_prefix(r"\\?\")).map(PathBuf::from).unwrap_or(r))
}
/// Проект в этой папке или выше.
pub fn near() -> Option<PathBuf> {
    std::env::current_dir().ok()?.ancestors().find(|d| d.join(project::FILE).exists()).map(PathBuf::from)
}
macro_rules! sample {
    ($d:literal: $($f:literal),*) => { &[$(($f, include_str!(concat!("../../../samples/", $d, "/", $f)))),*] };
}
type Files = &'static [(&'static str, &'static str)];
fn template(n: &str) -> Option<Files> {
    Some(match n {
        "3d" => sample!("hello3d": "forge.project.json", "main.scene.json", "box.prefab.json", "follow.py", "guard.py", "blink.graph.json"),
        "2d" => sample!("platformer": "forge.project.json", "level1.scene.json", "enemies.json", "camera.py", "player.py", "enemy.py"),
        "csharp" => sample!("csharp": "forge.project.json", "main.scene.json", "Swarm.cs"),
        "net" => sample!("arena": "forge.project.json", "arena.prefab.json", "player.prefab.json", "server.scene.json", "client.scene.json", "server.py", "client.py"),
        "empty" => &[("forge.project.json", "{\n  \"format\": \"forge.project/1\",\n  \"name\": \"Новая игра\",\n  \"main\": \"main.scene.json\"\n}\n"), ("main.scene.json", "{\n  \"format\": \"forge.scene/1\",\n  \"entities\": [\n    { \"id\": \"camera\", \"name\": \"Камера\", \"components\": { \"transform\": { \"position\": [0, 3, 10], \"rotation\": [-12, 0, 0] }, \"camera\": {} } },\n    { \"id\": \"sun\", \"name\": \"Солнце\", \"components\": { \"transform\": { \"rotation\": [-50, 30, 0] }, \"light\": { \"kind\": \"sun\" } } }\n  ]\n}\n")],
        _ => return None,
    })
}

/// Справочник из самого кода: описание не может разойтись с делом.
pub fn api() -> String {
    use forge_runtime::{Registry, host::Calls};
    use std::fmt::Write;
    let app = forge_runtime::headless(Path::new("."), &Project { format: project::FORMAT.into(), ..Default::default() });
    let w = app.world();
    let mut out = String::from("# Справочник Forge\n\nСоздан командой `forge api`, руками не править.\n\n## Функции для скриптов\n\nОдинаковы для Python, C#, плагинов и MCP.\n\n| Функция | Что делает |\n| --- | --- |\n");
    let line = |s: &str| s.replace('|', "\\|").replace('\n', " ");
    for c in &w.resource::<Calls>().list { let _ = writeln!(out, "| `{}({})` | {} |", c.name, c.args, line(c.help)); }
    out += "\n## Компоненты сущностей\n";
    for c in &w.resource::<Registry>().list {
        let _ = write!(out, "\n### `{}`: {}\n\n{}\n", c.id, c.title, c.about);
        if !c.fields.is_empty() { out += "\n| Поле | Название | По умолчанию | Пояснение |\n| --- | --- | --- | --- |\n" }
        for f in &c.fields { let _ = writeln!(out, "| `{}` | {} | {} | {} |", f.key, line(&f.title), f.default.as_ref().map(|d| format!("`{}`", line(&d.to_string()))).unwrap_or_default(), line(&f.help)); }
    }
    out += "\n## Инструменты MCP\n\n| Инструмент | Поля | Что делает |\n| --- | --- | --- |\n";
    for (n, about, fields) in crate::tools::TOOLS { let _ = writeln!(out, "| `{n}` | {} | {} |", fields.iter().map(|f| format!("`{}`{}", f.0, if f.3 { "" } else { "?" })).collect::<Vec<_>>().join(", "), line(about)); }
    out
}
#[test]
fn the_reference_is_fresh() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/api.md");
    let new = api();
    let old = std::fs::read_to_string(&file).unwrap_or_default().replace('\r', "");
    if old != new { std::fs::write(&file, new).unwrap(); panic!("справочник обновлён, добавьте docs/api.md в коммит") }
}

/// Ключи без значения.
const FLAGS: &[&str] = &["--server", "--zip", "--strict", "--rebuild", "--debug", "--run"];
pub fn run(a: &[String]) -> Option<Result<(), String>> {
    // Сборка для Linux с другой системы спрашивает о библиотеках у нас.
    if let Ok(d) = std::env::var("FORGE_AS_PKG_CONFIG") { println!("{}", forge_build::tools::pkg_config(a, &d)); return Some(Ok(())) }
    let after = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let free: Vec<&String> = { let mut skip = false; a.iter().skip(1).filter(|x| { if skip { skip = false; return false } if x.starts_with("--") { skip = !FLAGS.contains(&x.as_str()); return false } true }).collect() };
    let here = || free.first().map(PathBuf::from).or_else(near).ok_or(tl("проект не найден").to_string()).and_then(|p| root(&p));
    Some(match a.first()?.as_str() {
        "help" | "--help" | "-h" => { println!("{}", tl(HELP)); Ok(()) }
        "new" => new(free.first().map(Path::new), &after("--template").unwrap_or("empty".into())),
        "api" => { print!("{}", api()); Ok(()) }
        "check" => here().and_then(|r| check(&r)),
        "show" => here().and_then(|r| if crate::mcp::show(&r, None, std::time::Duration::ZERO) { Ok(()) } else { Err(tl("редактор с этим проектом не открыт").into()) }),
        "run" => forge_run::command(&free.iter().map(|x| x.as_str()).collect::<Vec<_>>()),
        "mcp" => here().and_then(|r| crate::mcp::stdio(&r)),
        "simulate" => here().and_then(|r| {
            let p = Project::load(&r)?;
            let press: Vec<(u32, String, u32)> = after("--press").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
            let v: Value = forge_runtime::simulate(&r, &p, &after("--scene").unwrap_or(p.main.clone()), after("--seconds").and_then(|s| s.parse().ok()).unwrap_or(5.0), &press);
            println!("{v}");
            Ok(())
        }),
        "export" => match (free.first(), free.get(1)) { (Some(f), Some(t)) => root(Path::new(f)).and_then(|f| export(&f, Path::new(t), a)), _ => Err(tl(HELP).into()) },
        "platforms" => platforms(),
        "build" => match free.first() { Some(p) => forge_build::platform::get(p).and_then(|p| forge_build::make::make(&p, &after("--abi").unwrap_or_default(), a.iter().any(|x| x == "--debug"))).map(|_| ()), None => Err(tl(HELP).into()) },
        "tool" => match free.first() { Some(n) => forge_build::tools::set(n, free.get(1).map_or("", |s| s)), None => Err(tl(HELP).into()) },
        "serve" => match free.first() { Some(d) => root(Path::new(d)).and_then(|d| forge_build::serve::run(&d, 8080)), None => Err(tl(HELP).into()) },
        "add" => match (free.first(), free.get(1)) { (Some(n), Some(u)) => near().ok_or(tl("проект не найден").into()).and_then(|r| packages::add(&r, n, u, free.get(2).map_or("", |s| s))).map(|l| println!("{l}")), _ => Err(tl(HELP).into()) },
        "install" => here().and_then(|r| packages::install(&r)).map(|l| println!("{l}")),
        _ => return None,
    })
}
fn new(dir: Option<&Path>, t: &str) -> Result<(), String> {
    let dir = dir.ok_or(tl(HELP))?;
    let files = template(t).ok_or(tl("шаблоны: empty, 3d, 2d, net, csharp"))?;
    if dir.join(project::FILE).exists() { return Err(tf!("в {} уже есть проект", dir.display())) }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for (f, text) in files { std::fs::write(dir.join(f), text).map_err(|e| format!("{f}: {e}"))? }
    std::fs::write(dir.join(".gitignore"), ".forge/\nbuild/\npackages/\n").map_err(|e| e.to_string())?;
    println!("{}", tf!("Готово. Откройте: forge {}", dir.display()));
    Ok(())
}
fn check(r: &Path) -> Result<(), String> {
    let mut ws = Workspace::open(r)?;
    let mut list = ws.validate();
    for f in ws.files.clone() {
        let build: fn(&Value) -> Result<String, String> = if f.ends_with(".graph.json") { forge_runtime::visual_graph::to_python } else if forge_runtime::visual_shader::is(&f) { forge_runtime::visual_shader::to_wesl } else { continue };
        if let Err(e) = ws.doc(&f).map(|d| d.to_value()).and_then(|g| build(&g)) { list.push(forge_core::Problem { file: f, path: String::new(), line: 1, what: e }) }
    }
    for p in &list { println!("{}:{}: {}", p.file, p.line, say(&p.what)) }
    if list.is_empty() { println!("{}", tf!("Ошибок нет")); Ok(()) } else { Err(tf!("Ошибок: {}", list.len())) }
}

/// Мост C#: лежит рядом с движком, в игру попадает, только если в ней есть скрипты на C#.
fn bridge() -> Option<PathBuf> {
    forge_runtime::dotnet::bridge_file().and_then(|f| f.parent().map(PathBuf::from))
}
/// Собирает игру для одной или нескольких систем: `--for windows,web`. Когда систем несколько, у каждой своя папка.
fn export(from: &Path, to: &Path, a: &[String]) -> Result<(), String> {
    use forge_build::{Job, device, export, platform};
    let has = |k: &str| a.iter().any(|x| x == k);
    let after = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned().unwrap_or_default();
    if has("--strict") { check(from)? }
    let what = after("--for");
    // Опечатка в последней системе должна быть видна сразу, а не после сборки первых трёх.
    let list: Vec<(&str, platform::Platform)> = what.split(',').map(|id| platform::get(id).map(|p| (id, p))).collect::<Result<_, _>>()?;
    let cpu = after("--abi");
    if !cpu.is_empty() && !list.iter().any(|(_, p)| p.build(&cpu).is_ok()) { list[0].1.build(&cpu)?; }
    let many = list.len() > 1;
    for (id, p) in list {
        // Процессор указывают ради одной из систем: у остальных остаётся обычный.
        let abi = if p.build(&cpu).is_ok() { cpu.clone() } else { String::new() };
        let to = if many { to.join(id) } else { to.into() };
        let j = Job { from: from.into(), to, platform: p, abi, server: has("--server"), zip: has("--zip"), debug: has("--debug"), rebuild: has("--rebuild"), csharp: bridge() };
        let done = root(&export::export(&j)?)?;
        println!("{}", tf!("Готово: {}", done.display()));
        if has("--run") { device::start(&j, &export::collect(from, &j.platform, j.server, None)?, &done)? }
    }
    Ok(())
}
/// Что умеет каждая система и чего не хватает на этом компьютере.
fn platforms() -> Result<(), String> {
    for r in crate::build::look()? {
        println!("{} ({}): {}", say(&r.title), r.id, say(r.state()));
        for (mark, line) in r.lines { println!("  {mark} {}", say(line)) }
    }
    Ok(())
}
