//! Откуда готовая игра берёт свои файлы: из папки, а в браузере и на телефоне из набора, который дала оболочка.
//!
//! Редактор всегда работает с настоящими файлами (`workspace`), сюда ходит только запущенная игра.
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;
use std::time::SystemTime;

/// Набор текстов игры и место для сохранений.
pub struct Pack {
    pub files: BTreeMap<String, String>,
    pub save: fn(&str, &str) -> Result<(), String>,
    pub load: fn(&str) -> Option<String>,
}
static PACK: OnceLock<Pack> = OnceLock::new();

/// Один раз при запуске, до первой сцены.
pub fn mount(p: Pack) {
    let _ = PACK.set(p);
}
pub fn packed() -> Option<&'static Pack> {
    PACK.get()
}
pub fn read(root: &Path, file: &str) -> Result<String, String> {
    if let Some(p) = PACK.get() {
        return p.files.get(file).cloned().ok_or(format!("{file}: нет в игре"));
    }
    std::fs::read_to_string(crate::project::inside(root, file)?).map_err(|e| format!("{file}: {e}"))
}
/// Когда файл меняли: для замены кода на ходу. В наборе ничего не меняется.
pub fn time(root: &Path, file: &str) -> Option<SystemTime> {
    if PACK.get().is_some() { return None }
    std::fs::metadata(root.join(file)).and_then(|m| m.modified()).ok()
}

/// Что из проекта нужно игре текстом, а не картинкой или звуком.
pub fn is_text(file: &str) -> bool {
    ["json", "py", "lua"].iter().any(|e| file.rsplit('.').next() == Some(e)) && !file.starts_with("editor/")
}
