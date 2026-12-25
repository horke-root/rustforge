//! Одна таблица действий для всех: Python, C#, нативные плагины и нейросеть вызывают мир одинаково.
//!
//! Новое действие добавляется один раз, строкой `calls.add(...)`, и сразу доступно всем языкам.
use crate::level::{self, Level, Parts};
use crate::registry::to_vec3;
use crate::{Game, Mode};
use bevy::prelude::*;
use serde_json::{Map, Value, json};
use std::cell::Cell;
use std::collections::HashMap;

pub type Call = fn(&mut World, &Args) -> Result<Value, String>;

#[derive(Clone)]
pub struct About {
    pub name: &'static str,
    pub args: &'static str,
    pub help: &'static str,
    pub call: Call,
}
#[derive(Resource, Default)]
pub struct Calls {
    pub list: Vec<About>,
    index: HashMap<&'static str, usize>,
}
impl Calls {
    pub fn has(&self, name: &str) -> bool { self.index.contains_key(name) }
    pub fn add(&mut self, name: &'static str, args: &'static str, help: &'static str, call: Call) {
        self.index.insert(name, self.list.len());
        self.list.push(About { name, args, help, call });
    }
}

pub struct Args<'a> {
    pub list: &'a [Value],
    /// Чей скрипт вызывает.
    pub me: Option<Entity>,
}
impl Args<'_> {
    pub fn get(&self, i: usize) -> &Value {
        self.list.get(i).unwrap_or(&Value::Null)
    }
    pub fn s(&self, i: usize) -> Result<&str, String> {
        self.get(i).as_str().ok_or_else(|| format!("значение {}: нужен текст", i + 1))
    }
    pub fn f(&self, i: usize, by: f32) -> f32 {
        self.get(i).as_f64().map_or(by, |v| v as f32)
    }
    pub fn v3(&self, i: usize) -> Vec3 {
        to_vec3(self.get(i))
    }
    /// Сущность: номер, имя или nil (сам скрипт).
    pub fn entity(&self, w: &mut World, i: usize) -> Result<Entity, String> {
        match self.get(i) {
            Value::Null => self.me.ok_or("не сказано, какая сущность".into()),
            Value::String(s) => find(w, s).ok_or_else(|| format!("«{s}» не найдено")),
            v => entity(v).filter(|e| w.get_entity(*e).is_ok()).ok_or("такой сущности уже нет".into()),
        }
    }
}
pub fn entity(v: &Value) -> Option<Entity> {
    Entity::try_from_bits(v.as_i64()? as u64)
}
pub fn number(e: Entity) -> Value {
    json!(e.to_bits() as i64)
}
pub fn list3(v: Vec3) -> Value {
    json!([v.x, v.y, v.z])
}

pub fn find(w: &mut World, name: &str) -> Option<Entity> {
    if let Some(e) = w.resource::<Level>().map.get(name) {
        return Some(*e);
    }
    w.query::<(Entity, &Name)>().iter(w).find(|(_, n)| n.as_str() == name).map(|x| x.0)
}

pub fn call(w: &mut World, name: &str, list: &[Value], me: Option<Entity>) -> Result<Value, String> {
    let c = w.resource::<Calls>();
    let f = c.index.get(name).map(|i| c.list[*i].call).ok_or_else(|| format!("действия «{name}» нет"))?;
    f(w, &Args { list, me })
}

// --- Мир для скриптов. Пока скрипт работает, мир принадлежит только ему. ---

thread_local! {
    static WORLD: Cell<*mut World> = const { Cell::new(std::ptr::null_mut()) };
    static ME: Cell<Option<Entity>> = const { Cell::new(None) };
}
/// Отдаёт мир скрипту на время вызова f.
pub fn lend<R>(w: &mut World, me: Option<Entity>, f: impl FnOnce() -> R) -> R {
    struct Back(*mut World, Option<Entity>);
    impl Drop for Back {
        fn drop(&mut self) {
            WORLD.set(self.0);
            ME.set(self.1);
        }
    }
    // Старое значение вернётся, даже если скрипт упадёт.
    let _back = Back(WORLD.replace(w), ME.replace(me));
    f()
}
/// Мир, отданный скрипту. Вне вызова скрипта мира нет, и это ошибка, а не порча памяти.
pub fn borrow<R>(f: impl FnOnce(&mut World, Option<Entity>) -> R) -> Result<R, String> {
    let p = WORLD.replace(std::ptr::null_mut());
    if p.is_null() {
        return Err("вызов вне кадра игры".into());
    }
    struct Back(*mut World);
    impl Drop for Back {
        fn drop(&mut self) {
            WORLD.set(self.0);
        }
    }
    let _back = Back(p);
    // SAFETY: указатель кладёт lend из живого &mut World и убирает до возврата. Пока мы здесь, ячейка пуста, второй &mut взять нельзя.
    Ok(f(unsafe { &mut *p }, ME.get()))
}

/// Сообщение скрипту: кому (None: всем), имя, данные.
#[derive(Resource, Default)]
pub struct Mail(pub Vec<(Option<Entity>, String, Value)>);
/// Сохранения игрока.
#[derive(Resource, Default)]
struct Saved(Option<Map<String, Value>>);

fn saves(w: &World) -> std::path::PathBuf {
    let base = std::env::var_os("FORGE_SAVES").or_else(|| std::env::var_os("LOCALAPPDATA")).or_else(|| std::env::var_os("XDG_DATA_HOME")).map(std::path::PathBuf::from).unwrap_or_else(|| ".".into());
    let name: String = w.resource::<Game>().project.name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    base.join("Forge").join(name).join("save.json")
}
fn saved(w: &mut World) -> Map<String, Value> {
    if w.resource::<Saved>().0.is_none() {
        let v = match forge_core::disk::packed() { Some(p) => (p.load)("save.json"), None => std::fs::read_to_string(saves(w)).ok() }.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        w.resource_mut::<Saved>().0 = Some(v);
    }
    w.resource::<Saved>().0.clone().unwrap()
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Mail>().init_resource::<Saved>();
    let mut c = Calls::default();
    // Сущности
    c.add("find", "имя", "Сущность по имени или id, иначе nil.", |w, a| { let n = a.s(0)?.to_string(); Ok(find(w, &n).map_or(Value::Null, number)) });
    c.add("tagged", "метка", "Все сущности с этой меткой.", |w, a| {
        let t = a.s(0)?.to_string();
        Ok(w.query::<(Entity, &Parts)>().iter(w).filter(|(_, p)| p.0.get("tag").and_then(|v| v["tags"].as_str()).is_some_and(|s| s.split_whitespace().any(|x| x == t))).map(|x| number(x.0)).collect())
    });
    c.add("name", "сущность", "Имя сущности.", |w, a| { let e = a.entity(w, 0)?; Ok(json!(w.get::<Name>(e).map(|n| n.as_str().to_string()))) });
    c.add("alive", "сущность", "Есть ли ещё такая.", |w, a| Ok(json!(a.entity(w, 0).is_ok())));
    c.add("children", "сущность", "Вложенные сущности.", |w, a| { let e = a.entity(w, 0)?; Ok(w.get::<Children>(e).map(|c| c.iter().map(number).collect()).unwrap_or(json!([]))) });
    c.add("parent", "сущность, новый_родитель?", "Родитель; со вторым значением меняет его (false: убрать).", |w, a| {
        let e = a.entity(w, 0)?;
        if a.list.len() > 1 {
            if a.get(1) == &json!(false) { w.entity_mut(e).remove::<ChildOf>(); } else { let p = a.entity(w, 1)?; if p == e { return Err("сущность нельзя вложить в себя".into()) } w.entity_mut(e).insert(ChildOf(p)); }
        }
        Ok(w.get::<ChildOf>(e).map_or(Value::Null, |c| number(c.parent())))
    });
    c.add("spawn", "заготовка или таблица компонентов, место?, компоненты_поверх?", "Создаёт сущность.", |w, a| {
        let mut parts = a.get(2).as_object().cloned().unwrap_or_default();
        let e = match a.get(0) {
            Value::String(f) => level::prefab(w, &f.clone(), &parts)?,
            Value::Object(m) => { let mut all = m.clone(); all.append(&mut parts); level::spawn(w, "сущность", None, &all) }
            _ => return Err("нужна заготовка или таблица компонентов".into()),
        };
        if !a.get(1).is_null() && let Some(mut t) = w.get_mut::<Transform>(e) { t.translation = a.v3(1) }
        if let Some(t) = w.get::<Transform>(e).copied() { w.entity_mut(e).insert(GlobalTransform::from(t)); }
        Ok(number(e))
    });
    c.add("destroy", "сущность, через_секунд?", "Убирает сущность вместе с вложенными.", |w, a| {
        let e = a.entity(w, 0)?;
        w.entity_mut(e).insert(Doomed(a.f(1, 0.0)));
        Ok(Value::Null)
    });
    c.add("get", "сущность, компонент", "Поля компонента таблицей.", |w, a| { let e = a.entity(w, 0)?; Ok(w.get::<Parts>(e).and_then(|p| p.0.get(a.get(1).as_str()?)).cloned().unwrap_or_default()) });
    c.add("set", "сущность, компонент, поля", "Меняет названные поля компонента, остальные не трогает. nil убирает компонент.", |w, a| {
        let (e, id) = (a.entity(w, 0)?, a.s(1)?.to_string());
        let Value::Object(new) = a.get(2) else { level::drop_part(w, e, &id); return Ok(Value::Null) };
        let mut v = w.get::<Parts>(e).and_then(|p| p.0.get(&id)).and_then(Value::as_object).cloned().unwrap_or_default();
        v.extend(new.clone());
        level::put(w, e, &id, Value::Object(v)).map(|_| Value::Null)
    });
    c.add("show", "сущность, да_или_нет", "Показывает или прячет.", |w, a| { let e = a.entity(w, 0)?; w.entity_mut(e).insert(if a.get(1) == &json!(false) { Visibility::Hidden } else { Visibility::Inherited }); Ok(Value::Null) });
    // Место и движение
    c.add("pos", "сущность, новое?", "Место в мире; со вторым значением ставит.", |w, a| {
        let e = a.entity(w, 0)?;
        if !a.get(1).is_null() { set_pos(w, e, a.v3(1)) }
        Ok(list3(w.get::<Transform>(e).map_or(Vec3::ZERO, |t| t.translation)))
    });
    c.add("rot", "сущность, новый?", "Поворот в градусах; со вторым значением ставит.", |w, a| {
        let e = a.entity(w, 0)?;
        if !a.get(1).is_null() && let Some(mut t) = w.get_mut::<Transform>(e) { t.rotation = level::turn(a.v3(1)) }
        Ok(list3(w.get::<Transform>(e).map_or(Vec3::ZERO, |t| level::angles(t.rotation))))
    });
    c.add("scale", "сущность, новый?", "Размер; со вторым значением ставит.", |w, a| {
        let e = a.entity(w, 0)?;
        if !a.get(1).is_null() && let Some(mut t) = w.get_mut::<Transform>(e) { t.scale = a.v3(1) }
        Ok(list3(w.get::<Transform>(e).map_or(Vec3::ONE, |t| t.scale)))
    });
    c.add("world_pos", "сущность", "Место с учётом родителей.", |w, a| { let e = a.entity(w, 0)?; Ok(list3(w.get::<GlobalTransform>(e).map_or(Vec3::ZERO, |t| t.translation()))) });
    c.add("forward", "сущность", "Куда смотрит.", |w, a| { let e = a.entity(w, 0)?; Ok(list3(w.get::<Transform>(e).map_or(Vec3::NEG_Z, |t| *t.forward()))) });
    c.add("look_at", "сущность, точка, доля?", "Поворачивает к точке. Доля меньше 1: поворот плавный.", |w, a| {
        let (e, p, k) = (a.entity(w, 0)?, a.v3(1), a.f(2, 1.0).clamp(0.0, 1.0));
        if let Some(mut t) = w.get_mut::<Transform>(e) && p.distance_squared(t.translation) > 1e-8 {
            let up = if (p - t.translation).normalize().y.abs() > 0.999 { Vec3::Z } else { Vec3::Y };
            t.rotation = t.rotation.slerp(t.looking_at(p, up).rotation, k);
        }
        Ok(Value::Null)
    });
    c.add("turn", "сущность, градусы", "Поворачивает на столько градусов вокруг своих осей.", |w, a| { let (e, r) = (a.entity(w, 0)?, level::turn(a.v3(1))); if let Some(mut t) = w.get_mut::<Transform>(e) { t.rotation *= r } Ok(Value::Null) });
    c.add("move", "сущность, сдвиг", "Сдвигает вдоль своих осей.", |w, a| { let (e, v) = (a.entity(w, 0)?, a.v3(1)); if let Some(t) = w.get::<Transform>(e).copied() { set_pos(w, e, t.translation + t.rotation * v) } Ok(Value::Null) });
    #[cfg(any(feature = "physics2d", feature = "physics3d"))]
    {
        use crate::physics::Bodies;
        c.add("vel", "сущность, новая?", "Скорость тела; со вторым значением ставит.", |w, a| {
            let e = a.entity(w, 0)?;
            if !a.get(1).is_null() { let v = a.v3(1); let list = w.get_resource::<Bodies>().map(|b| b.set_velocity.clone()).unwrap_or_default(); list.iter().any(|f| f(w, e, v)); }
            Ok(w.get_resource::<Bodies>().and_then(|b| b.velocity.iter().find_map(|f| f(w, e))).map_or(Value::Null, list3))
        });
        c.add("push", "сущность, импульс", "Толкает тело.", |w, a| { let (e, v) = (a.entity(w, 0)?, a.v3(1)); let list = w.get_resource::<Bodies>().map(|b| b.push.clone()).unwrap_or_default(); Ok(json!(list.iter().any(|f| f(w, e, v)))) });
        c.add("ray", "откуда, куда_направлен, дальность, плоский?", "Первое препятствие: {entity, point, normal, distance} или nil. Плоский: true для 2D.", |w, a| {
            let list = w.get_resource::<Bodies>().map(|b| b.ray.clone()).unwrap_or_default();
            let flat = a.get(3) == &json!(true);
            let f = if flat { list.last() } else { list.first() };
            let me = a.me;
            Ok(f.and_then(|f| f(w, a.v3(0), a.v3(1), a.f(2, 1000.0), me)).map_or(Value::Null, |h| json!({ "entity": number(h.entity), "point": list3(h.point), "normal": list3(h.normal), "distance": h.distance })))
        });
    }
    #[cfg(feature = "physics3d")]
    {
        use crate::physics::three::Walker;
        c.add("walk", "сущность, скорость, прыжок?", "Ведёт персонажа в этом кадре.", |w, a| { let (e, v, j) = (a.entity(w, 0)?, a.v3(1), a.get(2) == &json!(true)); if let Some(mut x) = w.get_mut::<Walker>(e) { x.wish = v; x.leap |= j } Ok(Value::Null) });
        c.add("grounded", "сущность", "Стоит ли персонаж на земле.", |w, a| { let e = a.entity(w, 0)?; Ok(json!(w.get::<Walker>(e).is_some_and(|x| x.ground))) });
    }
    // Ввод
    c.add("key", "действие", "Нажато ли сейчас.", |w, a| Ok(json!(w.resource::<crate::input::Input>().is(w.resource::<Game>(), a.s(0)?))));
    c.add("pressed", "действие", "Нажали ли в этом кадре.", |w, a| Ok(json!(w.resource::<crate::input::Input>().just(w.resource::<Game>(), a.s(0)?))));
    c.add("axis", "минус, плюс", "От -1 до 1 по двум действиям.", |w, a| Ok(json!(w.resource::<crate::input::Input>().axis(w.resource::<Game>(), a.s(0)?, a.s(1)?))));
    c.add("mouse", "", "Мышь: {x, y, dx, dy, wheel}.", |w, _| { let i = w.resource::<crate::input::Input>(); Ok(json!({ "x": i.mouse.x, "y": i.mouse.y, "dx": i.motion.x, "dy": i.motion.y, "wheel": i.wheel })) });
    c.add("mouse_ray", "", "Луч из камеры под мышью: {start, dir}.", |w, _| {
        let at = w.resource::<crate::input::Input>().mouse;
        let r = w.query_filtered::<(&Camera, &GlobalTransform), With<crate::visual::GameCamera>>().iter(w).filter(|c| c.0.is_active).max_by_key(|c| c.0.order).and_then(|(c, t)| c.viewport_to_world(t, at).ok());
        Ok(r.map_or(Value::Null, |r| json!({ "start": list3(r.origin), "dir": list3(*r.direction) })))
    });
    c.add("press", "клавиша, кадров?", "Нажимает клавишу вместо человека: для проверок и обучения.", |w, a| { let (k, n) = (a.s(0)?.to_string(), a.f(1, 2.0) as u32); w.resource_mut::<crate::input::Input>().fake.insert(k, n.max(1)); Ok(Value::Null) });
    // Связь и прочее
    c.add("send", "сущность или nil, имя, данные?", "Сообщение скриптам: вызовет у них функцию с этим именем.", |w, a| {
        let to = if a.get(0).is_null() { None } else { Some(a.entity(w, 0)?) };
        let m = (to, a.s(1)?.to_string(), a.get(2).clone());
        w.resource_mut::<Mail>().0.push(m);
        Ok(Value::Null)
    });
    c.add("time", "", "Секунд с начала игры.", |w, _| Ok(json!(w.resource::<Time>().elapsed_secs_f64())));
    c.add("speed", "во_сколько_раз", "Замедляет или ускоряет время.", |w, a| { let k = a.f(0, 1.0).clamp(0.0, 20.0); w.resource_mut::<Time<Virtual>>().set_relative_speed(k); Ok(Value::Null) });
    c.add("open_scene", "файл", "Открывает другую сцену.", |w, a| { let f = a.s(0)?.to_string(); w.resource_mut::<Level>().next = Some(f); Ok(Value::Null) });
    c.add("log", "текст", "Строка в консоль.", |_, a| { crate::log::push("info", "скрипт", a.list.iter().map(|v| v.as_str().map_or_else(|| v.to_string(), Into::into)).collect::<Vec<_>>().join(" ")); Ok(Value::Null) });
    c.add("data", "таблица, id?", "Данные игры из таблиц проекта.", |w, a| {
        let (g, id) = (w.resource::<Game>(), a.s(0)?);
        let c = g.project.collection(id).ok_or(format!("таблицы «{id}» нет"))?;
        let v = level::read(&g.root, &c.file).ok_or("файл таблицы не открылся")?;
        let v = if c.at.is_empty() { v } else { v.pointer(&c.at).cloned().unwrap_or_default() };
        let Some(one) = a.get(1).as_str() else { return Ok(v) };
        Ok(match &v { Value::Array(l) => l.iter().find(|r| r[&c.key] == one).cloned().unwrap_or_default(), _ => v.get(one).cloned().unwrap_or_default() })
    });
    c.add("save", "ключ, значение", "Запоминает между запусками.", |w, a| {
        let mut m = saved(w);
        m.insert(a.s(0)?.into(), a.get(1).clone());
        let text = serde_json::to_string(&m).unwrap_or_default();
        if let Some(p) = forge_core::disk::packed() {
            (p.save)("save.json", &text)?;
        } else {
            let f = saves(w);
            std::fs::create_dir_all(f.parent().unwrap()).and_then(|_| std::fs::write(&f, text)).map_err(|e| format!("не сохранилось: {e}"))?;
        }
        w.resource_mut::<Saved>().0 = Some(m);
        Ok(Value::Null)
    });
    c.add("load", "ключ", "То, что запомнили через save.", |w, a| Ok(saved(w).get(a.s(0)?).cloned().unwrap_or_default()));
    c.add("quit", "", "Закрывает игру.", |w, _| { if w.resource::<Game>().target.is_some() { w.resource_mut::<Mode>().paused = true } else { w.write_message(AppExit::Success); } Ok(Value::Null) });
    app.insert_resource(c).add_systems(Update, doom.in_set(crate::Step::Show).run_if(crate::runs));
}

fn set_pos(w: &mut World, e: Entity, p: Vec3) {
    if let Some(mut t) = w.get_mut::<Transform>(e) && p.is_finite() {
        t.translation = p;
    }
}

#[derive(Component)]
struct Doomed(f32);
fn doom(mut commands: Commands, time: Res<Time>, mut q: Query<(Entity, &mut Doomed)>) {
    for (e, mut d) in &mut q {
        d.0 -= time.delta_secs();
        if d.0 <= 0.0 { commands.entity(e).despawn() }
    }
}

/// Справка по всем действиям: для окна помощи и для нейросети.
pub fn help(w: &World) -> String {
    w.resource::<Calls>().list.iter().map(|c| format!("{}({}): {}", c.name, c.args, c.help)).collect::<Vec<_>>().join("\n")
}
