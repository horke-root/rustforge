//! Скрипты. Язык: отдельный модуль с одной ролью `Backend`, их может быть сколько угодно.
use crate::host::Mail;
use crate::registry::*;
use crate::{Game, Mode, Step};
use bevy::prelude::*;
use forge_core::{Field, Type};
use serde_json::{Value, json};
use std::collections::HashMap;
use bevy::platform::time::Instant;
use std::time::SystemTime;

/// Язык скриптов.
pub trait Backend {
    /// Какие файлы понимает: «py», «cs».
    fn ext(&self) -> &'static [&'static str];
    /// Создаёт экземпляр. Возвращает его номер.
    fn create(&mut self, w: &mut World, file: &str, e: Entity, params: &Value) -> Result<u64, String>;
    /// Вызывает функцию, если она есть. Ok(false): функции нет.
    fn call(&mut self, w: &mut World, id: u64, e: Entity, name: &str, arg: &Value) -> Result<Value, String>;
    fn free(&mut self, id: u64);
    /// Файл изменился: заменить код, сохранив состояние.
    fn reload(&mut self, w: &mut World, file: &str) -> Result<(), String>;
    /// Настройки скрипта для инспектора: имя и значение по умолчанию.
    fn params(&mut self, _root: &std::path::Path, _file: &str) -> Vec<Field> {
        vec![]
    }
    /// Стоит на точке остановки: новых сценариев пока не заводить.
    fn busy(&self) -> bool {
        false
    }
    /// Файлы, которые скрипты подключают сами: за их правками тоже следим.
    fn helpers(&self) -> Vec<String> {
        vec![]
    }
    fn frame(&mut self, _w: &mut World) {}
    fn debug(&mut self, _w: &mut World, _d: &Debug) -> Option<Value> {
        None
    }
}

/// Команды отладчика.
#[derive(Clone, Debug)]
pub enum Debug {
    Points(HashMap<String, Vec<u32>>),
    /// Где стоим: файл, строка, стек, переменные.
    Where,
    Resume,
    /// До следующей строки.
    Next,
}

#[derive(Default)]
pub struct Backends(pub Vec<Box<dyn Backend>>);

#[derive(Component)]
pub struct Script {
    pub file: String,
    params: Value,
    lang: usize,
    id: Option<u64>,
    broken: bool,
}

/// Сколько времени занимает каждый скрипт: для профилировщика.
#[derive(Resource, Default)]
pub struct Cost(pub HashMap<String, (f32, u32)>);

/// Экземпляры исчезнувших сущностей: их память освобождает следующий кадр.
#[derive(Resource, Default)]
struct Trash(Vec<(usize, u64)>);

pub fn plugin(app: &mut App) {
    app.init_resource::<Cost>().init_resource::<Trash>();
    app.add_observer(|on: On<Remove<Script>>, q: Query<&Script>, mut t: ResMut<Trash>| if let Ok(s) = q.get(on.entity) && let Some(id) = s.id { t.0.push((s.lang, id)) });
    app.world_mut().insert_non_send(Backends::default());
    add(app, "script", "Скрипт", "Логика", "Код на Python, C# или граф. Функции start, update, touch и другие вызываются сами.", vec![
        asset("file", "Файл", if cfg!(feature = "lua") { "py,cs,graph.json,dll,lua" } else { "py,cs,graph.json,dll" }),
        Field { fields: vec![Field::new("", Type::Any)], ..Field::new("params", Type::Map).title("Настройки").by(json!({})) },
        flag("client", "Не запускать на сервере", false),
    ], |w, e, p| {
        let file = p.s("file");
        let same = w.get::<Script>(e).is_some_and(|s| s.file == file);
        if same && w.resource::<Mode>().play {
            let v = p.get("params");
            w.get_mut::<Script>(e).unwrap().params = v.clone();
            w.resource_mut::<Mail>().0.push((Some(e), "params".into(), v));
            return;
        }
        forget(w, e);
        if !file.is_empty() && !(p.b("client") && w.resource::<Game>().headless) {
            w.entity_mut(e).insert(Script { file, params: p.get("params"), lang: usize::MAX, id: None, broken: false });
        }
    }, |w, e| { forget(w, e); w.entity_mut(e).remove::<Script>(); });
    app.add_systems(Update, (watch, run).chain().in_set(Step::Script));
}

fn forget(w: &mut World, e: Entity) {
    if let Some((l, Some(id))) = w.get::<Script>(e).map(|s| (s.lang, s.id)) && let Some(mut b) = w.get_non_send_mut::<Backends>() && let Some(b) = b.0.get_mut(l) {
        b.free(id);
    }
}

/// Работа со всеми языками, пока мир свободен.
pub fn with<R>(w: &mut World, f: impl FnOnce(&mut World, &mut Backends) -> R) -> Option<R> {
    let mut b = w.remove_non_send::<Backends>()?;
    let r = f(w, &mut b);
    w.insert_non_send(b);
    Some(r)
}

fn run(w: &mut World) {
    let mode = *w.resource::<Mode>();
    with(w, |w, langs| {
        for (l, id) in std::mem::take(&mut w.resource_mut::<Trash>().0) { langs.0[l].free(id) }
        for b in &mut langs.0 { b.frame(w) }
        if !mode.play {
            return;
        }
        let list: Vec<(Entity, String, usize, Option<u64>)> = w.query::<(Entity, &Script)>().iter(w).filter(|s| !s.1.broken).map(|(e, s)| (e, s.file.clone(), s.lang, s.id)).collect();
        let mut live = Vec::with_capacity(list.len());
        for (e, file, lang, id) in list {
            if let Some(id) = id {
                live.push((e, file, lang, id));
                continue;
            }
            let ext = file.rsplit('.').next().unwrap_or("");
            let ext = if file.ends_with(".graph.json") { "graph.json" } else { ext };
            let Some(lang) = langs.0.iter().position(|b| b.ext().contains(&ext)) else {
                fail(w, e, &file, &format!("язык «{ext}» не подключён"));
                continue;
            };
            if langs.0[lang].busy() { continue }
            let params = w.get::<Script>(e).map(|s| s.params.clone()).unwrap_or_default();
            match langs.0[lang].create(w, &file, e, &params) {
                Ok(id) => {
                    if let Some(mut s) = w.get_mut::<Script>(e) { (s.lang, s.id) = (lang, Some(id)) }
                    fire(w, langs, &(e, file.clone(), lang, id), "start", &Value::Null);
                    live.push((e, file, lang, id));
                }
                Err(x) => fail(w, e, &file, &x),
            }
        }
        if !mode.runs() {
            return;
        }
        // Касания превращаются в обычные сообщения.
        #[cfg(any(feature = "physics2d", feature = "physics3d"))]
        if let Some(t) = w.get_resource::<Messages<crate::physics::Touch>>() {
            let t: Vec<_> = t.iter_current_update_messages().cloned().collect();
            let mut m = w.resource_mut::<Mail>();
            for t in t {
                let name = if t.2 { "touch" } else { "untouch" };
                m.0.push((Some(t.0), name.into(), crate::host::number(t.1)));
                m.0.push((Some(t.1), name.into(), crate::host::number(t.0)));
            }
        }
        // Не больше трёх волн за кадр: два скрипта, пишущие друг другу без конца, не повесят игру.
        for _ in 0..3 {
            let mail = std::mem::take(&mut w.resource_mut::<Mail>().0);
            if mail.is_empty() {
                break;
            }
            for (to, name, data) in mail {
                for s in live.iter().filter(|s| to.is_none_or(|t| t == s.0)) {
                    fire(w, langs, s, &name, &data);
                }
            }
        }
        let dt = json!(w.resource::<Time>().delta_secs());
        for s in &live {
            fire(w, langs, s, "update", &dt);
        }
    });
}

fn fire(w: &mut World, langs: &mut Backends, s: &(Entity, String, usize, u64), name: &str, arg: &Value) {
    if w.get_entity(s.0).is_err() || w.get::<Script>(s.0).is_none_or(|x| x.broken) {
        return;
    }
    let t = Instant::now();
    let r = langs.0[s.2].call(w, s.3, s.0, name, arg);
    let ms = t.elapsed().as_secs_f32() * 1000.0;
    let mut cost = w.resource_mut::<Cost>();
    let c = cost.0.entry(s.1.clone()).or_default();
    c.0 += ms;
    c.1 += 1;
    if let Err(x) = r {
        fail(w, s.0, &s.1, &x);
    }
}
/// Упавший скрипт отключается до правки файла, игра продолжается.
fn fail(w: &mut World, e: Entity, file: &str, what: &str) {
    crate::log::push("error", file, what);
    if let Some(mut s) = w.get_mut::<Script>(e) { s.broken = true }
}

fn watch(w: &mut World, mut times: Local<HashMap<String, SystemTime>>, mut n: Local<u32>) {
    *n += 1;
    if !(*n).is_multiple_of(20) {
        return;
    }
    let mut files: Vec<String> = w.query::<&Script>().iter(w).map(|s| s.file.clone()).collect();
    let near = with(w, |_, b| b.0.iter().flat_map(|b| b.helpers()).collect::<Vec<_>>()).unwrap_or_default();
    files.extend(near.iter().cloned());
    files.sort();
    files.dedup();
    let root = w.resource::<Game>().root.clone();
    for f in files {
        let Some(t) = forge_core::disk::time(&root, &f) else { continue };
        if times.insert(f.clone(), t).is_none_or(|old| old == t) {
            continue;
        }
        let r = with(w, |w, langs| {
            let ext = if f.ends_with(".graph.json") { "graph.json" } else { f.rsplit('.').next().unwrap_or("") };
            langs.0.iter_mut().find(|b| b.ext().contains(&ext)).map_or(Ok(()), |b| b.reload(w, &f))
        });
        match r {
            Some(Ok(())) => {
                crate::log::push("info", &f, "код обновлён на ходу");
                for mut s in w.query::<&mut Script>().iter_mut(w).filter(|s| s.file == f || near.contains(&f)) { s.broken = false }
            }
            Some(Err(x)) => crate::log::push("error", &f, x),
            None => {}
        }
    }
}

/// Вызвать функцию скрипта и получить ответ: так с ним говорит ИИ.
pub fn ask(w: &mut World, e: Entity, name: &str, arg: &Value) -> Result<Value, String> {
    let Some((l, Some(id))) = w.get::<Script>(e).filter(|s| !s.broken).map(|s| (s.lang, s.id)) else { return Err("у сущности нет работающего скрипта".into()) };
    with(w, |w, b| b.0[l].call(w, id, e, name, arg)).ok_or("скрипт занят")?
}
pub fn debug(w: &mut World, d: Debug) -> Option<Value> {
    with(w, |w, langs| langs.0.iter_mut().find_map(|b| b.debug(w, &d)))?
}
