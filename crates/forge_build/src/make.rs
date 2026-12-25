//! Сборка проигрывателя для любой системы по её описанию.
use crate::platform::{Build, Platform, Step};
use crate::tools::{self, fill, slash};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Папка со сборкой движка. Проигрыватели лежат в ней в `platforms/<система>`.
fn target(source: &str) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| Path::new(source).join("target"))
}
/// Готовый проигрыватель, если он уже есть: в FORGE_PLATFORMS, рядом с движком или в папке сборки.
pub fn player(p: &Platform) -> Option<PathBuf> {
    let exe = std::env::current_exe().unwrap_or_default();
    let src = tools::source().map(|s| target(&slash(&s)).join("platforms")).ok();
    let own = std::env::var_os("FORGE_PLATFORMS").map(PathBuf::from).into_iter().chain(exe.ancestors().skip(1).take(3).map(|d| d.join("platforms"))).chain(src).map(|d| d.join(&p.id));
    // Для своей системы годится программа, лежащая рядом с редактором.
    own.chain((!p.cross()).then(|| exe.parent().map(PathBuf::from)).flatten()).find(|d| d.join(p.ready()).exists())
}

/// Команда целиком: что запустить, с какими переменными и что сделать потом.
pub struct Plan {
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub after: Vec<Step>,
    pub out: PathBuf,
    pub vars: BTreeMap<String, String>,
}
/// Собирает команду, ничего не запуская. `vars`: подстановки с найденными инструментами.
pub fn plan(p: &Platform, abi: &str, b: &Build, debug: bool, cross: bool, mut vars: BTreeMap<String, String>) -> Result<Plan, String> {
    let dir = target(&vars["source"]);
    let out = dir.join("platforms").join(&p.id);
    let profile = if debug { "debug" } else if b.release.is_empty() { "release" } else { &b.release };
    let id = b.triple.replace('-', "_");
    for (k, v) in [("triple", b.triple.clone()), ("ID", id.to_uppercase()), ("id", id), ("abi", abi.into()), ("out", slash(&out)), ("built", slash(&dir.join(&b.triple).join(profile)))] { vars.insert(k.into(), v); }
    let other = b.cross.clone().filter(|_| cross).unwrap_or_default();
    let mut args = vec![if other.command.is_empty() { "build".into() } else { other.command }];
    match profile { "debug" => {} "release" => args.push("--release".into()), x => args.extend(["--profile".into(), x.into()]) }
    args.extend(b.packages.clone());
    args.extend(["--target".into(), b.triple.clone() + &other.glibc]);
    let mut env: BTreeMap<String, String> = b.env.iter().chain(&other.env).map(|(k, v)| Ok((fill(k, &vars)?, fill(v, &vars)?))).collect::<Result<_, String>>()?;
    // Пути этого компьютера, а в них имя человека, в готовую игру попадать не должны.
    if !debug {
        let flags = env.entry(format!("CARGO_TARGET_{}_RUSTFLAGS", vars["ID"])).or_default();
        for (from, to) in [("home", "home"), ("source", "forge")] {
            let from = Path::new(&vars[from]).components().collect::<PathBuf>();
            let from = from.to_string_lossy();
            // Cargo делит эту строку по пробелам: путь с пробелом в неё не записать.
            if from.len() > 3 && !from.contains(' ') { *flags = format!("{flags} --remap-path-prefix={from}=/{to}").trim().into() }
        }
        // У библиотек на C свой компилятор и свой ключ, тоже без пробелов.
        let from = Path::new(&vars["home"]).components().collect::<PathBuf>();
        let from = from.to_string_lossy();
        if from.len() > 3 && !from.contains(' ') {
            let key = if b.triple.ends_with("msvc") { format!("/d1trimfile:{from}\\") } else { format!("-ffile-prefix-map={from}=/home") };
            for k in ["CFLAGS", "CXXFLAGS"] { let f = env.entry(format!("{k}_{}", vars["id"])).or_default(); *f = format!("{f} {key}").trim().into() }
        }
    }
    let after = b.after.iter().filter(|s| !(s.release_only && debug) && (s.need.is_empty() || vars.contains_key(&s.need))).map(|s| Ok(Step { run: s.run.iter().map(|a| fill(a, &vars)).collect::<Result<_, String>>()?, copy: fill(&s.copy, &vars)?, to: fill(&s.to, &vars)?, ..s.clone() })).collect::<Result<_, String>>()?;
    Ok(Plan { args, env, after, out, vars })
}

/// Собирает проигрыватель и возвращает его папку. Cargo сам не пересобирает то, что не менялось.
pub fn make(p: &Platform, abi: &str, debug: bool) -> Result<PathBuf, String> {
    let (abi, b) = p.build(abi)?;
    if !p.hosts.iter().any(|h| h == crate::platform::host()) { return Err(format!("проигрыватель для {} собирают только на: {}", p.title, p.hosts.join(", "))) }
    let source = tools::source()?;
    let mut vars = tools::vars();
    let list = tools::find(p, &mut vars);
    tools::missing(&list, "player")?;
    tools::target(&b.triple)?;
    for f in list.iter().filter(|f| f.ok()) { println!("{}: {}", f.tool.title, if f.version.is_empty() { "есть" } else { &f.version }) }
    let plan = plan(p, &abi, &b, debug, p.cross(), vars)?;
    // Подкоманды Cargo, например zigbuild, ищутся в PATH.
    let mut path: Vec<PathBuf> = list.iter().filter(|f| f.tool.path).filter_map(|f| f.dir.clone()).collect();
    path.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    let mut c = Command::new("cargo");
    c.args(&plan.args).envs(&plan.env).env("PATH", std::env::join_paths(path).map_err(|e| e.to_string())?).current_dir(&source);
    forge_core::git::quiet(&mut c);
    println!("Собираю проигрыватель: {} {abi}", p.title);
    // Вывод Cargo виден сразу: сборка с нуля идёт минутами.
    if !c.status().map_err(|e| format!("cargo: {e}"))?.success() { return Err(format!("проигрыватель для {} не собрался", p.title)) }
    for s in &plan.after {
        if !s.copy.is_empty() {
            let to = Path::new(&s.to);
            std::fs::create_dir_all(to.parent().unwrap()).and_then(|_| std::fs::copy(&s.copy, to)).map_err(|e| format!("{}: {e}", s.copy))?;
        } else if let Some((cmd, args)) = s.run.split_first() {
            for a in args { let a = Path::new(a); if a.starts_with(&plan.out) && let Some(d) = a.parent() { std::fs::create_dir_all(d).map_err(crate::io(d))? } }
            crate::run(Command::new(cmd).args(args))?;
        }
    }
    println!("Проигрыватель: {}", plan.out.display());
    Ok(plan.out)
}

#[test]
fn every_platform_has_a_full_command() {
    for p in crate::platform::all().unwrap() {
        let mut vars = tools::vars();
        for t in &p.tools { vars.insert(t.id.clone(), format!("/tools/{}", t.id)); }
        for abi in p.builds.keys() {
            let (abi, b) = p.build(abi).unwrap();
            for cross in [false, true] {
                let x = plan(&p, &abi, &b, false, cross, vars.clone()).unwrap_or_else(|e| panic!("{} {abi}: {e}", p.id));
                assert!(x.args.iter().any(|a| a.starts_with(&b.triple)) && !x.after.is_empty());
                assert!(x.env.iter().all(|(k, v)| !k.contains("${") && !v.contains("${")));
            }
        }
    }
    let p = crate::platform::get("web").unwrap();
    let (abi, b) = p.build("").unwrap();
    let mut vars = tools::vars();
    vars.insert("bindgen".into(), "bindgen".into());
    vars.insert("home".into(), "/users/kim".into());
    let flags = |debug| plan(&p, &abi, &b, debug, true, vars.clone()).unwrap().env["CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS"].replace('\\', "/");
    assert!(flags(false).contains("=/home") && flags(false).contains("--cfg=") && !flags(true).contains("/users/kim"));
    assert_eq!(plan(&p, &abi, &b, false, true, vars).unwrap().after.len(), 2, "без Binaryen шаг пропускается");
}
