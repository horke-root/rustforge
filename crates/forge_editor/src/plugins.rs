//! Плагины редактора: файлы editor/*.py в проекте. Свои окна, генераторы, просмотр записей, расчёты.
//!
//! Плагин меняет данные только через общие правки, поэтому всё, что он сделал, отменяется Ctrl+Z.
//! Среда заперта: нет файлов, сети и системных команд; зацикленный код останавливается.
use forge_core::{lang::{say, tl}, tf};
use crate::state::{Ed, Pick, Tab};
use bevy_egui::egui::{self, DragValue, RichText, Slider, TextEdit, Ui};
use forge_core::{Op, doc::join, scene};
use forge_python::{Args, Host, Module, R, Value as V, Vm, to_json};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::ptr::null_mut;
use std::rc::Rc;
use std::time::{Instant, SystemTime};

/// Держит вещь, у которой нет права уходить в другой поток: чужому потоку её просто не дадут.
/// Нужна, потому что редактор это общий ресурс, а плагины живут только в главном потоке.
struct Here<T: 'static>(std::mem::ManuallyDrop<T>, std::thread::ThreadId);
// SAFETY: до содержимого добирается только поток, который его создал (проверка в get и drop).
unsafe impl<T> Send for Here<T> {}
unsafe impl<T> Sync for Here<T> {}
impl<T> Here<T> {
    fn new(t: T) -> Self { Here(std::mem::ManuallyDrop::new(t), std::thread::current().id()) }
    fn get(&self) -> &T { assert!(self.1 == std::thread::current().id(), "плагины живут в главном потоке"); &self.0 }
}
impl<T> Drop for Here<T> {
    // SAFETY: один раз и в своём потоке; в чужом память останется занятой, это безопасно.
    fn drop(&mut self) { if self.1 == std::thread::current().id() { unsafe { std::mem::ManuallyDrop::drop(&mut self.0) } } }
}

struct Plugin {
    file: String,
    time: Option<SystemTime>,
    title: String,
    tables: Vec<String>,
    previews: Vec<String>,
    /// Встроенное окно, внутри которого плагин показан: пока это только "build".
    menu: String,
    code: Option<Here<Rc<Module>>>,
    error: String,
}
#[derive(Default)]
pub struct Plugins {
    vm: Option<Here<Rc<RefCell<Vm>>>>,
    list: Vec<Plugin>,
    looked: Option<Instant>,
}

// Окно и редактор одалживаются плагину только на время вызова.
thread_local! {
    static UI: Cell<*mut Ui> = const { Cell::new(null_mut()) };
    static ED: Cell<*mut Ed> = const { Cell::new(null_mut()) };
}
fn ui<X>(vm: &Vm, f: impl FnOnce(&mut Ui) -> X) -> R<X> {
    let p = UI.get();
    if p.is_null() { return Err(vm.fail("RuntimeError", tl("окно можно рисовать только в функции draw"))) }
    // SAFETY: указатель живёт, пока идёт draw, и второй ссылки в это время нет: вложенные окна меняют его сами.
    Ok(f(unsafe { &mut *p }))
}
fn ed<X>(vm: &Vm, f: impl FnOnce(&mut Ed) -> X) -> R<X> {
    let p = ED.replace(null_mut());
    if p.is_null() { return Err(vm.fail("RuntimeError", tl("редактор сейчас занят"))) }
    // SAFETY: то же; на время вызова указатель забран, поэтому вторую ссылку взять нельзя.
    let r = f(unsafe { &mut *p });
    ED.set(p);
    Ok(r)
}
/// Рисует вложенное содержимое в другом окне.
fn inside(vm: &mut Vm, u: &mut Ui, f: &V) -> R<()> {
    let old = UI.replace(u);
    let r = vm.call(f, Args::default());
    UI.set(old);
    r.map(|_| ())
}
fn text(v: &V) -> String {
    match v { V::Str(s) => s.to_string(), V::Int(i) => i.to_string(), V::Float(n) => format!("{}", (n * 1000.0).round() / 1000.0), V::Bool(b) => (if *b { tl("да") } else { tl("нет") }).into(), V::None => "—".into(), _ => "…".into() }
}
fn data(vm: &Vm, v: &V) -> R<Value> { to_json(v).map_err(|e| vm.fail("TypeError", e)) }
/// Число тем же видом, каким было: целое остаётся целым.
fn number(n: f64, whole: bool) -> V { if whole { V::Int(n.round() as i64) } else { V::Float(n) } }

/// Плагин видит свою папку и больше ничего.
struct Desk { root: Rc<RefCell<std::path::PathBuf>> }
impl Host for Desk {
    fn print(&self, t: &str) { forge_runtime::log::push("info", tl("плагин"), t) }
    fn file(&self, from: &str, name: &str) -> Option<Result<(String, String), String>> { forge_runtime::python::beside(&self.root.borrow(), from, name) }
}

fn machine(root: std::path::PathBuf) -> Vm {
    let mut vm = Vm::new(Rc::new(Desk { root: Rc::new(RefCell::new(root)) }), forge_runtime::python::clock);
    vm.limits.time = 3.0;
    vm.limits.memory = 256 << 20;
    let mut add = |of: &str, name: &str, f: fn(&mut Vm, &Args) -> R| vm.give(of, name, f);

    add("ui", "label", |m, a| ui(m, |u| { u.label(say(text(&a.at(0)))); }).map(|_| V::None));
    add("ui", "heading", |m, a| ui(m, |u| { u.heading(say(text(&a.at(0)))); }).map(|_| V::None));
    add("ui", "weak", |m, a| ui(m, |u| { u.weak(say(text(&a.at(0)))); }).map(|_| V::None));
    add("ui", "line", |m, _| ui(m, |u| { u.separator(); }).map(|_| V::None));
    add("ui", "button", |m, a| { let t = m.str_arg(a, 0, "button")?; ui(m, |u| u.button(say(&*t)).clicked()).map(V::Bool) });
    add("ui", "number", |m, a| {
        let (t, was) = (m.str_arg(a, 0, "number")?, a.at(1));
        let mut v = m.number(&was, "number")?;
        let side = |m: &Vm, i: usize, or: f64| if a.at(i).is_none() { Ok(or) } else { m.number(&a.at(i), "number") };
        let (lo, hi, step) = (side(m, 2, f64::MIN)?, side(m, 3, f64::MAX)?, (v.abs() * 0.01).max(0.01));
        ui(m, |u| { u.horizontal(|u| { u.add(DragValue::new(&mut v).speed(step).max_decimals(3).range(lo..=hi)); u.label(say(&*t)); }); number(v, matches!(was, V::Int(_))) })
    });
    add("ui", "slider", |m, a| {
        let t = m.str_arg(a, 0, "slider")?;
        let (mut v, lo, hi) = (m.number(&a.at(1), "slider")?, m.number(&a.at(2), "slider")?, m.number(&a.at(3), "slider")?);
        let whole = matches!(a.at(1), V::Int(_)) && lo.fract() == 0.0 && hi.fract() == 0.0;
        ui(m, |u| { let s = Slider::new(&mut v, lo..=hi).text(&*t); u.add(if whole { s.integer() } else { s }); number(v, whole) })
    });
    add("ui", "check", |m, a| { let (t, mut v) = (m.str_arg(a, 0, "check")?, m.truth(&a.at(1))?); ui(m, |u| { u.checkbox(&mut v, say(&*t)); v }).map(V::Bool) });
    add("ui", "text", |m, a| { let (t, mut v) = (m.str_arg(a, 0, "text")?, m.str_arg(a, 1, "text")?.to_string()); ui(m, |u| { u.horizontal(|u| { u.add(TextEdit::singleline(&mut v).id_salt(&*t).desired_width(180.0)); u.label(say(&*t)); }); })?; Ok(v.into()) });
    add("ui", "choice", |m, a| {
        let (t, mut v, all) = (m.str_arg(a, 0, "choice")?, m.str_arg(a, 1, "choice")?.to_string(), m.spread(&a.at(2))?);
        ui(m, |u| { u.horizontal(|u| { egui::ComboBox::from_id_salt(&*t).selected_text(say(&v)).show_ui(u, |u| for x in &all { let x = text(x); u.selectable_value(&mut v, x.clone(), say(x)); }); u.label(say(&*t)); }); })?;
        Ok(v.into())
    });
    add("ui", "record", |m, a| {
        let (t, table, v) = (m.str_arg(a, 0, "record")?, m.str_arg(a, 1, "record")?, m.str_arg(a, 2, "record")?.to_string());
        let n = ed(m, |e| e.names())?;
        ui(m, |u| u.horizontal(|u| {
            let list = n.refs.get(&*table).map(Vec::as_slice).unwrap_or(&[]);
            let name = list.iter().find(|x| x.0 == v).map_or(v.clone(), |x| x.1.clone());
            let r = crate::fields::pick(u, &t, &name, 180.0, |q| list.iter().filter(|x| q.is_empty() || q.score(&format!("{} {}", x.1, x.0)) > 0).map(|x| (x.0.clone(), x.1.clone(), x.0.clone())).collect());
            u.label(say(&*t));
            r.unwrap_or(v)
        }).inner).map(V::from)
    });
    add("ui", "row", |m, a| { let u = UI.get(); ui(m, |_| ())?; let mut r = Ok(()); let f = a.at(0); unsafe { &mut *u }.horizontal(|u| r = inside(m, u, &f)); r.map(|_| V::None) });
    add("ui", "group", |m, a| { let (t, f, u) = (m.str_arg(a, 0, "group")?, a.at(1), UI.get()); ui(m, |_| ())?; let mut r = Ok(()); egui::CollapsingHeader::new(RichText::new(say(&*t)).strong()).default_open(true).show(unsafe { &mut *u }, |u| r = inside(m, u, &f)); r.map(|_| V::None) });
    add("ui", "columns", |m, a| { let (all, u) = (m.spread(&a.at(0))?, UI.get()); ui(m, |_| ())?; unsafe { &mut *u }.columns(all.len().max(1), |c| all.iter().zip(c).try_for_each(|(f, u)| inside(m, u, f)))?; Ok(V::None) });
    // Таблица: заголовки и строки. Вернёт номер нажатой строки или None.
    add("ui", "table", |m, a| {
        let (name, head) = (m.str_arg(a, 0, "table")?, m.spread(&a.at(1))?);
        let mut rows = vec![];
        for r in m.spread(&a.at(2))? { rows.push(m.spread(&r)?) }
        ui(m, |u| {
            let mut hit = V::None;
            egui::ScrollArea::horizontal().id_salt(&*name).show(u, |u| egui::Grid::new(&*name).striped(true).min_col_width(60.0).spacing([14.0, 4.0]).show(u, |u| {
                for h in &head { u.strong(say(text(h))); }
                u.end_row();
                for (i, r) in rows.iter().enumerate() { for c in r { if u.add(egui::Label::new(text(c)).sense(egui::Sense::click())).clicked() { hit = i.into() } } u.end_row(); }
            }));
            hit
        })
    });
    // График: {"имя": [числа]}.
    add("ui", "plot", |m, a| {
        let name = m.str_arg(a, 0, "plot")?;
        let V::Dict(d) = a.at(1) else { return Err(m.fail("TypeError", tl("plot: вторым нужен словарь «имя: список чисел»"))) };
        let lines: Vec<_> = d.map.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let mut all = vec![];
        for (k, v) in lines { let mut l = vec![]; for x in m.spread(&v)? { l.push(m.number(&x, "plot")?) } all.push((text(&k), l)) }
        ui(m, |u| { egui_plot::Plot::new(&*name).height(180.0).legend(egui_plot::Legend::default()).allow_scroll(false).show(u, |p| for (n, v) in all { p.line(egui_plot::Line::new(n, egui_plot::PlotPoints::from_ys_f64(&v))) }); })?;
        Ok(V::None)
    });

    add("ed", "rows", |m, a| {
        let t = m.str_arg(a, 0, "rows")?;
        let v = ed(m, |e| { let c = e.ws.project.collection(&t).cloned()?; let rows = e.ws.rows(&c); let d = e.ws.doc(&c.file).ok()?; Some(rows.into_iter().map(|(id, label, p)| json!({ "id": id, "label": label, "value": d.get(&p) })).collect::<Vec<_>>()) })?;
        match v { Some(v) => m.from_json(&Value::Array(v), false), None => Err(m.fail("KeyError", tf!("таблицы «{t}» нет"))) }
    });
    add("ed", "get", |m, a| { let (t, id) = (m.str_arg(a, 0, "get")?, m.str_arg(a, 1, "get")?); let v = ed(m, |e| row(e, &t, &id).and_then(|(f, p)| e.ws.doc(&f).ok()?.get(&p)))?; m.from_json(&v.unwrap_or_default(), false) });
    add("ed", "read", |m, a| { let f = m.str_arg(a, 0, "read")?; let p = if a.len() > 1 { m.str_arg(a, 1, "read")? } else { "".into() }; let v = ed(m, |e| e.ws.doc(&f).ok().and_then(|d| d.get(&p)))?; m.from_json(&v.unwrap_or_default(), false) });
    // Правки одним шагом отмены: {table, id, key, value}, {table, id, add: запись}, {table, id, remove: True}, {file, path, value}.
    add("ed", "edit", |m, a| {
        let label = m.str_arg(a, 0, "edit")?;
        let list = data(m, &a.at(1))?;
        let r = ed(m, |e| changes(e, list.as_array().map_or(&[], Vec::as_slice)).map(|ops| e.edit(&label, ops)))?;
        r.map(V::Bool).map_err(|x| m.fail("ValueError", x))
    });
    add("ed", "say", |m, a| { let t = text(&a.at(0)); ed(m, |e| e.say(t))?; Ok(V::None) });
    add("ed", "pick", |m, a| { let (t, id) = (m.str_arg(a, 0, "pick")?.to_string(), m.str_arg(a, 1, "pick")?.to_string()); ed(m, |e| { e.open(Tab::Table(t.clone())); e.pick = Pick::Record(t, id) })?; Ok(V::None) });
    add("ed", "picked", |m, _| match ed(m, |e| if let Pick::Record(t, id) = &e.pick { Some((t.clone(), id.clone())) } else { None })? { Some((t, id)) => m.tuple(vec![t.into(), id.into()]), None => Ok(V::None) });
    add("ed", "command", |m, a| { let id = m.str_arg(a, 0, "command")?.to_string(); ed(m, |e| e.busy = Some(id))?; Ok(V::None) });
    // Запуск из проекта с подстановками: ed.run("Собрать игру", {"preset": "qwen4"}).
    add("ed", "run", |m, a| {
        let name = m.str_arg(a, 0, "run")?.to_string();
        let vars = if a.at(1).is_none() { json!({}) } else { data(m, &a.at(1))? };
        let vars = crate::run::vars(&vars);
        ed(m, |e| crate::run::start_with(e, &name, vars))?;
        Ok(V::None)
    });
    add("ed", "running", |m, _| ed(m, |e| e.run.running()).map(V::Bool));
    vm
}
fn changes(e: &mut Ed, list: &[Value]) -> Result<Vec<Op>, String> {
    let mut ops = vec![];
    for t in list {
        let s = |k: &str| t[k].as_str().ok_or_else(|| tf!("в правке нет «{k}»"));
        let value = t["value"].clone();
        if t["file"].is_string() { ops.push(Op::set(s("file")?, s("path")?, value)); continue }
        let (table, id) = (s("table")?, s("id")?);
        let c = e.ws.project.collection(table).cloned().ok_or(tf!("таблицы «{table}» нет"))?;
        if !t["add"].is_null() {
            let mut v = t["add"].clone();
            if !c.key.is_empty() { let mut m = serde_json::Map::from_iter([(c.key.clone(), json!(id))]); m.extend(v.as_object().cloned().unwrap_or_default().into_iter().filter(|x| x.0 != c.key)); v = Value::Object(m) }
            arrange(&c.fields, &mut v);
            ops.push(Op::set(&c.file, &if c.key.is_empty() { join(&c.at, id) } else { format!("{}/-", c.at) }, v));
            continue;
        }
        let (f, p) = row(e, table, id).ok_or(tf!("записи «{id}» нет в «{table}»"))?;
        if t["remove"] == true { ops.push(Op::remove(&f, &p)) } else { ops.push(Op::set(&f, &join(&p, s("key")?), value)) }
    }
    // Удаления с конца: иначе номера в списке сдвинутся.
    ops.sort_by_key(|o| match o { Op::Remove { path, .. } => (1, std::cmp::Reverse(path.rsplit('/').next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0))), _ => (0, std::cmp::Reverse(0)) });
    Ok(ops)
}
/// Поля по порядку из описания: файл читает человек.
fn arrange(fields: &[forge_core::Field], v: &mut Value) {
    match v {
        Value::Object(m) => {
            let mut old = std::mem::take(m);
            for f in fields { if let Some(mut x) = old.shift_remove(&f.key) { arrange(&f.fields, &mut x); m.insert(f.key.clone(), x); } }
            m.extend(old);
        }
        Value::Array(a) => for x in a { arrange(fields.first().map_or(&[], |f| &f.fields), x) },
        _ => {}
    }
}
fn row(e: &mut Ed, t: &str, id: &str) -> Option<(String, String)> {
    let c = e.ws.project.collection(t).cloned()?;
    e.ws.rows(&c).into_iter().find(|r| r.0 == id).map(|r| (c.file, r.2))
}
fn within<R>(e: &mut Ed, u: Option<&mut Ui>, f: impl FnOnce() -> R) -> R {
    let (a, b) = (ED.replace(e), UI.replace(u.map_or(null_mut(), |u| u)));
    let r = f();
    ED.set(a);
    UI.set(b);
    r
}

impl Plugins {
    pub fn for_table(&self, t: &str) -> Vec<(String, String)> {
        self.list.iter().filter(|p| p.tables.iter().any(|x| x == t)).map(|p| (p.file.clone(), p.title.clone())).collect()
    }
    pub fn all(&self) -> Vec<(String, String)> {
        self.list.iter().filter(|p| p.code.as_ref().is_some_and(|c| Vm::find(c.get(), "draw").is_some()) || !p.error.is_empty()).map(|p| (p.file.clone(), p.title.clone())).collect()
    }
    /// Плагины, которые проект добавил в встроенное окно движка.
    pub fn in_menu(&self, menu: &str) -> Vec<(String, String)> {
        self.list.iter().filter(|p| p.menu == menu).map(|p| (p.file.clone(), p.title.clone())).collect()
    }
    pub fn can_preview(&self, t: &str) -> bool {
        self.list.iter().any(|p| p.previews.iter().any(|x| x == t))
    }
}
/// Плагины и что они умеют без окна: для нейросетей.
pub fn abilities(e: &Ed) -> Value {
    e.plugins.list.iter().map(|p| {
        let names: Vec<String> = p.code.as_ref().and_then(|c| Vm::find(c.get(), "actions")).map(|v| if let V::Dict(d) = v { d.map.borrow().keys().map(text).collect() } else { vec![] }).unwrap_or_default();
        json!({ "file": p.file, "title": p.title, "about": p.code.as_ref().and_then(|c| Vm::find(c.get(), "about")).map(|v| text(&v)), "actions": names, "error": p.error })
    }).collect()
}
pub fn act(e: &mut Ed, file: &str, name: &str, args: &Value) -> Result<Value, String> {
    let p = e.plugins.list.iter().find(|p| p.file == file).ok_or(tl("такого плагина нет"))?;
    if !p.error.is_empty() { return Err(p.error.clone()) }
    let f = p.code.as_ref().and_then(|c| Vm::find(c.get(), "actions")).and_then(|v| if let V::Dict(d) = v { d.map.borrow().get(&V::from(name)).cloned() } else { None }).ok_or(tl("такого действия нет"))?;
    let args = if args.is_null() { json!({}) } else { args.clone() };
    let vm = e.plugins.vm.as_ref().map(|v| v.get().clone()).ok_or(tl("плагины не готовы"))?;
    within(e, None, || vm.borrow_mut().enter(|m| { let a = m.from_json(&args, false)?; let r = m.call(&f, Args::of(vec![a]))?; data(m, &r) })).map_err(|x| x.to_string())
}
/// Раз в секунду: новые и изменённые плагины.
pub fn refresh(e: &mut Ed) {
    if e.plugins.looked.is_some_and(|t| t.elapsed().as_millis() < 1000) {
        return;
    }
    e.plugins.looked = Some(Instant::now());
    let files: Vec<String> = e.ws.files.iter().filter(|f| f.ends_with(".py") && (f.starts_with("editor/") || f.contains("/editor/"))).cloned().collect();
    if files.is_empty() && e.plugins.list.is_empty() { return }
    let root = e.ws.root.clone();
    let vm = e.plugins.vm.get_or_insert_with(|| Here::new(Rc::new(RefCell::new(machine(root))))).get().clone();
    e.plugins.list.retain(|p| files.contains(&p.file));
    for f in files {
        let time = std::fs::metadata(e.ws.root.join(&f)).and_then(|m| m.modified()).ok();
        if e.plugins.list.iter().any(|p| p.file == f && p.time == time) { continue }
        e.plugins.list.retain(|p| p.file != f);
        let src = std::fs::read_to_string(e.ws.root.join(&f)).unwrap_or_default();
        // У каждого файла своя среда: чужие глобальные имена он не портит.
        let made = within(e, None, || vm.borrow_mut().load(&f, &src));
        let mut p = Plugin { title: f.rsplit('/').next().unwrap().trim_end_matches(".py").into(), file: f, time, tables: vec![], previews: vec![], menu: String::new(), code: None, error: String::new() };
        match made {
            Ok(t) => {
                let words = |n: &str| Vm::find(&t, n).and_then(|v| serde_json::from_value(to_json(&v).ok()?).ok()).unwrap_or_default();
                if let Some(V::Str(s)) = Vm::find(&t, "title") { p.title = s.to_string() }
                if let Some(V::Str(s)) = Vm::find(&t, "menu") { p.menu = s.to_string() }
                p.tables = words("tables");
                p.previews = words("previews");
                p.code = Some(Here::new(t));
            }
            Err(x) => { p.error = x.to_string(); forge_runtime::log::push("error", &p.file, x.to_string()) }
        }
        e.plugins.list.push(p);
        e.plugins.list.sort_by(|a, b| a.file.cmp(&b.file));
        if e.want_preview { e.seen = 0; e.preview = None }
    }
}
pub fn draw(u: &mut Ui, e: &mut Ed, file: &str) {
    egui::ScrollArea::vertical().auto_shrink(false).show(u, |u| body(u, e, file));
}
/// Содержимое окна плагина без прокрутки: его вкладывают в другое окно.
pub fn body(u: &mut Ui, e: &mut Ed, file: &str) {
    let Some(p) = e.plugins.list.iter_mut().find(|p| p.file == file) else { u.label(tl("Плагина больше нет")); return };
    if !p.error.is_empty() {
        let t = p.error.clone();
        u.colored_label(crate::theme::colors(u).bad, &t);
        u.horizontal(|u| { if u.button(tl("Открыть код")).clicked() { e.open_file(file, None) } if u.button(tl("Попробовать ещё раз")).clicked() { e.plugins.list.iter_mut().find(|p| p.file == file).unwrap().error.clear() } });
        return;
    }
    let Some(f) = p.code.as_ref().and_then(|c| Vm::find(c.get(), "draw")) else { u.label(tl("У плагина нет окна")); return };
    let Some(vm) = e.plugins.vm.as_ref().map(|v| v.get().clone()) else { return };
    if let Err(x) = within(e, Some(u), || vm.borrow_mut().call(&f, Args::default())) {
        forge_runtime::log::push("error", file, x.to_string());
        if let Some(p) = e.plugins.list.iter_mut().find(|p| p.file == file) { p.error = x.to_string() }
    }
}
/// Сцена для просмотра записи: из плагина, а без него просто модель со светом.
pub fn preview(e: &mut Ed, t: &str, id: &str) -> Option<Vec<scene::Entity>> {
    let f = e.plugins.list.iter().find(|p| p.previews.iter().any(|x| x == t)).and_then(|p| Some((p.file.clone(), Vm::find(p.code.as_ref()?.get(), "preview")?)));
    let mut list: Value = if let Some((file, f)) = f {
        let vm = e.plugins.vm.as_ref().map(|v| v.get().clone())?;
        let r = within(e, None, || vm.borrow_mut().enter(|m| { let r = m.call(&f, Args::of(vec![t.into(), id.into()]))?; data(m, &r) }));
        match r { Ok(v) => v, Err(x) => { e.fail(format!("{file}: {x}")); return None } }
    } else {
        let c = e.ws.project.collection(t).cloned()?;
        let (f, p) = row(e, t, id)?;
        let m = e.ws.doc(&f).ok()?.get(&join(&p, &c.model))?;
        json!([
            { "id": "model", "name": id, "components": { "model": { "file": m } } },
            { "id": "sun", "components": { "transform": { "rotation": [-35, 40, 0] }, "light": { "kind": "sun" } } },
            { "id": "air", "components": { "environment": { "background": "#12161D", "power": 0.7 } } }
        ])
    };
    // Шейдер берёт параметры по номеру: порядок по именам.
    list.sort_all_objects();
    let (all, bad) = scene::expand(&json!({ "entities": list }), &mut |f| e.ws.doc(f).ok().map(|d| d.to_value()));
    if let Some(b) = bad.first() { e.fail(b.clone()) }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plugins_are_jailed() {
        let mut l = machine(std::env::temp_dir());
        for bad in ["import os", "import sys", "import io", "open('x')", "eval('1')", "exec('1')", "__import__('os')"] { assert!(l.load("a.py", bad).is_err(), "{bad}") }
        l.limits.time = 0.05;
        assert!(l.load("a.py", "while True: pass").err().unwrap().to_string().contains("бесконечный"));
        assert!(l.load("a.py", "ui.label('x')").err().unwrap().to_string().contains("draw"));
    }
}
