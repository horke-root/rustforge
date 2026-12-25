//! Разбор исходника. Любой вход даёт либо дерево, либо ошибку со строкой: глубина и размер ограничены.
use crate::lexer::{self, Bad, T, Token};
use crate::value::{Module, Slot, Value};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

const DEEP: u32 = 60;
const TALL: u16 = 150;
const SLOTS: usize = 400;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum At { Unset, Local(u16), Up(u16), Global }
/// Имя в коде. Чьё оно, решается после разбора всего файла: в Python имя местное, если ему где-то в функции дали значение.
pub struct Name { pub name: RefCell<Rc<str>>, pub at: Cell<At>, pub global: OnceCell<Rc<Slot>>, pub line: u32 }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op { Add, Sub, Mul, Div, Floor, Mod, Pow, And, Or, Xor, Left, Right }
impl Op {
    pub fn of(s: &str) -> Op { match s { "+" => Op::Add, "-" => Op::Sub, "*" => Op::Mul, "/" => Op::Div, "//" => Op::Floor, "%" => Op::Mod, "**" => Op::Pow, "&" => Op::And, "|" => Op::Or, "^" => Op::Xor, "<<" => Op::Left, _ => Op::Right } }
    pub fn sign(self) -> &'static str { match self { Op::Add => "+", Op::Sub => "-", Op::Mul => "*", Op::Div => "/", Op::Floor => "//", Op::Mod => "%", Op::Pow => "**", Op::And => "&", Op::Or => "|", Op::Xor => "^", Op::Left => "<<", Op::Right => ">>" } }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cmp { Same, Other, Is, IsNot, In, NotIn, Less, More, LessSame, MoreSame }

pub struct Node { pub line: u32, tall: u16, pub kind: Kind }
type B = Box<Node>;
pub type Body = Vec<Node>;
pub struct Each { pub kind: char, pub a: Node, pub b: Option<Node>, pub parts: Vec<(Option<Node>, Node)> }
pub struct For { pub target: Node, pub source: Node, pub body: Body, pub other: Body }
pub struct Try { pub body: Body, pub on: Vec<(Option<Node>, Option<Node>, Body)>, pub other: Body, pub last: Body }
pub enum Kind {
    Const(Value), Name(Rc<Name>), Attr(B, Rc<str>), Index(Box<(Node, Node)>), Slice(Box<(Node, [Option<Node>; 3])>), Star(B),
    Call(B, Vec<Node>, Vec<(Rc<str>, Node)>), Super(B), Unary(char, B), Logic(bool, Box<(Node, Node)>), Binary(Op, Box<(Node, Node)>), Compare(B, Vec<(Cmp, Node)>),
    Choose(Box<[Node; 3]>), Keep(Box<(Node, Node)>), List(char, Vec<Node>), Dict(Vec<(Node, Node)>), Each(Box<Each>), Hole(B, bool, Vec<Node>), Text(Vec<Node>),
    Func(Rc<Code>), Class(Rc<str>, Option<B>, Vec<(Rc<str>, Node)>), Import(Rc<str>, Option<Rc<str>>),
    Drop(B), Pass, Break, Continue, Block(Body), Return(Option<B>), Set(Vec<Node>, B), Step(Box<(Node, Node)>, Op), Del(Vec<Node>),
    If(Vec<(Option<Node>, Body)>), While(B, Body, Body), For(Box<For>), Raise(Option<B>), Assert(B, Option<B>), Try(Box<Try>),
}

/// Функция. must: сколько значений обязательны. rest: место «*args».
pub struct Code {
    pub name: Rc<str>,
    pub file: Rc<str>,
    pub args: Vec<Rc<str>>,
    pub must: usize,
    pub rest: Option<usize>,
    pub defaults: Vec<Node>,
    pub body: Body,
    /// Имена местных переменных по их местам: для кадра и отладчика.
    pub names: RefCell<Vec<Rc<str>>>,
    /// Места, которые держат вложенные функции.
    pub shared: RefCell<Vec<u16>>,
    pub ups: RefCell<Vec<Rc<Name>>>,
}

#[derive(Default)]
struct Scope {
    outer: Option<Rc<Scope>>,
    inner: RefCell<Vec<Rc<Scope>>>,
    own: RefCell<Vec<Rc<str>>>,
    global: RefCell<HashSet<Rc<str>>>,
    outside: RefCell<HashSet<Rc<str>>>,
    uses: RefCell<Vec<Rc<Name>>>,
    alias: RefCell<HashMap<Rc<str>, Rc<str>>>,
    ups: RefCell<Vec<(Rc<str>, Rc<Name>)>>,
    shared: RefCell<Vec<u16>>,
    made: RefCell<Option<Rc<Code>>>,
}

struct Parser { t: Vec<Token>, p: usize, deep: u32, loops: u32, hidden: u32, f: Rc<Scope>, file: Rc<str>, module: Rc<Module> }
type P<X = Node> = Result<X, Bad>;

pub fn parse(source: &str, file: &str, module: Rc<Module>) -> P<Rc<Code>> {
    let f = Rc::new(Scope::default());
    let mut p = Parser { t: lexer::read(source, 1, false)?, p: 0, deep: 0, loops: 0, hidden: 0, f: f.clone(), file: file.into(), module };
    let mut body = vec![];
    while p.now().kind != T::End { p.statement(&mut body)? }
    p.settle(&f)?;
    Ok(Rc::new(Code { name: "программа".into(), file: file.into(), args: vec![], must: 0, rest: None, defaults: vec![], body, names: RefCell::default(), shared: RefCell::default(), ups: RefCell::default() }))
}

fn place(own: &[Rc<str>], name: &str) -> Option<u16> { own.iter().position(|x| &**x == name).map(|i| i as u16) }

impl Parser {
    fn now(&self) -> &Token { &self.t[self.p] }
    fn bad<X>(&self, why: impl Into<String>) -> P<X> { Err((why.into(), self.now().line)) }
    fn odd<X>(&self) -> P<X> { self.bad(format!("непонятно «{}»", self.now().s)) }
    fn is(&self, s: &str) -> bool { matches!(self.now().kind, T::Sign | T::Word) && self.now().s == s }
    fn any(&self, s: &[&str]) -> bool { s.iter().any(|x| self.is(x)) }
    fn sign_after(&self, s: &[&str]) -> bool { self.t.get(self.p + 1).is_some_and(|t| t.kind == T::Sign && s.contains(&t.s.as_str())) }
    fn take(&mut self, s: &str) -> bool { let y = self.is(s); if y { self.p += 1 } y }
    fn need(&mut self, s: &str) -> P<()> { if self.take(s) { Ok(()) } else { self.bad(format!("нужно «{s}», а стоит «{}»", self.now().s)) } }
    fn next(&mut self) -> Token { let t = self.t[self.p].clone(); self.p += 1; t }
    fn name(&mut self) -> P<Rc<str>> { if self.now().kind != T::Name { return self.bad(format!("нужно имя, а стоит «{}»", self.now().s)) } Ok(self.next().s.as_str().into()) }
    fn down(&mut self) -> P<()> { self.deep += 1; if self.deep > DEEP { self.bad("слишком глубокая вложенность") } else { Ok(()) } }

    /// Высота дерева ограничена и там, где разбор идёт циклом: «1+1+1+…» тоже растёт вглубь.
    fn raise(line: u32, tall: u16) -> P<()> { if tall > TALL { Err(("слишком длинное выражение, разбей его на части".into(), line)) } else { Ok(()) } }
    fn leaf(line: u32, kind: Kind) -> Node { Node { line, tall: 0, kind } }
    fn over(line: u32, tall: u16, kind: Kind) -> P { Self::raise(line, tall + 1)?; Ok(Node { line, tall: tall + 1, kind }) }
    fn many_tall(l: &[Node]) -> u16 { l.iter().map(|n| n.tall).max().unwrap_or(0) }

    // --- Имена ---

    fn use_name(&mut self, name: Rc<str>, line: u32) -> Node {
        let n = Rc::new(Name { name: RefCell::new(name), at: Cell::new(At::Unset), global: OnceCell::new(), line });
        self.f.uses.borrow_mut().push(n.clone());
        Self::leaf(line, Kind::Name(n))
    }
    /// Имени дают значение: оно станет местным, если его не объявили global или nonlocal.
    fn mark(&self, n: &Node) -> P<()> {
        match &n.kind {
            Kind::Name(x) => if self.f.outer.is_some() { self.own(&self.f, &x.name.borrow())? },
            Kind::List(k, l) if *k != 's' => for x in l { self.mark(x)? },
            Kind::Star(a) => self.mark(a)?,
            Kind::Attr(..) | Kind::Index(..) => {}
            _ => return Err(("сюда нельзя записать значение".into(), n.line)),
        }
        Ok(())
    }
    fn own(&self, f: &Scope, name: &Rc<str>) -> P<()> {
        if f.global.borrow().contains(name) || f.outside.borrow().contains(name) || f.own.borrow().contains(name) { return Ok(()) }
        f.own.borrow_mut().push(name.clone());
        if f.own.borrow().len() > SLOTS { self.bad(format!("больше {SLOTS} местных переменных")) } else { Ok(()) }
    }
    fn settle(&self, f: &Rc<Scope>) -> P<()> {
        for n in f.uses.borrow().iter() { self.find(f, n)? }
        for i in f.inner.borrow().iter() { self.settle(i)? }
        if let Some(m) = &*f.made.borrow() {
            *m.names.borrow_mut() = f.own.borrow().clone();
            *m.shared.borrow_mut() = f.shared.borrow().clone();
            *m.ups.borrow_mut() = f.ups.borrow().iter().map(|u| u.1.clone()).collect();
        }
        Ok(())
    }
    fn global(&self, n: &Name) {
        n.at.set(At::Global);
        let slot = self.module.of.borrow_mut().entry(n.name.borrow().clone()).or_default().clone();
        let _ = n.global.set(slot);
    }
    fn find(&self, f: &Rc<Scope>, n: &Name) -> P<()> {
        let name = n.name.borrow().clone();
        if let Some(i) = place(&f.own.borrow(), &name) { n.at.set(At::Local(i)); return Ok(()) }
        let Some(outer) = f.outer.as_ref().filter(|_| !f.global.borrow().contains(&name)) else { self.global(n); return Ok(()) };
        let had = f.ups.borrow().iter().position(|u| u.0 == name);
        if let Some(i) = had { n.at.set(At::Up(i as u16)); return Ok(()) }
        // Ищем владельца выше. Нет его: имя общее для всего файла.
        let (mut want, mut from, mut o) = (name.clone(), f.clone(), outer.clone());
        loop {
            if let Some(x) = from.alias.borrow().get(&want).cloned() { want = x }
            if o.outer.is_none() || o.global.borrow().contains(&want) {
                if f.outside.borrow().contains(&name) { return Err((format!("nonlocal: выше нет переменной «{name}»"), n.line)) }
                *n.name.borrow_mut() = want;
                self.global(n);
                return Ok(());
            }
            if o.own.borrow().contains(&want) { break }
            let up = o.outer.clone().unwrap();
            from = std::mem::replace(&mut o, up);
        }
        // Ячейка передаётся через каждую функцию по пути.
        let link = f.alias.borrow().get(&name).cloned().unwrap_or(name.clone());
        let link = Rc::new(Name { name: RefCell::new(link), at: Cell::new(At::Unset), global: OnceCell::new(), line: n.line });
        self.find(outer, &link)?;
        if let At::Local(i) = link.at.get() { let mut s = outer.shared.borrow_mut(); if !s.contains(&i) { s.push(i) } }
        f.ups.borrow_mut().push((name, link));
        n.at.set(At::Up(f.ups.borrow().len() as u16 - 1));
        Ok(())
    }

    // --- Команды ---

    fn block(&mut self) -> P<Body> {
        self.need(":")?;
        let mut list = vec![];
        if self.now().kind != T::Line { self.simple(&mut list)?; return Ok(list) }
        self.enter()?;
        while self.now().kind != T::Out { self.statement(&mut list)? }
        self.p += 1;
        self.deep -= 1;
        Ok(list)
    }
    fn enter(&mut self) -> P<()> {
        self.p += 1;
        if self.now().kind != T::In { return self.bad("после «:» нужен блок с отступом") }
        self.p += 1;
        self.down()
    }
    fn body(&mut self) -> P<Body> { self.loops += 1; let b = self.block(); self.loops = self.loops.saturating_sub(1); b }
    fn other(&mut self) -> P<Body> { if self.take("else") { self.block() } else { Ok(vec![]) } }

    fn statement(&mut self, to: &mut Body) -> P<()> {
        let line = self.now().line;
        if self.now().kind == T::In { return self.bad("лишний отступ") }
        if self.is("@") { return self.bad("декораторов здесь нет") }
        if self.now().kind == T::Word {
            match self.now().s.as_str() {
                "if" => {
                    let mut parts = vec![];
                    loop { self.p += 1; let test = self.expr()?; parts.push((Some(test), self.block()?)); if !self.is("elif") { break } }
                    if self.take("else") { parts.push((None, self.block()?)) }
                    to.push(Self::leaf(line, Kind::If(parts)));
                    return Ok(());
                }
                "while" => { self.p += 1; let test = self.expr()?; let body = self.body()?; let other = self.other()?; to.push(Self::leaf(line, Kind::While(test.into(), body, other))); return Ok(()) }
                "for" => {
                    self.p += 1;
                    let target = self.targets()?;
                    self.mark(&target)?;
                    self.need("in")?;
                    let source = self.many(false)?;
                    let body = self.body()?;
                    let other = self.other()?;
                    to.push(Self::leaf(line, Kind::For(For { target, source, body, other }.into())));
                    return Ok(());
                }
                "def" => {
                    self.p += 1;
                    let id = self.name()?;
                    let n = self.use_name(id.clone(), line);
                    self.mark(&n)?;
                    let f = self.function(id, line, false)?;
                    to.push(Self::leaf(line, Kind::Set(vec![n], f.into())));
                    return Ok(());
                }
                "class" => return self.class(to, line),
                "try" => return self.try_(to, line),
                x @ ("with" | "async" | "await" | "yield") => { let s = format!("«{x}» в этом языке нет"); return self.bad(s) }
                _ => {}
            }
        }
        self.simple(to)
    }

    /// Команды одной строки через «;».
    fn simple(&mut self, to: &mut Body) -> P<()> {
        loop {
            to.push(self.small()?);
            if self.take(";") { if self.now().kind == T::Line { self.p += 1; return Ok(()) } continue }
            if self.now().kind != T::Line { return self.odd() }
            self.p += 1;
            return Ok(());
        }
    }

    fn small(&mut self) -> P {
        let line = self.now().line;
        let end = |p: &Parser| p.now().kind == T::Line || p.is(";");
        if self.now().kind == T::Word {
            match self.now().s.as_str() {
                "pass" => { self.p += 1; return Ok(Self::leaf(line, Kind::Pass)) }
                x @ ("break" | "continue") => {
                    let stop = x == "break";
                    if self.loops == 0 { let s = format!("{x} вне цикла"); return self.bad(s) }
                    self.p += 1;
                    return Ok(Self::leaf(line, if stop { Kind::Break } else { Kind::Continue }));
                }
                "return" => { if self.f.outer.is_none() { return self.bad("return вне функции") } self.p += 1; let v = if end(self) { None } else { Some(self.many(false)?.into()) }; return Ok(Self::leaf(line, Kind::Return(v))) }
                "raise" => { self.p += 1; let v = if end(self) { None } else { Some(self.expr()?.into()) }; if self.take("from") { self.expr()?; } return Ok(Self::leaf(line, Kind::Raise(v))) }
                "assert" => { self.p += 1; let a = self.expr()?; let why = if self.take(",") { Some(self.expr()?.into()) } else { None }; return Ok(Self::leaf(line, Kind::Assert(a.into(), why))) }
                "del" => {
                    self.p += 1;
                    let t = self.targets()?;
                    self.mark(&t)?;
                    let list = match t.kind { Kind::List(_, l) => l, _ => vec![t] };
                    if list.iter().any(|x| !matches!(x.kind, Kind::Name(_) | Kind::Index(_) | Kind::Attr(..))) { return self.bad("это нельзя удалить") }
                    return Ok(Self::leaf(line, Kind::Del(list)));
                }
                x @ ("global" | "nonlocal") => {
                    let all = x == "global";
                    self.p += 1;
                    if self.f.outer.is_none() && !all { return self.bad("nonlocal вне функции") }
                    loop {
                        let n = self.name()?;
                        if self.f.outer.is_some() {
                            if self.f.own.borrow().contains(&n) { return self.bad(format!("имя «{n}» уже использовано выше")) }
                            if all { self.f.global.borrow_mut().insert(n); } else { self.f.outside.borrow_mut().insert(n.clone()); self.use_name(n, line); }
                        }
                        if !self.take(",") { return Ok(Self::leaf(line, Kind::Pass)) }
                    }
                }
                "import" => {
                    self.p += 1;
                    let mut list = vec![];
                    loop {
                        let m = self.name()?;
                        if self.is(".") { return self.bad("вложенных модулей нет") }
                        let n = if self.take("as") { self.name()? } else { m.clone() };
                        list.push(self.import(n, m, None, line)?);
                        if !self.take(",") { return Ok(Self::leaf(line, Kind::Block(list))) }
                    }
                }
                "from" => {
                    self.p += 1;
                    let m = self.name()?;
                    self.need("import")?;
                    if self.is("*") { return self.bad("перечисли имена вместо звёздочки") }
                    let round = self.take("(");
                    let mut list = vec![];
                    loop {
                        if self.is(")") { break }
                        let x = self.name()?;
                        let n = if self.take("as") { self.name()? } else { x.clone() };
                        list.push(self.import(n, m.clone(), Some(x), line)?);
                        if !self.take(",") { break }
                    }
                    if round { self.need(")")? }
                    return Ok(Self::leaf(line, Kind::Block(list)));
                }
                _ => {}
            }
        }
        let first = self.many(true)?;
        if self.now().kind == T::Sign && self.now().s.len() > 1 && self.now().s.ends_with('=') && !self.any(&["==", "!=", "<=", ">=", ":="]) {
            if !matches!(first.kind, Kind::Name(_) | Kind::Index(_) | Kind::Attr(..)) { return self.bad("сюда нельзя записать значение") }
            self.mark(&first)?;
            let op = Op::of(self.next().s.trim_end_matches('='));
            let v = self.many(false)?;
            return Ok(Self::leaf(line, Kind::Step((first, v).into(), op)));
        }
        // Подсказка типа ничего не делает: «x: int = 5».
        if self.take(":") { self.expr()?; self.mark(&first)?; if !self.is("=") { return Ok(Self::leaf(line, Kind::Pass)) } }
        if !self.is("=") { return Ok(Self::leaf(line, Kind::Drop(first.into()))) }
        let mut targets = vec![first];
        while self.take("=") { targets.push(self.many(true)?) }
        let v = targets.pop().unwrap();
        for t in &targets { self.mark(t)? }
        if matches!(v.kind, Kind::Star(_)) { return self.bad("звёздочка здесь не нужна") }
        Ok(Self::leaf(line, Kind::Set(targets, v.into())))
    }
    fn import(&mut self, to: Rc<str>, m: Rc<str>, x: Option<Rc<str>>, line: u32) -> P {
        let n = self.use_name(to, line);
        self.mark(&n)?;
        Ok(Self::leaf(line, Kind::Set(vec![n], Self::leaf(line, Kind::Import(m, x)).into())))
    }

    fn try_(&mut self, to: &mut Body, line: u32) -> P<()> {
        self.p += 1;
        let mut n = Try { body: self.block()?, on: vec![], other: vec![], last: vec![] };
        while self.take("except") {
            let (mut what, mut name) = (None, None);
            if !self.is(":") { what = Some(self.expr()?); if self.take("as") { let x = self.name()?; let x = self.use_name(x, line); self.mark(&x)?; name = Some(x) } }
            n.on.push((what, name, self.block()?));
        }
        n.other = self.other()?;
        if self.take("finally") { n.last = self.block()? } else if n.on.is_empty() { return self.bad("после try нужен except или finally") }
        to.push(Self::leaf(line, Kind::Try(n.into())));
        Ok(())
    }

    fn class(&mut self, to: &mut Body, line: u32) -> P<()> {
        self.p += 1;
        let id = self.name()?;
        let name = self.use_name(id.clone(), line);
        self.mark(&name)?;
        let mut parent = None;
        if self.take("(") && !self.take(")") { parent = Some(self.expr()?.into()); if self.is(",") { return self.bad("родитель может быть только один") } self.need(")")? }
        let (mut body, mut made) = (vec![], vec![]);
        self.need(":")?;
        if self.now().kind != T::Line { self.simple(&mut body)? } else {
            self.enter()?;
            while self.now().kind != T::Out {
                let at = self.now().line;
                if self.take("def") { let f = self.name()?; let v = self.function(format!("{id}.{f}").into(), at, false)?; made.push((f, v)) }
                else if self.now().kind == T::Name && self.sign_after(&["=", ":"]) {
                    let f = self.name()?;
                    if self.take(":") { self.expr()?; }
                    if self.take("=") { made.push((f, self.many(false)?)) }
                    if self.now().kind != T::Line { return self.odd() }
                    self.p += 1;
                }
                else if self.now().kind == T::Text || self.is("pass") { self.simple(&mut body)? }
                else { return self.bad("в классе могут быть только функции и значения") }
            }
            self.p += 1;
            self.deep -= 1;
        }
        if body.iter().any(|b| !matches!(&b.kind, Kind::Pass) && !matches!(&b.kind, Kind::Drop(x) if matches!(x.kind, Kind::Const(_)))) { return self.bad("в классе могут быть только функции и значения") }
        to.push(Self::leaf(line, Kind::Set(vec![name], Self::leaf(line, Kind::Class(id, parent, made)).into())));
        Ok(())
    }

    fn function(&mut self, name: Rc<str>, line: u32, lambda: bool) -> P {
        self.down()?;
        let end = if lambda { ":" } else { ")" };
        if !lambda { self.need("(")? }
        let (mut args, mut defaults, mut rest, mut must): (Vec<Rc<str>>, Vec<Node>, Option<usize>, usize) = (vec![], vec![], None, 0);
        while !self.is(end) {
            if self.is("**") { return self.bad("«**» в этом языке нет, передай словарь") }
            if self.take("/") {}
            else if self.take("*") { if rest.is_some() { return self.bad("вторая звёздочка") } if !self.is(",") { rest = Some(args.len()); args.push(self.name()?); if self.take(":") { self.expr()?; } } }
            else {
                args.push(self.name()?);
                if !lambda && self.take(":") { self.expr()?; }
                // Значения по умолчанию считаются снаружи, один раз, как в Python.
                if self.take("=") { defaults.push(self.expr()?) }
                else if rest.is_some() { return self.bad(format!("у «{}» после звёздочки нужно значение по умолчанию", args[args.len() - 1])) }
                else if !defaults.is_empty() { return self.bad(format!("у «{}» тоже нужно значение по умолчанию", args[args.len() - 1])) }
                else { must += 1 }
            }
            if !self.take(",") { break }
        }
        self.need(end)?;
        if args.iter().enumerate().any(|(i, a)| args[..i].contains(a)) { return self.bad("имя повторяется") }
        if !lambda && self.take("->") { self.expr()?; }
        let f = Rc::new(Scope { outer: Some(self.f.clone()), ..Scope::default() });
        self.f.inner.borrow_mut().push(f.clone());
        let (outer, loops) = (std::mem::replace(&mut self.f, f.clone()), std::mem::take(&mut self.loops));
        for a in &args { self.own(&f, a)? }
        let body = if lambda { let at = self.now().line; let v = self.expr()?; vec![Self::leaf(at, Kind::Return(Some(v.into())))] } else { self.block()? };
        let tall = Self::many_tall(&defaults);
        let made = Rc::new(Code { name, file: self.file.clone(), args, must, rest, defaults, body, names: RefCell::default(), shared: RefCell::default(), ups: RefCell::default() });
        *f.made.borrow_mut() = Some(made.clone());
        (self.f, self.loops) = (outer, loops);
        self.deep -= 1;
        Self::over(line, tall, Kind::Func(made))
    }

    // --- Выражения ---

    /// Одно значение или кортеж без скобок: «a, b».
    fn many(&mut self, star: bool) -> P {
        let line = self.now().line;
        let one = |p: &mut Parser| -> P { let at = p.now().line; if star && p.take("*") { let x = p.expr()?; Self::over(at, x.tall, Kind::Star(x.into())) } else { p.expr() } };
        let a = one(self)?;
        if !self.is(",") { return Ok(a) }
        let mut l = vec![a];
        while self.take(",") && self.now().kind != T::Line && !self.any(&["=", ")", "]", "}", ":", ";"]) && self.now().kind != T::End { l.push(one(self)?) }
        Self::over(line, Self::many_tall(&l), Kind::List('t', l))
    }
    /// Куда писать в for и del: «in» здесь не сравнение.
    fn targets(&mut self) -> P {
        let line = self.now().line;
        let one = |p: &mut Parser| -> P { let at = p.now().line; if p.take("*") { let x = p.suffixed()?; Self::over(at, x.tall, Kind::Star(x.into())) } else { p.suffixed() } };
        let a = one(self)?;
        if !self.is(",") { return Ok(a) }
        let mut l = vec![a];
        while self.take(",") && !self.is("in") && self.now().kind != T::Line { l.push(one(self)?) }
        Self::over(line, Self::many_tall(&l), Kind::List('t', l))
    }

    fn expr(&mut self) -> P {
        self.down()?;
        let line = self.now().line;
        let mut a;
        if self.take("lambda") { a = self.function("lambda".into(), line, true)? } else {
            a = self.binary(0)?;
            if self.take("if") {
                let test = self.binary(0)?;
                self.need("else")?;
                let no = self.expr()?;
                let tall = a.tall.max(test.tall).max(no.tall);
                a = Self::over(line, tall, Kind::Choose([test, a, no].into()))?;
            } else if self.is(":=") && matches!(a.kind, Kind::Name(_)) { self.p += 1; self.mark(&a)?; let v = self.expr()?; a = Self::over(line, v.tall, Kind::Keep((a, v).into()))? }
        }
        self.deep -= 1;
        Ok(a)
    }

    fn power(&self) -> u8 {
        if !matches!(self.now().kind, T::Sign | T::Word) { return 0 }
        match self.now().s.as_str() { "or" => 1, "and" => 2, "in" | "not" | "is" | "<" | ">" | "<=" | ">=" | "==" | "!=" => 4, "|" => 5, "^" => 6, "&" => 7, "<<" | ">>" => 8, "+" | "-" => 9, "*" | "/" | "//" | "%" => 10, "**" => 12, _ => 0 }
    }

    fn binary(&mut self, least: u8) -> P {
        self.down()?;
        let mut line = self.now().line;
        let mut a;
        if self.is("not") && least <= 3 { self.p += 1; let x = self.binary(3)?; a = Self::over(line, x.tall, Kind::Unary('n', x.into()))? }
        else if self.any(&["-", "+", "~"]) {
            let op = self.next().s.chars().next().unwrap();
            let x = self.binary(11)?;
            a = match (&x.kind, op) {
                (Kind::Const(Value::Int(n)), '-') if *n != i64::MIN => Self::leaf(line, Kind::Const(Value::Int(-n))),
                (Kind::Const(Value::Float(n)), '-') => Self::leaf(line, Kind::Const(Value::Float(-n))),
                _ => Self::over(line, x.tall, Kind::Unary(op, x.into()))?,
            };
        } else { a = self.suffixed()? }
        loop {
            let p = self.power();
            if p == 0 || p <= least { break }
            line = self.now().line;
            if p == 4 {
                let mut chain = vec![];
                while self.power() == 4 {
                    let op = match self.next().s.as_str() { "==" => Cmp::Same, "!=" => Cmp::Other, "<" => Cmp::Less, ">" => Cmp::More, "<=" => Cmp::LessSame, ">=" => Cmp::MoreSame, "in" => Cmp::In, "is" => if self.take("not") { Cmp::IsNot } else { Cmp::Is }, _ => { self.need("in")?; Cmp::NotIn } };
                    chain.push((op, self.binary(4)?));
                }
                let tall = chain.iter().map(|c| c.1.tall).max().unwrap_or(0).max(a.tall);
                a = Self::over(line, tall, Kind::Compare(a.into(), chain))?;
                continue;
            }
            let sign = self.next().s;
            let b = self.binary(if sign == "**" { 10 } else { p })?;
            let tall = a.tall.max(b.tall);
            let pair = Box::new((a, b));
            a = Self::over(line, tall, match sign.as_str() { "and" => Kind::Logic(true, pair), "or" => Kind::Logic(false, pair), s => Kind::Binary(Op::of(s), pair) })?;
        }
        self.deep -= 1;
        Ok(a)
    }

    fn suffixed(&mut self) -> P {
        let mut a = self.atom()?;
        loop {
            let line = self.now().line;
            if self.take(".") { let n = self.name()?; a = Self::over(line, a.tall, Kind::Attr(a.into(), n))? }
            else if self.take("(") { a = self.call(a, line)? }
            else if self.take("[") {
                let x = if self.is(":") { None } else { Some(self.many(false)?) };
                if self.take(":") {
                    let to = if self.any(&[":", "]"]) { None } else { Some(self.expr()?) };
                    let step = if self.take(":") && !self.is("]") { Some(self.expr()?) } else { None };
                    let tall = [&x, &to, &step].iter().filter_map(|n| n.as_ref().map(|n| n.tall)).max().unwrap_or(0).max(a.tall);
                    a = Self::over(line, tall, Kind::Slice((a, [x, to, step]).into()))?;
                } else { let x = x.unwrap(); let tall = a.tall.max(x.tall); a = Self::over(line, tall, Kind::Index((a, x).into()))? }
                self.need("]")?;
            } else { return Ok(a) }
        }
    }

    fn call(&mut self, of: Node, line: u32) -> P {
        let (mut list, mut named): (Vec<Node>, Vec<(Rc<str>, Node)>) = (vec![], vec![]);
        while !self.is(")") {
            if self.is("**") { return self.bad("«**» в этом языке нет") }
            if self.now().kind == T::Name && self.sign_after(&["="]) {
                let n = self.name()?;
                self.p += 1;
                if named.iter().any(|x| x.0 == n) { return self.bad(format!("«{n}» указано дважды")) }
                named.push((n, self.expr()?));
            } else {
                if !named.is_empty() { return self.bad("значения без имени идут первыми") }
                let at = self.now().line;
                let from = self.point();
                if self.take("*") { let x = self.expr()?; list.push(Self::over(at, x.tall, Kind::Star(x.into()))?) }
                else { let x = self.expr()?; list.push(if self.is("for") { self.each('g', x, None, at, from)? } else { x }) }
            }
            if !self.take(",") { break }
        }
        self.need(")")?;
        if let Kind::Name(n) = &of.kind && &**n.name.borrow() == "super" && list.is_empty() && named.is_empty() {
            let Some(me) = self.f.own.borrow().first().cloned() else { return self.bad("super() вне метода") };
            let me = self.use_name(me, line);
            return Ok(Self::leaf(line, Kind::Super(me.into())));
        }
        let tall = Self::many_tall(&list).max(named.iter().map(|n| n.1.tall).max().unwrap_or(0)).max(of.tall);
        Self::over(line, tall, Kind::Call(of.into(), list, named))
    }

    fn point(&self) -> (usize, usize) { (self.f.uses.borrow().len(), self.f.inner.borrow().len()) }

    /// «x for x in list if x»: значение уже разобрано, а чьи в нём имена, узнаём только теперь.
    /// У имён цикла здесь свои тайные переменные, чтобы не испортить одноимённые снаружи.
    fn each(&mut self, kind: char, a: Node, b: Option<Node>, line: u32, from: (usize, usize)) -> P {
        self.down()?;
        let mut parts: Vec<(Option<Node>, Node)> = vec![];
        let mut names: HashMap<Rc<str>, Rc<str>> = HashMap::new();
        let mut skip = ((0, 0), (0, 0));
        while self.any(&["for", "if"]) {
            if parts.len() >= 12 { return self.bad("слишком много for и if в одном списке") }
            if self.take("if") { let t = self.binary(0)?; parts.push((None, t)); continue }
            self.p += 1;
            let target = self.targets()?;
            self.hide(&target, &mut names)?;
            self.need("in")?;
            // Первый список считается снаружи: в «[x for x in x]» последний x чужой.
            let start = self.point();
            let src = self.binary(0)?;
            if parts.is_empty() { skip = (start, self.point()) }
            parts.push((Some(target), src));
        }
        for (i, u) in self.f.uses.borrow().iter().enumerate().skip(from.0) {
            if i >= skip.0.0 && i < skip.1.0 { continue }
            let h = names.get(&**u.name.borrow()).cloned();
            if let Some(h) = h { *u.name.borrow_mut() = h }
        }
        for (i, s) in self.f.inner.borrow().iter().enumerate().skip(from.1) {
            if i >= skip.0.1 && i < skip.1.1 { continue }
            for (k, h) in &names { s.alias.borrow_mut().entry(k.clone()).or_insert(h.clone()); }
        }
        if self.f.outer.is_some() { let mut l: Vec<_> = names.into_values().collect(); l.sort(); for h in l { self.own(&self.f, &h)? } }
        self.deep -= 1;
        let tall = parts.iter().map(|p| p.1.tall).max().unwrap_or(0).max(a.tall).max(b.as_ref().map_or(0, |b| b.tall));
        Self::over(line, tall, Kind::Each(Each { kind, a, b, parts }.into()))
    }
    fn hide(&mut self, n: &Node, names: &mut HashMap<Rc<str>, Rc<str>>) -> P<()> {
        match &n.kind {
            Kind::Name(x) => { let x = x.name.borrow().clone(); self.hidden += 1; names.entry(x.clone()).or_insert_with(|| format!("{x}#{}", self.hidden).into()); Ok(()) }
            Kind::List(k, l) if *k != 's' => l.iter().try_for_each(|i| self.hide(i, names)),
            _ => self.bad("в таком цикле можно писать только в имена"),
        }
    }

    fn atom(&mut self) -> P {
        let from = self.point();
        let t = self.now().clone();
        match (t.kind, t.s.as_str()) {
            (T::Number, _) => { self.p += 1; Ok(Self::leaf(t.line, Kind::Const(t.n))) }
            (T::Name, s) => { self.p += 1; Ok(self.use_name(s.into(), t.line)) }
            (T::Text | T::Format, _) => {
                // Строки подряд склеиваются.
                let mut parts = vec![];
                while matches!(self.now().kind, T::Text | T::Format) {
                    let x = self.next();
                    if x.kind == T::Text { parts.push(Self::leaf(x.line, Kind::Const(Value::from(x.s)))) } else { self.format(&x.s, x.line, matches!(x.n, Value::Bool(true)), &mut parts)? }
                }
                let plain: Option<String> = parts.iter().map(|p| if let Kind::Const(Value::Str(s)) = &p.kind { Some(&**s) } else { None }).collect();
                if let Some(s) = plain { return Ok(Self::leaf(t.line, Kind::Const(Value::from(s)))) }
                Self::over(t.line, Self::many_tall(&parts), Kind::Text(parts))
            }
            (T::Word, "None" | "True" | "False") => { self.p += 1; Ok(Self::leaf(t.line, Kind::Const(match t.s.as_str() { "None" => Value::None, s => Value::Bool(s == "True") }))) }
            (T::Sign, "(") => {
                self.p += 1;
                if self.take(")") { return Ok(Self::leaf(t.line, Kind::List('t', vec![]))) }
                let mut a = self.many(true)?;
                if self.is("for") { a = self.each('g', a, None, t.line, from)? }
                if matches!(a.kind, Kind::Star(_)) { return self.bad("звёздочка здесь не нужна") }
                self.need(")")?;
                Ok(a)
            }
            (T::Sign, "[") => {
                self.p += 1;
                if self.take("]") { return Ok(Self::leaf(t.line, Kind::List('l', vec![]))) }
                // «[(1, 2)]» это список из кортежа, «[1, 2]» из двух чисел: смотрим, была ли запятая у самого списка.
                let start = self.p;
                let mut a = self.many(true)?;
                if self.is("for") { a = self.each('l', a, None, t.line, from)? }
                else if matches!(a.kind, Kind::List('t', _)) && self.comma(start) { if let Kind::List(k, _) = &mut a.kind { *k = 'l' } }
                else { a = Self::over(t.line, a.tall, Kind::List('l', vec![a]))? }
                self.need("]")?;
                Ok(a)
            }
            (T::Sign, "{") => self.braces(from),
            _ => self.odd(),
        }
    }
    /// Есть ли между start и текущим словом запятая вне скобок.
    fn comma(&self, start: usize) -> bool {
        let mut open = 0;
        self.t[start..self.p].iter().filter(|t| t.kind == T::Sign).any(|t| { match t.s.as_str() { "(" | "[" | "{" => open += 1, ")" | "]" | "}" => open -= 1, "," if open == 0 => return true, _ => {} } false })
    }

    fn braces(&mut self, from: (usize, usize)) -> P {
        let line = self.now().line;
        self.need("{")?;
        if self.take("}") { return Ok(Self::leaf(line, Kind::Dict(vec![]))) }
        if self.is("**") { return self.bad("«**» в этом языке нет, возьми update()") }
        let a = self.expr()?;
        if !self.take(":") {
            if self.is("for") { let e = self.each('s', a, None, line, from)?; self.need("}")?; return Ok(e) }
            let mut l = vec![a];
            while self.take(",") && !self.is("}") { l.push(self.expr()?) }
            self.need("}")?;
            return Self::over(line, Self::many_tall(&l), Kind::List('s', l));
        }
        let b = self.expr()?;
        if self.is("for") { let e = self.each('d', a, Some(b), line, from)?; self.need("}")?; return Ok(e) }
        let mut l = vec![(a, b)];
        while self.take(",") && !self.is("}") { let k = self.expr()?; self.need(":")?; l.push((k, self.expr()?)) }
        self.need("}")?;
        let tall = l.iter().map(|x| x.0.tall.max(x.1.tall)).max().unwrap_or(0);
        Self::over(line, tall, Kind::Dict(l))
    }

    /// f-строка: текст, {значение}, {значение!r}, {значение:формат}, {значение=}.
    fn format(&mut self, text: &str, mut line: u32, raw: bool, to: &mut Vec<Node>) -> P<()> {
        self.down()?;
        let s: Vec<char> = text.chars().collect();
        let at = |i: usize| s.get(i).copied().unwrap_or('\0');
        let mut b = String::new();
        let flush = |b: &mut String, line: u32, to: &mut Vec<Node>| if !b.is_empty() { to.push(Self::leaf(line, Kind::Const(Value::from(std::mem::take(b))))) };
        let mut i = 0;
        while i < s.len() {
            let mut c = s[i];
            if c == '\\' && !raw { lexer::escape(&s, &mut i, &mut line, &mut b)?; i += 1; continue }
            if matches!(c, '{' | '}') && at(i + 1) == c { b.push(c); i += 2; continue }
            if c == '}' { return Err(("лишняя «}» в f-строке".into(), line)) }
            if c != '{' { b.push(c); i += 1; continue }
            // Конец выражения: «}», «!r» или «:» вне скобок и кавычек.
            i += 1;
            let (mut from, mut open) = (i, 0);
            loop {
                if i >= s.len() { return Err(("«{» в f-строке не закрыта".into(), line)) }
                c = s[i];
                if matches!(c, '"' | '\'') { i += 1; while i < s.len() && s[i] != c { if s[i] == '\\' { i += 1 } i += 1 } i += 1; continue }
                if matches!(c, '(' | '[' | '{') { open += 1 }
                else if matches!(c, ')' | ']' | '}') && open > 0 { open -= 1 }
                else if open == 0 && (matches!(c, '}' | ':') || c == '!' && at(i + 1) != '=') { break }
                i += 1;
            }
            let mut code: String = s[from..i].iter().collect();
            let trim = code.trim_end();
            if trim.len() > 1 && trim.ends_with('=') && !trim[..trim.len() - 1].ends_with(['=', '!', '<', '>']) { b.push_str(&code); code = trim[..trim.len() - 1].into() }
            flush(&mut b, line, to);
            if code.trim().is_empty() { return Err(("пустые скобки в f-строке".into(), line)) }
            let (t, p) = (std::mem::replace(&mut self.t, lexer::read(&code, line, true)?), std::mem::take(&mut self.p));
            let v = self.many(false)?;
            if self.now().kind != T::End { return self.odd() }
            (self.t, self.p) = (t, p);
            let mut repr = false;
            if s[i] == '!' { repr = at(i + 1) == 'r'; if !matches!(at(i + 1), 'r' | 's') { return Err(("после «!» в f-строке бывает r или s".into(), line)) } i += 2 }
            let mut spec = vec![];
            if at(i) == ':' {
                i += 1;
                (from, open) = (i, 0);
                while i < s.len() && (open > 0 || s[i] != '}') { if s[i] == '{' { open += 1 } if s[i] == '}' { open -= 1 } i += 1 }
                self.format(&s[from..i].iter().collect::<String>(), line, raw, &mut spec)?;
            }
            if at(i) != '}' { return Err(("«{» в f-строке не закрыта".into(), line)) }
            let tall = Self::many_tall(&spec).max(v.tall);
            to.push(Self::over(line, tall, Kind::Hole(v.into(), repr, spec))?);
            i += 1;
        }
        flush(&mut b, line, to);
        self.deep -= 1;
        Ok(())
    }
}

/// Как называть значение в сообщении об ошибке.
pub fn label(n: &Node) -> String {
    match &n.kind {
        Kind::Name(x) => x.name.borrow().split('#').next().unwrap_or("").into(),
        Kind::Attr(a, n) => format!("{}.{n}", label(a)),
        Kind::Call(a, ..) => format!("{}()", label(a)),
        Kind::Index(a) => format!("{}[…]", label(&a.0)),
        _ => "значение".into(),
    }
}
