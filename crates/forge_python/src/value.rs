//! Значения языка. Живых объектов движка среди них нет: сущность это номер (`Handle`), а что с ним делать, решает хозяин.
use crate::parser::Code;
use crate::vm::Vm;
use indexmap::{IndexMap, IndexSet};
use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::rc::{Rc, Weak};

pub type R<T = Value> = Result<T, Box<Fail>>;

/// Ошибка программы. kind: имя ошибки Python, такую можно поймать в try. Пусто: предел, он останавливает программу всегда.
#[derive(Clone)]
pub struct Fail {
    pub kind: Rc<str>,
    pub why: String,
    pub line: u32,
    /// Путь к ошибке: файл, строка, функция. Первая запись: само место.
    pub trace: Vec<(Rc<str>, u32, Rc<str>)>,
    pub thrown: Option<Rc<Instance>>,
}
impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if let Some((file, line, _)) = self.trace.first() { write!(f, "{file}:{line}: ")? }
        write!(f, "{}", self.why)?;
        if !self.kind.is_empty() { write!(f, " ({})", self.kind)? }
        for (file, line, name) in self.trace.iter().skip(1).take(6) { write!(f, "\n  из {name}, {file}:{line}")? }
        Ok(())
    }
}

/// Быстрый хеш для имён: их придумал автор кода, подбирать совпадения ему незачем.
#[derive(Default)]
pub struct Fast(u64);
impl Hasher for Fast {
    fn finish(&self) -> u64 { self.0 }
    fn write(&mut self, b: &[u8]) { for c in b.chunks(8) { let mut x = [0; 8]; x[..c.len()].copy_from_slice(c); self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(x)).wrapping_mul(0x517c_c1b7_2722_0a95) } }
}
pub type Names = IndexMap<Rc<str>, Value, BuildHasherDefault<Fast>>;
pub type Map = IndexMap<Value, Value>;

#[derive(Clone, Default)]
pub enum Value {
    #[default]
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Rc<str>),
    /// Три числа: место, скорость, цвет. Не меняется, как число.
    Vec(Rc<[f64; 3]>),
    List(Rc<List>),
    Tuple(Rc<Tuple>),
    Dict(Rc<Dict>),
    Set(Rc<Set>),
    Range(Rc<[i64; 3]>),
    Iter(Rc<RefCell<Walk>>),
    Module(Rc<Module>),
    Class(Rc<Class>),
    Instance(Rc<Instance>),
    Func(Rc<Closure>),
    Native(&'static Native),
    Host(Rc<HostFn>),
    Bound(Rc<(Value, Value)>),
    Super(Rc<(Option<Rc<Class>>, Value)>),
    /// Объект хозяина, например сущность сцены.
    Handle(u64),
}

/// deep: глубина вложенных кортежей. Держит хеш и сравнение ключей от переполнения стека.
pub struct Tuple { pub items: Vec<Value>, pub deep: u32 }
/// Список и множество. Отдельные типы: длинную цепочку вложенных надо уметь разобрать без рекурсии.
#[derive(Default)]
pub struct List(pub RefCell<Vec<Value>>);
#[derive(Default)]
pub struct Set(pub RefCell<IndexSet<Value>>);
/// record: данные из движка. Их поля можно читать и через точку.
#[derive(Default)]
pub struct Dict { pub map: RefCell<Map>, pub record: bool }
pub struct Walk { pub of: Value, pub keys: Option<Vec<Value>>, pub size: usize, pub at: usize }
/// open: чего в модуле нет, о том спрашивают хозяина (forge.key, forge.spawn).
pub struct Module { pub name: Rc<str>, pub of: RefCell<Globals>, pub open: bool }
pub type Globals = IndexMap<Rc<str>, Rc<Slot>, BuildHasherDefault<Fast>>;
#[derive(Default)]
pub struct Slot(pub RefCell<Option<Value>>);
pub struct Class { pub name: Rc<str>, pub base: RefCell<Option<Rc<Class>>>, pub of: RefCell<Names>, pub deep: Cell<u32>, pub own: bool,
    /// Файл и строка, где класс написан.
    pub at: (Rc<str>, u32) }
pub struct Instance { pub class: Rc<Class>, pub has: RefCell<Names> }
pub struct Closure { pub code: Rc<Code>, pub up: Vec<Rc<Slot>>, pub defaults: Vec<Value>, pub home: RefCell<Weak<Class>> }
pub struct Native { pub name: &'static str, pub act: fn(&mut Vm, &Args) -> R, pub names: &'static [&'static str] }
#[allow(clippy::type_complexity)]
pub struct HostFn { pub name: Rc<str>, pub act: Box<dyn Fn(&mut Vm, &Args) -> R> }

#[derive(Default)]
pub struct Args { pub list: Vec<Value>, pub named: Vec<(Rc<str>, Value)> }
impl Args {
    pub fn of(list: Vec<Value>) -> Args { Args { list, named: vec![] } }
    pub fn len(&self) -> usize { self.list.len() }
    pub fn is_empty(&self) -> bool { self.list.is_empty() }
    pub fn at(&self, i: usize) -> Value { self.list.get(i).cloned().unwrap_or_default() }
    pub fn name(&self, n: &str) -> Option<Value> { self.named.iter().find(|x| &*x.0 == n).map(|x| x.1.clone()) }
    pub fn get(&self, n: &str, i: usize) -> Option<Value> { self.name(n).or_else(|| self.list.get(i).cloned()) }
}

impl Class {
    pub fn new(name: &str, base: Option<Rc<Class>>, own: bool) -> Rc<Class> { Self::born(name, base, own, ("".into(), 0)) }
    pub fn born(name: &str, base: Option<Rc<Class>>, own: bool, at: (Rc<str>, u32)) -> Rc<Class> {
        Rc::new(Class { at, name: name.into(), deep: Cell::new(base.as_ref().map_or(0, |b| b.deep.get() + 1)), base: RefCell::new(base), of: RefCell::default(), own })
    }
    pub fn find(&self, name: &str) -> Option<Value> {
        if let Some(v) = self.of.borrow().get(name) { return Some(v.clone()) }
        let mut c = self.base.borrow().clone();
        while let Some(x) = c { if let Some(v) = x.of.borrow().get(name) { return Some(v.clone()) } c = x.base.borrow().clone(); }
        None
    }
    /// Класс и все его предки, начиная с него самого.
    pub fn line(self: &Rc<Class>) -> Vec<Rc<Class>> { let mut up = vec![self.clone()]; loop { let b = up[up.len() - 1].base.borrow().clone(); match b { Some(b) => up.push(b), None => return up } } }
    pub fn is(self: &Rc<Class>, other: &Rc<Class>) -> bool {
        let mut c = Some(self.clone());
        while let Some(x) = c { if Rc::ptr_eq(&x, other) { return true } c = x.base.borrow().clone(); }
        false
    }
}

impl From<&str> for Value { fn from(s: &str) -> Value { Value::Str(s.into()) } }
impl From<String> for Value { fn from(s: String) -> Value { Value::Str(s.into()) } }
impl From<f64> for Value { fn from(n: f64) -> Value { Value::Float(n) } }
impl From<i64> for Value { fn from(n: i64) -> Value { Value::Int(n) } }
impl From<usize> for Value { fn from(n: usize) -> Value { Value::Int(n as i64) } }
impl From<bool> for Value { fn from(b: bool) -> Value { Value::Bool(b) } }
impl From<Vec<Value>> for Value { fn from(l: Vec<Value>) -> Value { Value::List(Rc::new(List(RefCell::new(l)))) } }
impl From<[f64; 3]> for Value { fn from(v: [f64; 3]) -> Value { Value::Vec(Rc::new(v)) } }
impl From<Map> for Value { fn from(m: Map) -> Value { Value::Dict(Rc::new(Dict { map: RefCell::new(m), record: false })) } }

impl Value {
    pub fn tuple(items: Vec<Value>) -> Value {
        let deep = items.iter().map(|v| if let Value::Tuple(t) = v { t.deep + 1 } else { 0 }).max().unwrap_or(0);
        Value::Tuple(Rc::new(Tuple { items, deep }))
    }
    pub fn is_none(&self) -> bool { matches!(self, Value::None) }
    pub fn str(&self) -> Option<&str> { if let Value::Str(s) = self { Some(s) } else { None } }
    /// Число; у True и False это 1 и 0, как в Python.
    pub fn num(&self) -> Option<f64> { match self { Value::Int(n) => Some(*n as f64), Value::Float(n) => Some(*n), Value::Bool(b) => Some(*b as i64 as f64), _ => None } }
    pub fn int(&self) -> Option<i64> { match self { Value::Int(n) => Some(*n), Value::Bool(b) => Some(*b as i64), _ => None } }
    pub fn kind(&self) -> &str {
        match self {
            Value::None => "NoneType", Value::Bool(_) => "bool", Value::Int(_) => "int", Value::Float(_) => "float", Value::Str(_) => "str", Value::Vec(_) => "vec", Value::List(_) => "list", Value::Tuple(_) => "tuple",
            Value::Dict(_) => "dict", Value::Set(_) => "set", Value::Range(_) => "range", Value::Iter(_) => "iterator", Value::Module(_) => "module", Value::Class(_) => "type", Value::Instance(i) => &i.class.name, Value::Handle(_) => "entity", _ => "function",
        }
    }
    /// Один и тот же объект, а не просто равный.
    pub fn is(&self, o: &Value) -> bool {
        match (self, o) {
            (Value::List(a), Value::List(b)) => Rc::ptr_eq(a, b), (Value::Dict(a), Value::Dict(b)) => Rc::ptr_eq(a, b), (Value::Set(a), Value::Set(b)) => Rc::ptr_eq(a, b), (Value::Tuple(a), Value::Tuple(b)) => Rc::ptr_eq(a, b),
            (Value::Range(a), Value::Range(b)) => Rc::ptr_eq(a, b), (Value::Iter(a), Value::Iter(b)) => Rc::ptr_eq(a, b), (Value::Module(a), Value::Module(b)) => Rc::ptr_eq(a, b), (Value::Class(a), Value::Class(b)) => Rc::ptr_eq(a, b),
            (Value::Instance(a), Value::Instance(b)) => Rc::ptr_eq(a, b), (Value::Func(a), Value::Func(b)) => Rc::ptr_eq(a, b), (Value::Native(a), Value::Native(b)) => std::ptr::eq(*a, *b), (Value::Host(a), Value::Host(b)) => Rc::ptr_eq(a, b), (Value::Bound(a), Value::Bound(b)) => Rc::ptr_eq(a, b),
            (Value::None, Value::None) => true, (Value::Bool(a), Value::Bool(b)) => a == b, (Value::Int(a), Value::Int(b)) => a == b, (Value::Float(a), Value::Float(b)) => a == b, (Value::Str(a), Value::Str(b)) => a == b, (Value::Vec(a), Value::Vec(b)) => a == b, (Value::Handle(a), Value::Handle(b)) => a == b,
            _ => false,
        }
    }
    /// Целое, если дробь на самом деле целая: 1 и 1.0 это один ключ.
    fn whole(&self) -> Option<i64> { match self { Value::Float(n) => (n.fract() == 0.0 && n.abs() < 9.2e18).then_some(*n as i64), v => v.int() } }
}

/// Равенство ключей словаря. Списки сравнивает Vm::same: там каждый шаг на счету.
impl PartialEq for Value {
    fn eq(&self, o: &Value) -> bool {
        match (self, o) {
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Int(_) | Value::Float(_) | Value::Bool(_), Value::Int(_) | Value::Float(_) | Value::Bool(_)) => matches!((self.whole(), o.whole()), (Some(a), Some(b)) if a == b),
            (Value::Tuple(a), Value::Tuple(b)) => Rc::ptr_eq(a, b) || a.items == b.items,
            _ => self.is(o),
        }
    }
}
impl Eq for Value {}
impl Hash for Value {
    fn hash<H: Hasher>(&self, h: &mut H) {
        match self {
            Value::Int(_) | Value::Float(_) | Value::Bool(_) => match self.whole() { Some(n) => n.hash(h), None => self.num().unwrap_or(0.0).to_bits().hash(h) },
            Value::Str(s) => s.hash(h),
            Value::Vec(v) => for x in v.iter() { (if *x == 0.0 { 0.0 } else { *x }).to_bits().hash(h) },
            Value::Tuple(t) => t.items.hash(h),
            Value::Handle(n) => n.hash(h),
            Value::Instance(i) => (Rc::as_ptr(i) as usize).hash(h),
            Value::Class(i) => (Rc::as_ptr(i) as usize).hash(h),
            Value::Func(i) => (Rc::as_ptr(i) as usize).hash(h),
            Value::Native(n) => n.name.hash(h),
            _ => 0u8.hash(h),
        }
    }
}

pub fn range_len(r: &[i64; 3]) -> usize {
    let (a, b, s) = (r[0] as i128, r[1] as i128, r[2] as i128);
    (if s > 0 { (b - a + s - 1) / s } else { (a - b - s - 1) / -s }).clamp(0, i64::MAX as i128) as usize
}

impl Deref for List { type Target = RefCell<Vec<Value>>; fn deref(&self) -> &Self::Target { &self.0 } }
impl Deref for Set { type Target = RefCell<IndexSet<Value>>; fn deref(&self) -> &Self::Target { &self.0 } }

// --- Освобождение ---
// «l = [l]» миллион раз: обычный Drop ушёл бы в рекурсию и уронил программу. Глубже полусотни содержимое ждёт в очереди.
thread_local! { static DEEP: Cell<u32> = const { Cell::new(0) }; static LATER: RefCell<Vec<Value>> = const { RefCell::new(vec![]) }; }
fn toss(all: impl Iterator<Item = Value>) {
    let d = DEEP.try_with(Cell::get).unwrap_or(0);
    if d >= 50 { let _ = LATER.try_with(|l| l.borrow_mut().extend(all.filter(|v| !matches!(v, Value::None | Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Str(_) | Value::Vec(_) | Value::Handle(_))))); return }
    let _ = DEEP.try_with(|x| x.set(d + 1));
    all.for_each(drop);
    if d == 0 { while let Some(v) = LATER.try_with(|l| l.borrow_mut().pop()).ok().flatten() { drop(v) } }
    let _ = DEEP.try_with(|x| x.set(d));
}
impl Drop for List { fn drop(&mut self) { toss(std::mem::take(self.0.get_mut()).into_iter()) } }
impl Drop for Set { fn drop(&mut self) { toss(std::mem::take(self.0.get_mut()).into_iter()) } }
impl Drop for Dict { fn drop(&mut self) { toss(std::mem::take(self.map.get_mut()).into_iter().flat_map(|(k, v)| [k, v])) } }
impl Drop for Instance { fn drop(&mut self) { toss(std::mem::take(self.has.get_mut()).into_values()) } }
impl Drop for Closure { fn drop(&mut self) { toss(std::mem::take(&mut self.defaults).into_iter()) } }
impl Drop for Slot { fn drop(&mut self) { toss(self.0.get_mut().take().into_iter()) } }
impl std::fmt::Debug for Fail { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "{self}") } }
