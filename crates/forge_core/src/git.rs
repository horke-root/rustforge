//! Git глазами редактора. Пользуемся установленной программой git: никаких своих правил слияния.
use std::path::Path;
use std::process::Command;

pub fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    let mut c = Command::new("git");
    c.arg("-C").arg(root).args(["-c", "core.quotepath=false"]).args(args);
    quiet(&mut c);
    let out = c.output().map_err(|e| format!("git не запустился: {e}"))?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).into_owned()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

/// Без чёрного окна консоли поверх редактора.
pub fn quiet(_c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        _c.creation_flags(0x0800_0000);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub mark: String,
    pub file: String,
}

/// Изменённые файлы внутри папки проекта.
pub fn status(root: &Path) -> Result<Vec<Change>, String> {
    let prefix = run(root, &["rev-parse", "--show-prefix"])?.trim().to_string();
    Ok(run(root, &["status", "--porcelain", "-uall", "--", "."])?
        .lines()
        .filter(|l| l.len() > 3)
        .map(|l| {
            let file = l[3..].rsplit(" -> ").next().unwrap_or("").trim_matches('"');
            Change { mark: l[..2].trim().into(), file: file.strip_prefix(&prefix).unwrap_or(file).into() }
        })
        .collect())
}
pub fn branch(root: &Path) -> String {
    run(root, &["branch", "--show-current"]).unwrap_or_default().trim().to_string()
}
pub fn diff(root: &Path, file: &str) -> Result<String, String> {
    run(root, &["diff", "HEAD", "--", file])
}
/// Записывает только названные файлы: чужие незаконченные правки в коммит не попадут.
pub fn commit(root: &Path, message: &str, files: &[String]) -> Result<String, String> {
    if message.trim().is_empty() || files.is_empty() {
        return Err("нужны сообщение и хотя бы один файл".into());
    }
    let list: Vec<&str> = files.iter().map(String::as_str).collect();
    run(root, &[&["add", "--"], &list[..]].concat())?;
    run(root, &[&["commit", "-m", message, "--"], &list[..]].concat())
}
