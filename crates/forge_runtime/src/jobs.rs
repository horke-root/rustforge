//! Задачи: долгий расчёт на другом ядре, пока игра рисует дальше.
//!
//! Мира у задачи нет: на вход данные, на выход данные. Поэтому двум ядрам нечего портить друг у друга.
//! Ответ приходит скрипту сообщением в начале кадра. Потоки те же, что у самого движка, лишних нет.
//! В браузере и в симуляции экономики задача считается сразу: ответ тот же, но кадр ждёт.
use crate::host::{Calls, Mail};
use crate::{Game, Mode, Step};
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future::poll_once};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Просьба прекратить. Долгая работа на Rust должна сама в него заглядывать.
#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);
impl Stop { pub fn asked(&self) -> bool { self.0.load(Ordering::Relaxed) } }

pub type Work = Box<dyn FnOnce(&Stop) -> Result<Value, String> + Send + Sync>;
enum Part { Wait(Work), Run(Task<Result<Value, String>>), Done(Result<Value, String>) }
struct Job { to: Option<Entity>, name: String, order: i64, parts: Vec<Part>, whole: bool, stop: Stop, since: Instant }

#[derive(Resource, Default)]
pub struct Jobs { list: BTreeMap<u64, Job>, last: u64, most: usize }
impl Jobs {
    /// Ставит работу в очередь. Кусков несколько: они идут на разных ядрах, ответ собирается по порядку.
    pub fn add(&mut self, to: Option<Entity>, name: &str, order: i64, parts: Vec<Work>, whole: bool) -> u64 {
        self.last += 1;
        self.list.insert(self.last, Job { to, name: name.into(), order, parts: parts.into_iter().map(Part::Wait).collect(), whole, stop: Stop::default(), since: Instant::now() });
        self.last
    }
    pub fn stop(&mut self, id: u64) -> bool { self.list.remove(&id).is_some() }
    /// Ждут и считаются.
    pub fn count(&self) -> (usize, usize) {
        let parts = || self.list.values().flat_map(|j| &j.parts);
        (parts().filter(|p| matches!(p, Part::Wait(_))).count(), parts().filter(|p| matches!(p, Part::Run(_))).count())
    }
}
impl Drop for Job { fn drop(&mut self) { self.stop.0.store(true, Ordering::Relaxed) } }

pub fn plugin(app: &mut App) {
    let most = app.world().resource::<Game>().project.settings.get("jobs").and_then(|j| j["parallel"].as_u64()).unwrap_or(0) as usize;
    app.insert_resource(Jobs { most, ..default() });
    #[cfg(feature = "python")]
    script::calls(&mut app.world_mut().resource_mut::<Calls>());
    let mut calls = app.world_mut().resource_mut::<Calls>();
    calls.add("job_stop", "номер", "Отменяет задачу: ответа не будет.", |w, a| { let id = a.get(0).as_u64().unwrap_or(0); Ok(json!(w.resource_mut::<Jobs>().stop(id))) });
    calls.add("jobs", "", "Сколько кусков задач ждёт и считается: {wait, run}.", |w, _| { let (wait, run) = w.resource::<Jobs>().count(); Ok(json!({ "wait": wait, "run": run })) });
    // До скриптов: ответ приходит в том же кадре, в котором его заметили.
    app.add_systems(Update, step.in_set(Step::Input));
}

fn step(w: &mut World) {
    let mode = *w.resource::<Mode>();
    if w.resource::<Jobs>().list.is_empty() || (mode.play && !mode.runs()) { return }
    // Игру остановили: считать не для кого.
    if !mode.play { w.resource_mut::<Jobs>().list.clear(); return }
    // Движок считает на этих же потоках землю и упрощённые модели: один всегда оставляем ему.
    let pool = AsyncComputeTaskPool::get();
    let now = cfg!(target_arch = "wasm32") || w.contains_resource::<crate::economy::Trial>();
    w.resource_scope(|w, mut jobs: Mut<Jobs>| {
        let jobs = &mut *jobs;
        jobs.list.retain(|_, j| j.to.is_none_or(|e| w.get_entity(e).is_ok()));
        let mut free = pool.thread_num().saturating_sub(1).max(1);
        if jobs.most > 0 { free = free.min(jobs.most) }
        let mut ready = vec![];
        for (id, j) in &mut jobs.list {
            for p in &mut j.parts {
                if let Part::Run(t) = p {
                    match block_on(poll_once(t)) { Some(r) => *p = Part::Done(r), None => free = free.saturating_sub(1) }
                }
            }
            // Одна ошибка прекращает всю задачу.
            if j.parts.iter().any(|p| matches!(p, Part::Done(Err(_)))) || j.parts.iter().all(|p| matches!(p, Part::Done(_))) { ready.push(*id) }
        }
        for id in ready {
            let mut j = jobs.list.remove(&id).unwrap();
            let time = j.since.elapsed().as_secs_f64();
            let all: Result<Vec<Value>, String> = std::mem::take(&mut j.parts).into_iter().filter_map(|p| if let Part::Done(r) = p { Some(r) } else { None }).collect();
            let v = match all {
                Err(e) => json!({ "id": id, "result": null, "error": e, "seconds": time }),
                Ok(all) if j.whole => json!({ "id": id, "result": all.into_iter().next(), "error": null, "seconds": time }),
                Ok(all) => json!({ "id": id, "result": all.into_iter().flat_map(|v| if let Value::Array(a) = v { a } else { vec![v] }).collect::<Vec<_>>(), "error": null, "seconds": time }),
            };
            w.resource_mut::<Mail>().0.push((j.to, j.name.clone(), v));
        }
        let mut order: Vec<_> = jobs.list.iter().map(|(id, j)| (std::cmp::Reverse(j.order), *id)).collect();
        order.sort_unstable();
        for (_, id) in order {
            let Some(j) = jobs.list.get_mut(&id) else { continue };
            for p in &mut j.parts {
                if !now && free == 0 { return }
                if !matches!(p, Part::Wait(_)) { continue }
                let Part::Wait(work) = std::mem::replace(p, Part::Done(Ok(Value::Null))) else { continue };
                let stop = j.stop.clone();
                *p = if now { Part::Done(work(&stop)) } else { Part::Run(pool.spawn(async move { work(&stop) })) };
                free = free.saturating_sub(1);
            }
        }
    });
}

#[cfg(feature = "python")]
mod script {
    use super::*;
    use forge_python::{Args, Host, Module, R, Value as V, Vm, to_json};
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;
    use std::rc::Rc;

    thread_local!(static STOP: RefCell<Option<Stop>> = const { RefCell::new(None) });
    thread_local!(static JUMP: Cell<f64> = const { Cell::new(0.0) });
    /// Для отменённой задачи часы скачут вперёд: любой предел времени кончается, и она прерывается сама.
    fn clock() -> f64 {
        if STOP.with_borrow(|s| s.as_ref().is_some_and(Stop::asked)) { JUMP.set(JUMP.get() + 1e6) }
        crate::python::clock() + JUMP.get()
    }

    struct Desk(PathBuf);
    impl Host for Desk {
        fn print(&self, t: &str) { crate::log::push("info", "задача", t) }
        fn open(&self, vm: &mut Vm, _: &str, name: &str) -> R { Err(vm.fail("RuntimeError", format!("forge.{name}: у задачи нет мира. Передай ей данные, а мир меняй, когда придёт ответ"))) }
        fn file(&self, from: &str, name: &str) -> Option<Result<(String, String), String>> { crate::python::beside(&self.0, from, name) }
    }
    fn run(root: PathBuf, file: &str, func: &str, code: &str, data: &[Value], many: bool, seconds: f64, stop: &Stop) -> Result<Value, String> {
        struct Back;
        impl Drop for Back { fn drop(&mut self) { STOP.set(None) } }
        STOP.set(Some(stop.clone()));
        let _back = Back;
        let mut vm = Vm::new(Rc::new(Desk(root)), clock);
        vm.limits.time = seconds;
        let forge = vm.module("forge");
        vm.given.insert("forge".into(), forge);
        let m: Rc<Module> = vm.load(file, code).map_err(|e| e.to_string())?;
        let f = Vm::find(&m, func).ok_or_else(|| format!("в файле {file} нет функции «{func}»"))?;
        let r = vm.enter(|vm| {
            let mut out = Vec::with_capacity(data.len());
            for d in data { let v: V = vm.from_json(d, true)?; let r = vm.call(&f, Args::of(vec![v]))?; out.push(to_json(&r).map_err(|e| vm.fail("TypeError", format!("ответ задачи: {e}")))?) }
            Ok(out)
        }).map_err(|e| e.to_string())?;
        Ok(if many { Value::Array(r) } else { r.into_iter().next().unwrap_or_default() })
    }

    fn add(w: &mut World, a: &crate::host::Args, many: bool) -> Result<Value, String> {
        let (file, func) = (a.s(0)?.to_string(), a.s(1)?.to_string());
        let root = w.resource::<Game>().root.clone();
        let code: Arc<str> = crate::python::read(&root, &file)?.into();
        let o = a.get(3);
        let seconds = o["seconds"].as_f64().unwrap_or(10.0).clamp(0.01, 3600.0);
        let sets: Vec<Vec<Value>> = if many {
            let l = a.get(2).as_array().ok_or("третьим нужен список")?;
            // Кусков больше, чем ядер: закончивший раньше берёт следующий.
            let size = l.len().div_ceil(AsyncComputeTaskPool::get().thread_num().max(1) * 4).max(1);
            l.chunks(size).map(<[Value]>::to_vec).collect()
        } else { vec![vec![a.get(2).clone()]] };
        let parts = sets.into_iter().map(|d| {
            let (root, file, func, code) = (root.clone(), file.clone(), func.clone(), code.clone());
            Box::new(move |s: &Stop| run(root, &file, &func, &code, &d, many, seconds, s)) as Work
        }).collect();
        Ok(json!(w.resource_mut::<Jobs>().add(a.me, o["answer"].as_str().unwrap_or("job"), o["order"].as_i64().unwrap_or(0), parts, !many)))
    }
    pub fn calls(c: &mut Calls) {
        c.add("job", "файл, функция, данные, настройки?", "Считает функцию из файла Python на другом ядре и не ждёт. Ответ придёт скрипту функцией (по умолчанию job) таблицей {id, result, error, seconds}. Мира у задачи нет, только данные. Настройки: answer (имя функции), seconds (предел, обычно 10), order (больше: раньше).", |w, a| add(w, a, false));
        c.add("job_each", "файл, функция, список, настройки?", "То же для каждого значения списка, сразу на нескольких ядрах. В result список ответов в том же порядке.", |w, a| add(w, a, true));
    }
}
