//! Несколько нейросетей в одном редакторе. У каждой своё имя, своя отмена, своя сцена; чужую работу вслепую не затереть.
use crate::tools::{self, Answer, Place};
use forge_core::{Workspace, lang::tl, tf};
use forge_runtime::Mode;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

/// Столько молчит хозяин игры или запуска, прежде чем их сможет взять другой.
const IDLE: Duration = Duration::from_secs(300);

pub struct Agent {
    pub name: String,
    /// Версия рабочего места, с которой агент видел файл. Для остальных файлов: момент подключения.
    seen: HashMap<String, u64>,
    start: u64,
    scene: String,
    at: Instant,
    pub last: String,
}
#[derive(Default)]
pub struct Agents {
    pub list: BTreeMap<u64, Agent>,
    names: HashSet<String>,
    /// Игра в редакторе и запущенные программы одни на всех: кто начал, тот и ведёт.
    held: HashMap<&'static str, u64>,
}

fn space<'a>(p: &'a mut Place) -> &'a mut Workspace {
    match p { Place::Editor(_, e) => &mut e.ws, Place::Folder(w) => w }
}

impl Agents {
    /// Имя не повторяется, пока открыт редактор: по нему различают правки.
    fn meet(&mut self, id: u64, who: &str, version: u64) {
        if self.list.contains_key(&id) { return }
        let base: String = who.chars().filter(|c| !c.is_control()).take(40).collect();
        let base = if base.trim().is_empty() { tl("нейросеть").to_string() } else { base.trim().to_string() };
        let name = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base} {n}") }).find(|n| !self.names.contains(n)).unwrap();
        self.names.insert(name.clone());
        self.list.insert(id, Agent { name, seen: HashMap::new(), start: version, scene: String::new(), at: Instant::now(), last: String::new() });
    }
    pub fn leave(&mut self, id: u64) {
        self.list.remove(&id);
        self.held.retain(|_, o| *o != id);
    }
    /// Взять общее: игру или запуск. busy: сейчас занято. alien: занятое без хозяина начал человек.
    fn hold(&mut self, what: &'static str, id: u64, busy: bool, alien: bool, force: bool) -> Result<(), String> {
        let owner = self.held.get(what).filter(|o| **o != id).and_then(|o| self.list.get(o)).filter(|a| a.at.elapsed() < IDLE);
        if busy && !force {
            if let Some(a) = owner { let what = forge_core::lang::say(what); return Err(tf!("{what}: сейчас ведёт {}. Дождитесь конца или, если это точно нужно, повторите с force: true", a.name)) }
            if alien && !self.held.contains_key(what) { let what = forge_core::lang::say(what); return Err(tf!("{what}: начал человек. Спросите его или повторите с force: true")) }
        }
        self.held.insert(what, id);
        Ok(())
    }
    pub fn look(&self, ws: &Workspace, me: u64) -> Value {
        self.list.iter().map(|(id, a)| json!({ "name": a.name, "you": *id == me, "last": a.last, "secondsAgo": a.at.elapsed().as_secs(), "unsaved": ws.unsaved_of(&a.name), "holds": self.held.iter().filter(|h| h.1 == id).map(|h| forge_core::lang::say(h.0)).collect::<Vec<_>>() })).collect()
    }

    /// Вызов инструмента от имени агента.
    pub fn call(&mut self, p: &mut Place, id: u64, who: &str, name: &str, args: &Value) -> Result<Answer, String> {
        // Кончилась игра или запуск, кончилось и право ими распоряжаться.
        if let Place::Editor(w, e) = &*p {
            if !w.resource::<Mode>().play { self.held.remove("игра"); }
            if !e.run.running() { self.held.remove("запуск"); }
        }
        let version = space(p).version();
        self.meet(id, who, version);
        let several = self.list.len() > 1;
        let a = self.list.get_mut(&id).unwrap();
        (a.at, a.last) = (Instant::now(), name.into());
        let me = a.name.clone();
        let mut args = if args.is_object() { args.clone() } else { json!({}) };

        // Команда меню делает то же, что инструмент, и подчиняется тем же правилам.
        if name == "command" && let Some(c) = args["id"].as_str().map(String::from) {
            let play = matches!(&*p, Place::Editor(w, _) if w.resource::<Mode>().play);
            let to = match c.as_str() {
                "quit" => return Err(tl("редактор закрывает человек: в нём могут работать другие").into()),
                "delete" | "copy" => return Err(tl("команда действует на выбранное человеком. Используйте edit, add_entity, remove_entity").into()),
                "play" if play => "stop",
                "play" | "pause" | "step" | "undo" | "redo" | "save" => c.as_str(),
                c => match c.strip_prefix("run:") { Some(n) => { args = json!({ "name": n, "force": args["force"] }); "run" } None => "" },
            };
            if !to.is_empty() { let to = to.to_string(); return self.call(p, id, who, &to, &args) }
        }

        // Вдвоём нельзя полагаться на «открытую сцену»: её мог сменить другой.
        if several && matches!(name, "entities" | "add_entity" | "remove_entity" | "simulate" | "screenshot") && args["scene"].is_null() && !a.scene.is_empty() { args["scene"] = json!(a.scene) }
        if name == "open" && let Some(f) = args["file"].as_str().filter(|f| f.ends_with(".scene.json") || f.ends_with(".prefab.json")) { a.scene = f.into() }

        let files: Vec<String> = match name {
            "edit" => args["ops"].as_array().into_iter().flatten().filter_map(|o| o["file"].as_str().map(String::from)).collect(),
            "write" | "read" => args["file"].as_str().map(String::from).into_iter().collect(),
            "rows" | "record" => args["table"].as_str().and_then(|t| space(p).project.collection(t)).map(|c| c.file.clone()).into_iter().collect(),
            "entities" => match (args["scene"].as_str(), &*p) { (Some(f), _) => vec![f.into()], (_, Place::Editor(_, e)) => vec![e.scene.clone()], (_, Place::Folder(w)) => vec![w.project.main.clone()] },
            _ => vec![],
        };
        if matches!(name, "edit" | "write") {
            // Место в файле могло сдвинуться: сначала прочитать, что сделал другой.
            for f in &files {
                if let Some(x) = space(p).stranger(f, &me, a.seen.get(f).copied().unwrap_or(a.start)) {
                    let x = if x.is_empty() { tl("человек").to_string() } else { forge_core::lang::say(x) };
                    return Err(tf!("{f}: файл изменил {x} после того, как вы его читали. Прочитайте его снова и повторите правку"));
                }
            }
        }
        let force = args["force"] == true;
        if let Place::Editor(w, e) = &*p {
            let (play, running) = (w.resource::<Mode>().play, e.run.running());
            match name {
                "play" | "stop" | "pause" | "step" | "press" => self.hold("игра", id, play, false, force)?,
                "run" if args["name"].is_string() && !(running && args["again"] != true && e.run.profile.as_ref().is_some_and(|p| args["name"] == p.name.as_str())) => self.hold("запуск", id, running, true, force)?,
                "build" if args["for"].is_string() => self.hold("запуск", id, running, true, force)?,
                _ => {}
            }
        }
        if name == "agents" { return Ok(Answer::Now(self.look(space(p), id))) }

        let ws = space(p);
        ws.who = me;
        let r = tools::call(p, name, &args);
        let ws = space(p);
        ws.who.clear();
        let mut r = r?;
        let now = ws.version();
        let a = self.list.get_mut(&id).unwrap();
        for f in files { a.seen.insert(f, now); }
        if name == "project" && let Answer::Now(v) = &mut r { v["agents"] = self.look(space(p), id) }
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-agents-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("forge.project.json"), r#"{ "format": "forge.project/1", "name": "п", "main": "a.scene.json", "data": [{ "id": "ships", "file": "ships.json", "title": "Корабли", "key": "id", "fields": [] }] }"#).unwrap();
        std::fs::write(dir.join("ships.json"), r#"[{ "id": "a", "hp": 5 }, { "id": "b", "hp": 6 }]"#).unwrap();
        std::fs::write(dir.join("a.scene.json"), r#"{ "format": "forge.scene/1", "entities": [] }"#).unwrap();
        dir
    }
    fn hp(n: i32, v: i32) -> Value {
        json!({ "label": "hp", "ops": [{ "do": "set", "file": "ships.json", "path": format!("/{n}/hp"), "value": v }] })
    }

    #[test]
    fn second_agent_must_see_the_work_of_the_first() {
        let mut ws = Workspace::open(place("one")).unwrap();
        let mut all = Agents::default();
        let mut go = |id: u64, n: &str, a: Value| match all.call(&mut Place::Folder(&mut ws), id, "claude", n, &a) { Ok(Answer::Now(v)) => Ok(v), Ok(_) => unreachable!(), Err(e) => Err(e) };
        go(1, "rows", json!({ "table": "ships" })).unwrap();
        go(2, "rows", json!({ "table": "ships" })).unwrap();
        go(1, "edit", hp(0, 50)).unwrap();
        go(1, "edit", hp(0, 51)).unwrap();
        assert!(go(2, "edit", hp(1, 60)).unwrap_err().contains("claude"), "чужая правка не прочитана");
        go(2, "record", json!({ "table": "ships", "id": "b" })).unwrap();
        go(2, "edit", hp(1, 60)).unwrap();
        // Отмена первого не сносит работу второго.
        assert!(go(1, "undo", json!({})).unwrap_err().contains("claude 2"));
        go(2, "undo", json!({})).unwrap();
        go(1, "undo", json!({})).unwrap();
        assert_eq!(go(2, "read", json!({ "file": "ships.json", "path": "/1/hp" })).unwrap(), 6);
        let look = go(2, "agents", json!({})).unwrap();
        assert_eq!((look[0]["name"].as_str(), look[1]["name"].as_str(), look[1]["you"].as_bool()), (Some("claude"), Some("claude 2"), Some(true)));
        assert!(go(1, "command", json!({ "id": "quit" })).is_err());
        assert_eq!(go(1, "project", json!({})).unwrap()["agents"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn game_belongs_to_the_one_who_started_it() {
        let mut a = Agents::default();
        a.meet(1, "А", 0);
        a.meet(2, "Б", 0);
        a.hold("игра", 1, false, false, false).unwrap();
        assert!(a.hold("игра", 2, true, false, false).unwrap_err().contains('А'));
        a.hold("игра", 1, true, false, false).unwrap();
        a.hold("игра", 2, true, false, true).unwrap();
        a.leave(2);
        a.hold("игра", 1, true, false, false).unwrap();
        assert!(a.hold("запуск", 1, true, true, false).is_err(), "запуск начал человек");
    }
}
