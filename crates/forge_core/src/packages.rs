//! Пакеты: чужие модули, плагины и ресурсы из Git. Зависимости пакетов подключаются сами, версии запоминаются точно.
//!
//! В проекте: `"packages": { "имя": { "git": "https://…", "rev": "v1.2" } }`, для соседней папки `{ "path": "../общее" }`.
//! Сам пакет описывает `forge.package.json`: `{ "name", "version", "license", "needs": { "другой": { "git", "rev" } } }`.
use crate::{Op, Workspace, git, project};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;

pub const LOCK: &str = "forge.lock.json";
pub const ABOUT: &str = "forge.package.json";

fn good(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') 
}
/// Адрес и версия приходят из чужих файлов: ключ командной строки из них получиться не должен.
fn source(v: &Value) -> Result<(String, String), String> {
    let (url, rev) = (v["git"].as_str().unwrap_or(""), v["rev"].as_str().unwrap_or(""));
    let ok = ["https://", "ssh://", "file://"].iter().any(|p| url.starts_with(p));
    if !ok || rev.starts_with('-') || rev.contains("..") { return Err(format!("пакет: странный адрес или версия «{url}» «{rev}»")) }
    Ok((url.into(), rev.into()))
}

pub fn add(root: &Path, name: &str, url: &str, rev: &str) -> Result<String, String> {
    if !good(name) { return Err("имя пакета: латинские буквы, цифры, - и _".into()) }
    let mut v = json!({ "git": url });
    if !rev.is_empty() { v["rev"] = json!(rev) }
    source(&v)?;
    let mut ws = Workspace::open(root)?;
    ws.edit("Подключить пакет", vec![Op::set(project::FILE, &format!("/packages/{name}"), v)])?;
    ws.save(project::FILE)?;
    install(root)
}

/// Скачивает всё нужное в packages/ и записывает точные версии.
pub fn install(root: &Path) -> Result<String, String> {
    let p = crate::Project::load(root)?;
    let old: Value = std::fs::read_to_string(root.join(LOCK)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut todo: Vec<(String, Value, String)> = p.packages.iter().map(|(k, v)| (k.clone(), v.clone(), "проект".into())).collect();
    let mut done: BTreeMap<String, (Value, Value)> = BTreeMap::new();
    let dir = root.join("packages");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    while let Some((name, want, who)) = todo.pop() {
        if !good(&name) { return Err(format!("{who}: плохое имя пакета «{name}»")) }
        if let Some((had, _)) = done.get(&name) {
            if *had != want { return Err(format!("{name}: {who} просит {want}, а уже выбрано {had}. Впишите нужную версию в packages проекта: она главнее")) }
            continue;
        }
        // Проект главнее пакетов: его версия уже стоит в очереди первой по важности.
        let want = p.packages.get(&name).cloned().unwrap_or(want);
        let to = dir.join(&name);
        let lock = if let Some(path) = want["path"].as_str() {
            let from = root.join(path);
            if to.exists() { std::fs::remove_dir_all(&to).map_err(|e| e.to_string())? }
            for f in project::files(&from, &[]) { let t = to.join(&f); std::fs::create_dir_all(t.parent().unwrap()).map_err(|e| e.to_string())?; std::fs::copy(from.join(&f), t).map_err(|e| format!("{f}: {e}"))?; }
            json!({ "path": path })
        } else {
            let (url, rev) = source(&want)?;
            if !to.join(".git").exists() { git::run(&dir, &["clone", "--no-checkout", "--", &url, &name])?; }
            // Та же просьба, что в прошлый раз: ставим ровно тот же коммит.
            let was = &old[&name];
            let pin = if was["git"] == json!(url) && was["rev"] == json!(rev) { was["commit"].as_str().map(String::from) } else { None };
            let at = match pin {
                Some(c) if c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit()) => { if git::run(&to, &["cat-file", "-e", &c]).is_err() { git::run(&to, &["fetch", "--tags", "origin"])?; } c }
                _ => { git::run(&to, &["fetch", "--tags", "origin"])?; let r = if rev.is_empty() { "origin/HEAD".to_string() } else { rev.clone() }; git::run(&to, &["rev-parse", "--verify", &format!("{r}^{{commit}}")]).or_else(|_| git::run(&to, &["rev-parse", "--verify", &format!("origin/{r}^{{commit}}")]))?.trim().to_string() }
            };
            git::run(&to, &["checkout", "--quiet", "--detach", &at])?;
            json!({ "git": url, "rev": rev, "commit": at })
        };
        let about: Value = std::fs::read_to_string(to.join(ABOUT)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        for (k, v) in about["needs"].as_object().into_iter().flatten() { todo.push((k.clone(), p.packages.get(k).cloned().unwrap_or(v.clone()), name.clone())) }
        let mut lock = lock;
        lock["license"] = about["license"].clone();
        done.insert(name, (want, lock));
    }
    let text: Map<String, Value> = done.iter().map(|(k, v)| (k.clone(), v.1.clone())).collect();
    std::fs::write(root.join(LOCK), crate::doc::write(&Value::Object(text), "", false) + "\n").map_err(|e| e.to_string())?;
    Ok(if done.is_empty() { "Пакетов нет".into() } else { done.iter().map(|(k, v)| format!("{k}: {}", v.1["license"].as_str().unwrap_or("лицензия не указана, проверьте сами"))).collect::<Vec<_>>().join("\n") })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packages_bring_their_needs_and_keep_the_commit() {
        let base = std::env::temp_dir().join(format!("forge-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo = |n: &str, about: Value| {
            let d = base.join(n);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(ABOUT), about.to_string()).unwrap();
            for a in [&["init", "-q"][..], &["add", "."], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "1"]] { git::run(&d, a).unwrap(); }
            format!("file:///{}", d.to_string_lossy().replace('\\', "/").trim_start_matches('/'))
        };
        let b = repo("b", json!({ "name": "b", "license": "MIT" }));
        let a = repo("a", json!({ "name": "a", "license": "MIT", "needs": { "b": { "git": b } } }));
        let root = base.join("game");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(project::FILE), json!({ "format": project::FORMAT, "name": "x", "packages": { "a": { "git": a } } }).to_string()).unwrap();
        assert!(install(&root).unwrap().contains("b: MIT"));
        let lock = std::fs::read_to_string(root.join(LOCK)).unwrap();
        // Автор пакета пошёл дальше, а у нас всё по-старому.
        std::fs::write(base.join("a/new.txt"), "x").unwrap();
        for c in [&["add", "."][..], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "2"]] { git::run(&base.join("a"), c).unwrap(); }
        install(&root).unwrap();
        assert_eq!(lock, std::fs::read_to_string(root.join(LOCK)).unwrap());
        assert!(!root.join("packages/a/new.txt").exists());
        assert!(add(&root, "x", "--upload-pack=calc", "").is_err() && add(&root, "../x", "https://a", "").is_err());
    }
}
