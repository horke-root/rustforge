//! Проект: папка с файлом forge.project.json. Всё остальное в ней: обычные файлы, удобные для Git.

use crate::schema::Field;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

pub const FILE: &str = "forge.project.json";
pub const FORMAT: &str = "forge.project/1";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Project {
    pub format: String,
    pub name: String,
    pub about: String,
    /// Сцена, с которой начинается игра.
    pub main: String,
    /// Модули движка: false выключает, строка заменяет другим модулем с тем же местом.
    pub modules: BTreeMap<String, Value>,
    /// Таблицы и настройки игры, для которых редактор делает удобные меню.
    pub data: Vec<Collection>,
    /// Способы запустить игру.
    pub run: Vec<Profile>,
    /// Серверы игры, за которыми редактор умеет следить.
    pub live: Vec<Server>,
    /// Папки, которые редактору видеть незачем.
    pub ignore: Vec<String>,
    /// Подключённые пакеты.
    pub packages: BTreeMap<String, Value>,
    pub settings: Map<String, Value>,
}

/// Файл с данными игры. Список или словарь записей, или одна запись целиком.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Collection {
    pub id: String,
    pub file: String,
    /// Место внутри файла; пусто: весь файл.
    pub at: String,
    pub title: String,
    pub group: String,
    pub about: String,
    pub icon: String,
    /// table, cards, graph или form.
    pub view: String,
    /// Поле с id записи. Пусто: записи лежат словарём, id это ключ.
    pub key: String,
    pub label: String,
    /// Поле с именем 3D-модели: для вида записи в 3D.
    pub model: String,
    /// Для view = graph: поле с местом на карте и поле со связями.
    pub place: String,
    pub links: String,
    /// Поле, по которому красить точки карты: число от 0 до 1, цвет или любое слово.
    pub color: String,
    /// Таблица с теми же id: небо сектора и сам сектор. Переименование меняет и её.
    pub same: String,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub about: String,
    pub icon: String,
    /// Значения по умолчанию для ${имя} в аргументах и copies. Плагин или нейросеть может дать свои.
    pub vars: BTreeMap<String, String>,
    /// Шаги по порядку. Следующий ждёт, пока прошлый не напишет ready или, без ready, не закончится.
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Step {
    pub name: String,
    pub cmd: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub dir: String,
    /// Строка в выводе, после которой программа считается готовой.
    pub ready: String,
    /// Показать окно этой программы внутри редактора: часть заголовка окна.
    pub embed: String,
    /// Сколько копий программы запустить сразу: число или ${имя}. В аргументах ${n} номер копии с единицы, ${copies} сколько всего.
    pub copies: String,
    /// Программа понимает закрытый ввод как «сохрани своё и выйди». При остановке её просят и ждут, а не обрывают.
    pub leash: bool,
}

impl Step {
    /// Больше окон одному компьютеру не поднять, а опечатка в числе не должна его повесить.
    pub const MOST: usize = 16;

    /// Аргументы каждой копии. Пустое copies: одна.
    pub fn each(&self, vars: &[(String, String)]) -> Result<Vec<Vec<String>>, String> {
        let put = |s: &str, vars: &[(String, String)]| vars.iter().fold(s.to_string(), |s, (k, v)| s.replace(&format!("${{{k}}}"), v));
        let asked = put(&self.copies, vars);
        let all = if asked.is_empty() { 1 } else { asked.trim().parse::<usize>().ok().filter(|n| (1..=Self::MOST).contains(n)).ok_or_else(|| crate::tf!("{}: копий нужно от 1 до {}, а не «{asked}»", self.name, Self::MOST))? };
        Ok((1..=all).map(|n| {
            let own = [("n".to_string(), n.to_string()), ("copies".to_string(), all.to_string())];
            self.args.iter().map(|a| put(&put(a, &own), vars)).collect()
        }).collect())
    }
}

/// Работающий сервер игры с протоколом forge.live. Ключ в проекте не хранят: он лежит в настройках человека.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Server {
    pub name: String,
    pub about: String,
    pub url: String,
    /// Запуск из run, который поднимает этот сервер: такому ключ выдаёт сам редактор, подстановкой ${liveKey}.
    pub run: String,
    /// Папка с данными, которые понимает сервер: из неё несохранённые правки уходят в симуляцию.
    pub content: String,
}

impl Project {
    pub fn load(root: &Path) -> Result<Project, String> {
        let file = root.join(FILE);
        if crate::disk::packed().is_some() { return Self::parse(&crate::disk::read(root, FILE)?) }
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        Self::parse(&text)
    }
    pub fn parse(text: &str) -> Result<Project, String> {
        let doc = crate::Doc::parse(text).map_err(|e| format!("{FILE}: {e}"))?;
        let p: Project = serde_json::from_value(doc.to_value()).map_err(|e| format!("{FILE}: {e}"))?;
        if p.format != FORMAT {
            return Err(format!("{FILE}: формат «{}», а этот движок понимает «{FORMAT}»", p.format));
        }
        Ok(p)
    }
    pub fn collection(&self, id: &str) -> Option<&Collection> {
        self.data.iter().find(|c| c.id == id)
    }
    pub fn module(&self, id: &str) -> bool {
        self.modules.get(id) != Some(&Value::Bool(false))
    }
    pub fn number(&self, key: &str, otherwise: f64) -> f64 {
        self.settings.get(key).and_then(Value::as_f64).unwrap_or(otherwise)
    }
    pub fn text<'a>(&'a self, key: &str, otherwise: &'a str) -> &'a str {
        self.settings.get(key).and_then(Value::as_str).unwrap_or(otherwise)
    }
}

/// Настоящий путь файла проекта. Наружу из папки проекта не выпускает: имя мог дать плагин или нейросеть.
pub fn inside(root: &Path, file: &str) -> Result<PathBuf, String> {
    let rel = Path::new(file);
    if file.is_empty() || file.contains(':') || rel.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(format!("«{file}»: путь должен быть внутри проекта"));
    }
    let full = root.join(rel);
    // Ссылка внутри проекта тоже не должна увести наружу.
    let mut real = full.as_path();
    while !real.exists() {
        real = real.parent().ok_or("нет такого пути")?;
    }
    let (a, b) = (real.canonicalize().map_err(|e| e.to_string())?, root.canonicalize().map_err(|e| e.to_string())?);
    if a.starts_with(b) { Ok(full) } else { Err(format!("«{file}» ведёт наружу из проекта")) }
}

const SKIP: &[&str] = &["target", "node_modules", "bin", "obj", "__pycache__", "Cache"];

/// Файлы проекта с прямыми чертами. Скрытые папки, сборка и ignore пропускаются.
pub fn files(root: &Path, ignore: &[String]) -> Vec<String> {
    fn go(root: &Path, dir: &Path, ignore: &[String], out: &mut Vec<String>) {
        let Ok(list) = std::fs::read_dir(dir) else { return };
        for e in list.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = e.path();
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            let Ok(kind) = e.file_type() else { continue };
            if name.starts_with('.') || kind.is_symlink() || ignore.contains(&rel) || out.len() > 50_000 {
                continue;
            }
            if kind.is_dir() {
                if !SKIP.contains(&name.as_str()) {
                    go(root, &path, ignore, out);
                }
            } else {
                out.push(rel);
            }
        }
    }
    let mut out = vec![];
    go(root, root, ignore, &mut out);
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_step_starts_several_copies() {
        let vars = |n: &str| vec![("players".to_string(), n.to_string())];
        let mut s = Step { args: ["--name", "Игрок ${n}", "--tile", "${n}/${copies}"].map(String::from).into(), ..Default::default() };
        assert_eq!(s.each(&[]).unwrap(), [["--name", "Игрок 1", "--tile", "1/1"]]);
        s.copies = "${players}".into();
        assert_eq!(s.each(&vars("3")).unwrap()[2], ["--name", "Игрок 3", "--tile", "3/3"]);
        for bad in ["0", "17", "много", "-1"] { assert!(s.each(&vars(bad)).is_err(), "{bad}") }
        assert!(s.each(&[]).is_err(), "значение не дали");
    }
}
