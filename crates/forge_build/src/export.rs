//! Готовая игра: проигрыватель нужной системы и файлы проекта. Что и как складывать, решает `settings.export` проекта, ключи команды важнее.
//! Устройство из `export_project.py` движка O3DE: раскладки «игра» и «сервер», добавочные и лишние файлы, архив.
//! Copyright (c) Contributors to the Open 3D Engine Project, SPDX-License-Identifier: Apache-2.0 OR MIT.
use crate::platform::Platform;
use crate::{NOTICE, io, make};
use forge_core::{Project, disk, project};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Список файлов прошлой сборки: по нему убираем лишнее, а чужое в папке не трогаем.
pub const LIST: &str = "forge.export.json";

#[derive(Clone, Debug, Default)]
pub struct Job {
    pub from: PathBuf,
    pub to: PathBuf,
    pub platform: Platform,
    pub abi: String,
    /// Сервер без окна вместо игры.
    pub server: bool,
    pub zip: bool,
    pub debug: bool,
    /// Собрать проигрыватель заново. Без этого берётся готовый, а если его нет, собирается.
    pub rebuild: bool,
    /// Мост C#: библиотека движка, если в игре есть скрипты на C#.
    pub csharp: Option<PathBuf>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    File(PathBuf),
    Text(String),
}
/// Файлы игры для одной системы. Одинаковы для папки, браузера и телефона.
#[derive(Clone, Debug, Default)]
pub struct Package {
    pub project: Project,
    pub files: BTreeMap<String, Source>,
    pub notes: Vec<String>,
}

/// «*.png» по имени файла, «docs/*» по всему пути. Звёздочка: сколько угодно любых букв.
pub fn like(pattern: &str, file: &str) -> bool {
    fn go(p: &[u8], s: &[u8]) -> bool {
        match p.split_first() {
            None => s.is_empty(),
            Some((b'*', rest)) => (0..=s.len()).any(|i| go(rest, &s[i..])),
            Some((c, rest)) => s.first() == Some(c) && go(rest, &s[1..]),
        }
    }
    let name = if pattern.contains('/') { file } else { file.rsplit('/').next().unwrap() };
    go(pattern.to_lowercase().as_bytes(), name.to_lowercase().as_bytes())
}
/// Поля второго поверх первого, вложенные объекты вместе.
fn merge(a: &mut Map<String, Value>, b: &Map<String, Value>) {
    for (k, v) in b {
        match (a.get_mut(k), v) { (Some(Value::Object(x)), Value::Object(y)) => merge(x, y), _ => { a.insert(k.clone(), v.clone()); } }
    }
}
fn words(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}

/// Отбирает файлы проекта. `out`: папка сборки, она может лежать внутри проекта.
pub fn collect(from: &Path, p: &Platform, server: bool, out: Option<&Path>) -> Result<Package, String> {
    let project = Project::load(from)?;
    let set = project.settings.get("export").cloned().unwrap_or_default();
    let mut skip = words(&set["exclude"]);
    skip.extend(p.ignore.clone());
    // Серверу не слышно и не видно: звуки не берём, остальное может понадобиться физике.
    if server { skip.extend(if set["server"]["exclude"].is_array() { words(&set["server"]["exclude"]) } else { vec!["*.ogg".into(), "*.wav".into()] }) }
    let keep = words(&set["include"]);
    let all = project::files(from, &project.ignore);
    let mut x = Package::default();
    let (mut sharp, mut native) = (false, false);
    for f in all {
        if out.is_some_and(|o| from.join(&f).starts_with(o)) || f.starts_with("editor/") || f.contains("/editor/") { continue }
        sharp |= f.ends_with(".cs");
        native |= [".dll", ".so", ".dylib"].iter().any(|e| f.ends_with(e));
        if skip.iter().any(|s| like(s, &f)) && !keep.iter().any(|s| like(s, &f)) { continue }
        x.files.insert(f.clone(), Source::File(from.join(f)));
    }
    // include достаёт и то, что редактору велено не показывать.
    for s in &keep {
        let Some((dir, _)) = s.rsplit_once('/').filter(|d| !d.0.contains('*')) else { continue };
        for f in project::files(&project::inside(from, dir)?, &[]) { let f = format!("{dir}/{f}"); if like(s, &f) { x.files.entry(f.clone()).or_insert(Source::File(from.join(f))); } }
    }
    if sharp && !p.traits.csharp { x.notes.push(format!("скрипты на C# в системе «{}» не работают: для неё пишите на Python или графом", p.title)) }
    if native && !p.traits.plugins { x.notes.push(format!("плагины на C в системе «{}» не работают", p.title)) }
    // Настройки одной системы лежат в settings.platforms, как Platform/<система> у O3DE, и накладываются на общие.
    let mut raw = forge_core::Doc::parse(&std::fs::read_to_string(from.join(project::FILE)).map_err(io(from))?).map_err(|e| e.to_string())?.to_value();
    if let Some(Value::Object(s)) = raw.get_mut("settings") {
        let own = s.remove("platforms").and_then(|v| v.get(&p.id).and_then(|v| v.as_object().cloned()));
        if let Some(o) = own { merge(s, &o) }
        s.remove("export");
    }
    x.project = serde_json::from_value(raw.clone()).map_err(|e| format!("settings.platforms.{}: {e}", p.id))?;
    x.files.insert(project::FILE.into(), Source::Text(serde_json::to_string_pretty(&raw).unwrap()));
    Ok(x)
}
impl Package {
    pub fn text(&self, f: &str) -> Result<String, String> {
        match &self.files[f] { Source::Text(t) => Ok(t.clone()), Source::File(p) => std::fs::read_to_string(p).map_err(io(p)) }
    }
    /// Набор текстов для браузера и телефона: папки с проектом у них нет.
    pub fn pack(&self) -> Result<String, String> {
        let m: BTreeMap<&str, String> = self.files.keys().filter(|f| disk::is_text(f)).map(|f| Ok((f.as_str(), self.text(f)?))).collect::<Result<_, String>>()?;
        serde_json::to_string(&m).map_err(|e| e.to_string())
    }
}

pub(crate) fn put(a: &Path, b: &Path) -> Result<(), String> {
    std::fs::create_dir_all(b.parent().unwrap()).and_then(|_| std::fs::copy(a, b)).map(|_| ()).map_err(io(b))
}
/// Все файлы папки с прямыми чертами.
pub(crate) fn tree(d: &Path) -> Vec<(String, PathBuf)> {
    fn go(root: &Path, d: &Path, out: &mut Vec<(String, PathBuf)>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()) {
            if e.is_dir() { go(root, &e, out) } else { out.push((crate::tools::slash(e.strip_prefix(root).unwrap()), e)) }
        }
    }
    let mut out = vec![];
    go(d, d, &mut out);
    out.sort();
    out
}
pub fn file_name(s: &str) -> String {
    s.chars().map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect()
}

/// Папка сборки. Помнит, что в неё положили, поэтому повторная сборка копирует только изменённое и убирает исчезнувшее.
pub struct Folder {
    pub dir: PathBuf,
    old: Vec<String>,
    new: BTreeMap<String, bool>,
}
impl Folder {
    pub fn open(dir: &Path) -> Result<Folder, String> {
        std::fs::create_dir_all(dir).map_err(io(dir))?;
        let old = std::fs::read_to_string(dir.join(LIST)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).map(|v| words(&v["files"])).unwrap_or_default();
        Ok(Folder { dir: dir.into(), old, new: BTreeMap::new() })
    }
    pub fn add(&mut self, name: &str, s: &Source) -> Result<(), String> {
        let to = self.dir.join(name);
        self.new.insert(name.into(), false);
        match s {
            Source::Text(t) => { std::fs::create_dir_all(to.parent().unwrap()).map_err(io(&to))?; if std::fs::read_to_string(&to).ok().as_ref() != Some(t) { std::fs::write(&to, t).map_err(io(&to))? } }
            Source::File(f) => {
                let (a, b) = (f.metadata().map_err(io(f))?, to.metadata().ok());
                let same = b.is_some_and(|b| b.len() == a.len() && b.modified().ok() >= a.modified().ok());
                if !same { put(f, &to)?; let _ = std::fs::File::options().append(true).open(&to).and_then(|f| f.set_modified(std::time::SystemTime::now())); }
            }
        }
        Ok(())
    }
    pub fn program(&mut self, name: &str, from: &Path) -> Result<(), String> {
        self.add(name, &Source::File(from.into()))?;
        self.new.insert(name.into(), true);
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(self.dir.join(name), std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?; }
        Ok(())
    }
    pub fn close(self, zip: Option<PathBuf>) -> Result<PathBuf, String> {
        for f in self.old.iter().filter(|f| !self.new.contains_key(*f)) { if let Ok(f) = project::inside(&self.dir, f) { let _ = std::fs::remove_file(f); } }
        std::fs::write(self.dir.join(LIST), json!({ "files": self.new.keys().collect::<Vec<_>>() }).to_string()).map_err(io(&self.dir))?;
        let Some(z) = zip else { return Ok(self.dir) };
        let mut w = zip::ZipWriter::new(std::fs::File::create(&z).map_err(io(&z))?);
        for (f, run) in &self.new {
            // Право на запуск: иначе в Linux программа из архива не откроется.
            let o = zip::write::SimpleFileOptions::default().large_file(true).system(zip::System::Unix).unix_permissions(if *run { 0o755 } else { 0o644 });
            w.start_file(f.as_str(), o).map_err(|e| e.to_string())?;
            std::io::copy(&mut std::fs::File::open(self.dir.join(f)).map_err(io(&z))?, &mut w).map_err(io(&z))?;
        }
        w.finish().map_err(|e| e.to_string())?.flush().map_err(io(&z))?;
        Ok(z)
    }
}

/// Собирает игру. Возвращает папку, архив или APK.
pub fn export(j: &Job) -> Result<PathBuf, String> {
    let p = &j.platform;
    std::fs::create_dir_all(&j.to).map_err(io(&j.to))?;
    let out = j.to.canonicalize().map_err(io(&j.to))?;
    let root = j.from.canonicalize().map_err(io(&j.from))?;
    if root.starts_with(&out) { return Err("папка сборки не может быть папкой проекта или лежать выше неё".into()) }
    let out = out.strip_prefix(&root).map(|r| j.from.join(r)).unwrap_or(out);
    // В списке систем сервер бывает нужен не везде: где он невозможен, игра собирается без него.
    let server = j.server && p.traits.server;
    if j.server && !server { println!("Внимание: сервер в системе «{}» не работает, собираю только игру", p.title) }
    let x = collect(&j.from, p, server, Some(&out))?;
    for n in &x.notes { println!("Внимание: {n}") }
    let player = match make::player(p).filter(|_| !j.rebuild) { Some(d) => d, None => make::make(p, &j.abi, j.debug)? };
    write(j, &x, &player)
}
/// Складывает части, когда проигрыватель уже есть.
pub fn write(j: &Job, x: &Package, player: &Path) -> Result<PathBuf, String> {
    let p = &j.platform;
    let zip = j.zip.then(|| j.to.with_file_name(format!("{}.zip", j.to.file_name().unwrap_or_default().to_string_lossy())));
    match p.pack.as_str() {
        "apk" => crate::android::pack(j, x, player),
        "app" => crate::apple::pack(j, x, player),
        "web" => {
            let mut d = Folder::open(&j.to)?;
            for (f, at) in tree(player).into_iter().filter(|f| f.0 != "index.html") { d.add(&f, &Source::File(at))? }
            for (f, s) in &x.files { d.add(&format!("assets/{f}"), s)? }
            d.add("forge.pack.json", &Source::Text(x.pack()?))?;
            let page = std::fs::read_to_string(player.join("index.html")).map_err(io(player))?;
            d.add("index.html", &Source::Text(page.replace("{{name}}", &crate::xml(&x.project.name))))?;
            d.add("NOTICE.txt", &Source::Text(NOTICE.into()))?;
            d.close(zip)
        }
        "folder" => {
            let mut d = Folder::open(&j.to)?;
            d.program(&format!("{}{}", file_name(&x.project.name), p.exe), &player.join(p.ready()))?;
            for (f, s) in &x.files { d.add(&format!("game/{f}"), s)? }
            if j.server && p.traits.server {
                // Программа та же. Ключи из этого файла она берёт, когда её запустили без своих.
                let mut args = vec!["--server".to_string()];
                if let Some(s) = export_text(&j.from, "/server/scene")? { args.extend(["--scene".into(), s]) }
                d.add("forge.args.json", &Source::Text(json!(args).to_string()))?;
            }
            if let Some(net) = j.csharp.as_ref().filter(|_| p.traits.csharp && x.files.keys().any(|f| f.ends_with(".cs"))) {
                for (f, at) in tree(net).into_iter().filter(|f| !f.0.contains('/')) { d.add(&format!("csharp/{f}"), &Source::File(at))? }
            }
            d.add("NOTICE.txt", &Source::Text(NOTICE.into()))?;
            d.close(zip)
        }
        w => Err(format!("{}: не знаю упаковки «{w}»", p.title)),
    }
}
fn export_text(from: &Path, at: &str) -> Result<Option<String>, String> {
    Ok(Project::load(from)?.settings.get("export").and_then(|v| v.pointer(at)).and_then(Value::as_str).map(String::from))
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    /// Маленький проект и пустой проигрыватель во временной папке.
    pub fn sample(name: &str, id: &str) -> (PathBuf, Job, PathBuf) {
        let dir = std::env::temp_dir().join(format!("forge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let from = dir.join("game");
        for (f, t) in [
            (project::FILE, r#"{ "format": "forge.project/1", "name": "А & Б", "main": "main.scene.json", "ignore": ["raw"], "settings": {
                "graphics": { "quality": "high", "vsync": true },
                "platforms": { "web": { "graphics": { "quality": "low" } } },
                "export": { "exclude": ["notes/*"], "include": ["raw/keep.txt"], "server": { "scene": "server.scene.json" } } } }"#),
            ("main.scene.json", "{}"), ("server.scene.json", "{}"), ("a.ogg", "x"), ("a.png", "x"), ("bot.cs", "x"), ("lib.dll", "x"), ("lib.so", "x"), ("notes/plan.md", "x"), ("raw/keep.txt", "x"), ("raw/big.psd", "x"), ("editor/tool.py", "x"),
        ] { let f = from.join(f); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, t).unwrap() }
        let platform = crate::platform::get(id).unwrap();
        let player = dir.join("player");
        for f in [platform.ready(), "index.html".into()] { std::fs::create_dir_all(&player).unwrap(); std::fs::write(player.join(f), "<{{name}}>").unwrap() }
        (dir.clone(), Job { from, to: dir.join("out"), platform, ..Default::default() }, player)
    }
    fn go(j: &Job, player: &Path) -> PathBuf {
        write(j, &collect(&j.from, &j.platform, j.server, Some(&j.to)).unwrap(), player).unwrap()
    }

    #[test]
    fn patterns_match_names_and_paths() {
        assert!(like("*.PNG", "a/b.png") && like("docs/*", "docs/a/b.md") && like("a*c", "abc"));
        assert!(!like("*.png", "a.png.txt") && !like("docs/*", "my/docs/a") && !like("a", "ab"));
    }
    #[test]
    fn the_browser_gets_its_own_settings_and_no_foreign_files() {
        let (dir, j, player) = sample("web", "web");
        go(&j, &player);
        let pack: Value = serde_json::from_str(&std::fs::read_to_string(j.to.join("forge.pack.json")).unwrap()).unwrap();
        let project: Value = serde_json::from_str(pack[project::FILE].as_str().unwrap()).unwrap();
        assert_eq!(project["settings"], json!({ "graphics": { "quality": "low", "vsync": true } }));
        for f in ["a.png", "a.ogg", "raw/keep.txt"] { assert!(j.to.join("assets").join(f).exists(), "{f}") }
        for f in ["bot.cs", "lib.dll", "lib.so", "notes/plan.md", "raw/big.psd", "editor/tool.py"] { assert!(!j.to.join("assets").join(f).exists(), "{f}") }
        assert_eq!(std::fs::read_to_string(j.to.join("index.html")).unwrap(), "<А &amp; Б>");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_second_export_drops_only_its_own_old_files() {
        let (dir, mut j, player) = sample("again", "linux");
        go(&j, &player);
        assert!(j.to.join("game/a.ogg").exists() && j.to.join("game/lib.so").exists() && !j.to.join("game/lib.dll").exists());
        std::fs::write(j.to.join("save.txt"), "моё").unwrap();
        std::fs::remove_file(j.from.join("a.png")).unwrap();
        (j.server, j.zip) = (true, true);
        let z = go(&j, &player);
        assert!(!j.to.join("game/a.png").exists() && !j.to.join("game/a.ogg").exists() && j.to.join("save.txt").exists());
        assert_eq!(std::fs::read_to_string(j.to.join("forge.args.json")).unwrap(), r#"["--server","--scene","server.scene.json"]"#);
        let mut z = zip::ZipArchive::new(std::fs::File::open(z).unwrap()).unwrap();
        assert_eq!(z.by_name("А & Б").unwrap().unix_mode().unwrap() & 0o777, 0o755);
        assert!(z.by_name("save.txt").is_err());
        z.by_name("game/main.scene.json").unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn the_project_folder_is_never_a_target() {
        let (dir, mut j, _) = sample("self", "linux");
        for to in [j.from.clone(), dir.clone()] { j.to = to; assert!(export(&j).unwrap_err().contains("папка сборки")) }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
