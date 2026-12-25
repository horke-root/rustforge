//! Поиск инструментов и проверка версий: настройка человека, переменная среды, PATH, обычные места.
//! Порядок и смысл из `validate_build_tool` в `android_support.py` движка O3DE, но сразу видно всё, чего не хватает, а не первую ошибку.
//! Copyright (c) Contributors to the Open 3D Engine Project, SPDX-License-Identifier: Apache-2.0 OR MIT.
use crate::platform::{self, Platform, Tool};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug)]
pub struct Found {
    pub tool: Tool,
    pub dir: Option<PathBuf>,
    pub version: String,
    /// Чем не подходит. Пусто: всё хорошо.
    pub bad: String,
}
impl Found {
    pub fn ok(&self) -> bool {
        self.bad.is_empty()
    }
}

/// Личная папка настроек: та же, что у редактора.
pub fn home() -> PathBuf {
    ["FORGE_HOME", "USERPROFILE", "HOME"].iter().find_map(std::env::var_os).map(PathBuf::from).unwrap_or_default().join(".forge")
}
/// Пути, указанные руками: `forge tool ndk путь`.
pub fn own() -> BTreeMap<String, String> {
    std::fs::read_to_string(home().join("tools.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}
pub fn set(id: &str, dir: &str) -> Result<(), String> {
    if !platform::all()?.iter().any(|p| p.tools.iter().any(|t| t.id == id)) { return Err(format!("инструмента «{id}» нет, список: forge platforms")) }
    let mut all = own();
    if dir.is_empty() { all.remove(id); } else { all.insert(id.into(), dir.into()); }
    std::fs::create_dir_all(home()).and_then(|_| std::fs::write(home().join("tools.json"), serde_json::to_string_pretty(&all).unwrap())).map_err(|e| e.to_string())
}
/// Исходники движка: из них собирают проигрыватель.
pub fn source() -> Result<PathBuf, String> {
    let near = std::env::current_exe().unwrap_or_default();
    let own = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    std::env::var_os("FORGE_SOURCE").map(PathBuf::from).into_iter().chain(near.ancestors().map(PathBuf::from)).chain(own.ancestors().map(PathBuf::from))
        .find(|d| d.join("crates/forge_player/Cargo.toml").exists()).ok_or("нет исходников движка: укажите FORGE_SOURCE".into())
}
pub fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Подстановки «${имя}». Незнакомое имя: ошибка, а не пустая строка.
pub fn fill(s: &str, vars: &BTreeMap<String, String>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("${") {
        out += &rest[..i];
        let end = rest[i..].find('}').ok_or(format!("«{s}»: нет закрывающей скобки"))? + i;
        out += vars.get(&rest[i + 2..end]).ok_or(format!("«{s}»: неизвестно, что такое {}", &rest[i + 2..end]))?;
        rest = &rest[end + 1..];
    }
    Ok(out + rest)
}
/// Числа версии: «27.2.12479018» и «android-35» сравниваются по порядку.
fn numbers(s: &str) -> Vec<u32> {
    let v: Vec<u32> = s.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    // Старая запись Java: 1.8 это 8.
    if v.len() > 1 && v[0] == 1 && s.trim().starts_with("1.8") { v[1..].to_vec() } else { v }
}
/// Первое число с точками в ответе программы.
fn first_version(s: &str) -> String {
    s.split(|c: char| !(c.is_ascii_digit() || c == '.')).find(|w| w.starts_with(|c: char| c.is_ascii_digit())).unwrap_or_default().trim_end_matches('.').into()
}
/// Раскрывает звёздочки в папках, самые новые первыми.
fn glob(place: &str) -> Vec<PathBuf> {
    let mut list = vec![PathBuf::new()];
    for part in place.split('/') {
        list = list.into_iter().flat_map(|d| {
            if part != "*" { return vec![if d.as_os_str().is_empty() { PathBuf::from(format!("{part}/")) } else { d.join(part) }] }
            let mut all: Vec<PathBuf> = std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()).collect();
            all.sort_by_key(|p| std::cmp::Reverse(numbers(&p.file_name().unwrap_or_default().to_string_lossy())));
            all
        }).collect();
    }
    list
}
/// Версия библиотеки из Cargo.lock.
fn locked(lock: &str, name: &str) -> Option<String> {
    let at = lock.find(&format!("name = \"{name}\""))?;
    Some(lock[at..].split("version = \"").nth(1)?.split('"').next()?.into())
}

/// Постоянные подстановки: они нужны и поиску, и сборке.
pub fn vars() -> BTreeMap<String, String> {
    let env = |k: &str| std::env::var(k).unwrap_or_default().replace('\\', "/");
    let src = source().map(|s| slash(&s)).unwrap_or_default();
    let tools = std::env::var("FORGE_TOOLS").unwrap_or(format!("{src}/tools/bin")).replace('\\', "/");
    let host = match platform::host() { "macos" => "darwin", h => h };
    BTreeMap::from([
        ("exe", std::env::consts::EXE_SUFFIX.into()), ("host", format!("{host}-x86_64")), ("source", src), ("tools", tools),
        ("home", if cfg!(windows) { env("USERPROFILE") } else { env("HOME") }), ("local", env("LOCALAPPDATA")), ("programs", env("ProgramFiles")),
        ("forge", std::env::current_exe().map(|e| slash(&e)).unwrap_or_default()),
        // Unity ставит те же SDK, NDK и JDK: второй раз качать незачем.
        ("unity", format!("{}/Unity/Hub/Editor/*/Editor/Data/PlaybackEngines/AndroidPlayer", env("ProgramFiles"))),
    ].map(|(k, v)| (k.to_string(), v)))
}

/// Ищет всё, что нужно системе. Найденные папки добавляет в подстановки под их именами.
pub fn find(p: &Platform, vars: &mut BTreeMap<String, String>) -> Vec<Found> {
    let own = own();
    let lock = std::fs::read_to_string(Path::new(&vars["source"]).join("Cargo.lock")).unwrap_or_default();
    let mut out: Vec<Found> = vec![];
    let mut queue: Vec<Tool> = p.tools.iter().filter(|t| p.cross() || !t.cross).cloned().collect();
    // Одни инструменты лежат внутри других: сначала те, на кого ссылаются.
    queue.sort_by_key(|t| t.places.iter().any(|x| p.tools.iter().any(|o| o.id != t.id && x.contains(&format!("${{{}}}", o.id)))));
    for tool in queue {
        // Указанное руками не подменяем найденным: человек должен увидеть, что путь неверный.
        let mut look: Vec<PathBuf> = vec![];
        let hand = own.get(&tool.id);
        if let Some(d) = hand { look.push(d.into()) } else {
            look.extend(tool.env.iter().filter_map(std::env::var_os).map(PathBuf::from));
            if tool.path { look.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths).collect::<Vec<_>>()) }
            look.extend(tool.places.iter().filter_map(|x| fill(x, vars).ok()).flat_map(|x| glob(&x)));
        }
        let file = fill(&tool.file, vars).unwrap_or_default();
        let want = locked(&lock, &tool.lock).filter(|_| !tool.lock.is_empty());
        let mut f = Found { bad: "нет".into(), dir: None, version: String::new(), tool };
        if let Some(d) = hand { f.bad = format!("в папке {d} нет {file}") }
        for d in look.into_iter().filter(|d| d.join(&file).exists()) {
            let v = version(&f.tool, &d, &file);
            let bad = match &want {
                Some(w) if v != *w => format!("версия {v}, а нужна ровно {w}"),
                None if !f.tool.min.is_empty() && numbers(&v) < numbers(&f.tool.min) => format!("версия {v}, а нужна {} или новее", f.tool.min),
                _ => String::new(),
            };
            // Старая версия не мешает поискать дальше, но в отчёт попадёт первая найденная.
            if f.dir.is_none() || bad.is_empty() { (f.dir, f.version, f.bad) = (Some(d), v, bad) }
            if f.ok() { break }
        }
        f.tool.how = f.tool.how.replace("${lock}", want.as_deref().unwrap_or(""));
        if let Some(d) = f.dir.as_ref().filter(|_| f.ok()) { vars.insert(f.tool.id.clone(), slash(d)); }
        out.push(f);
    }
    out.sort_by_key(|f| p.tools.iter().position(|t| t.id == f.tool.id));
    out
}
fn version(t: &Tool, dir: &Path, file: &str) -> String {
    if !t.run.is_empty() {
        let mut c = Command::new(dir.join(file));
        forge_core::git::quiet(c.args(&t.run));
        return c.output().map(|o| first_version(&(String::from_utf8_lossy(&o.stdout) + String::from_utf8_lossy(&o.stderr)))).unwrap_or_default();
    }
    if let Some(f) = &t.from {
        let text = std::fs::read_to_string(dir.join(&f.file)).unwrap_or_default();
        return text.lines().find_map(|l| l.strip_prefix(&f.after)).map(first_version).unwrap_or_default();
    }
    dir.file_name().map(|n| first_version(&n.to_string_lossy())).unwrap_or_default()
}
/// Чего не хватает для этапа: player собирает проигрыватель, game упаковывает игру.
pub fn missing(list: &[Found], stage: &str) -> Result<(), String> {
    let bad: Vec<String> = list.iter().filter(|f| !f.ok() && !f.tool.optional && (if f.tool.stage.is_empty() { "player" } else { &f.tool.stage }) == stage)
        .map(|f| format!("{}: {}. {}", f.tool.title, f.bad, f.tool.how)).collect();
    if bad.is_empty() { Ok(()) } else { Err(bad.join("\n") + "\nСвой путь: forge tool имя папка") }
}
/// Стандартная библиотека Rust для системы: её ставит rustup.
pub fn target(triple: &str) -> Result<(), String> {
    let root = crate::run(Command::new("rustc").args(["--print", "sysroot"])).map_err(|_| "нет Rust: поставьте с https://rustup.rs".to_string())?;
    if Path::new(root.trim()).join("lib/rustlib").join(triple).join("lib").exists() { Ok(()) } else { Err(format!("rustup target add {triple}")) }
}

/// Ответ вместо pkg-config: при сборке с другой системы библиотеки лежат в одной папке, спросить о них некого.
pub fn pkg_config(args: &[String], dir: &str) -> String {
    if args.iter().any(|a| a == "--modversion") { return "1.24.0".into() }
    let has = |s: &str| args.iter().any(|a| a.contains(s));
    format!("-L{dir} -l{}", if has("alsa") { "asound" } else if has("wayland") { "wayland-client" } else { "udev" })
}

#[test]
fn versions_and_names_are_understood() {
    assert!(numbers("27.2.12479018") > numbers("26") && numbers("android-9") < numbers("android-35") && numbers("1.8.0_202") < numbers("11"));
    assert_eq!(first_version("openjdk version \"17.0.9\" 2023"), "17.0.9");
    assert_eq!(first_version("wasi-sdk-35.0-x86_64-windows"), "35.0");
    let v = BTreeMap::from([("a".to_string(), "1".to_string())]);
    assert_eq!(fill("x${a}y${a}", &v).unwrap(), "x1y1");
    assert!(fill("${b}", &v).is_err() && fill("${a", &v).is_err());
    assert_eq!(locked("[[package]]\nname = \"x\"\nversion = \"0.2.1\"\n", "x").unwrap(), "0.2.1");
    assert!(pkg_config(&["--libs".into(), "alsa >= 1".into()], "/l").ends_with("-lasound"));
}
#[test]
fn a_tool_is_checked_for_age() {
    let dir = std::env::temp_dir().join(format!("forge-tool-{}", std::process::id()));
    for v in ["sdk-9.0", "sdk-30.1", "sdk-7"] { std::fs::create_dir_all(dir.join(v)).unwrap(); std::fs::write(dir.join(v).join("cc"), "").unwrap() }
    let look = |min: &str| {
        let t = Tool { id: "cc".into(), title: "Компилятор".into(), file: "cc".into(), places: vec![format!("{}/*", slash(&dir))], min: min.into(), how: "скачайте".into(), ..Default::default() };
        let mut v = BTreeMap::from([("source".to_string(), String::new())]);
        (find(&Platform { id: "x".into(), tools: vec![t], ..Default::default() }, &mut v), v)
    };
    let (f, v) = look("12");
    assert!(f[0].ok() && f[0].version == "30.1" && v["cc"].ends_with("sdk-30.1"));
    let (f, v) = look("40");
    assert!(!v.contains_key("cc") && missing(&f, "player").unwrap_err().contains("скачайте") && missing(&f, "game").is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}
