//! Всё, что делает из значений текст.
use crate::value::*;
use crate::vm::{Vm, cut};

/// Как пишет дробные Python: 5.0, 0.1, 1e+16.
pub fn float(n: f64) -> String {
    if !n.is_finite() { return if n.is_nan() { "nan" } else if n > 0.0 { "inf" } else { "-inf" }.into() }
    let e = format!("{n:e}");
    let (m, p) = e.split_once('e').unwrap();
    let p: i32 = p.parse().unwrap();
    if n != 0.0 && !(-4..16).contains(&p) { return power(m, p, 'e') }
    let s = n.to_string();
    if s.contains('.') { s } else { s + ".0" }
}
fn power(m: &str, p: i32, e: char) -> String { format!("{m}{e}{}{:02}", if p < 0 { '-' } else { '+' }, p.abs()) }
fn science(n: f64, digits: usize, e: char) -> String { let s = format!("{n:.digits$e}"); match s.split_once('e') { Some((m, p)) => power(m, p.parse().unwrap_or(0), e), None => s } }
fn short(n: f64, digits: usize) -> String {
    if n == 0.0 { return "0".into() }
    if !n.is_finite() { return float(n) }
    let trim = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.into() };
    let e = format!("{n:.*e}", digits - 1);
    let (m, p) = e.split_once('e').unwrap();
    let p: i32 = p.parse().unwrap_or(0);
    if p < -4 || p >= digits as i32 { power(&trim(m), p, 'e') } else { trim(&format!("{n:.*}", (digits as i32 - 1 - p).max(0) as usize)) }
}

impl Vm {
    /// Запись значения: str(x), а с repr как в коде.
    pub fn show(&mut self, v: &Value, repr: bool) -> R<String> {
        if let (Value::Str(s), false) = (v, repr) { return Ok(s.to_string()) }
        let mut b = String::new();
        let was = self.deep;
        self.put_text(&mut b, v, repr)?;
        self.deep = was;
        Ok(b)
    }
    fn room(&mut self, b: &str) -> R<()> { if b.len() > 8 << 20 { Err(self.bad("строка слишком длинная")) } else { Ok(()) } }
    fn join(&mut self, b: &mut String, l: Vec<Value>) -> R<()> { for (i, x) in l.iter().enumerate() { if i > 0 { *b += ", " } self.put_text(b, x, true)? } Ok(()) }
    fn put_text(&mut self, b: &mut String, v: &Value, repr: bool) -> R<()> {
        self.burn(1)?;
        self.room(b)?;
        if self.deep > 15 { b.push('…'); return Ok(()) }
        self.deep += 1;
        match v {
            Value::None => *b += "None",
            Value::Bool(x) => *b += if *x { "True" } else { "False" },
            Value::Int(n) => *b += &n.to_string(),
            Value::Float(n) => *b += &float(*n),
            Value::Str(s) => { self.burn(s.len() / 16)?; quote(b, s) }
            Value::Vec(x) => { *b += "vec("; for (i, n) in x.iter().enumerate() { if i > 0 { *b += ", " } *b += &if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", *n as i64) } else { float(*n) } } b.push(')') }
            // Копия: __repr__ внутри может менять список.
            Value::List(l) => { let all = l.borrow().clone(); b.push('['); self.join(b, all)?; b.push(']') }
            Value::Tuple(t) => { b.push('('); self.join(b, t.items.clone())?; *b += if t.items.len() == 1 { ",)" } else { ")" } }
            Value::Set(s) => { let all: Vec<Value> = s.borrow().iter().cloned().collect(); if all.is_empty() { *b += "set()" } else { b.push('{'); self.join(b, all)?; b.push('}') } }
            Value::Dict(d) => {
                let all: Vec<_> = d.map.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                b.push('{');
                for (i, (k, v)) in all.iter().enumerate() { if i > 0 { *b += ", " } self.put_text(b, k, true)?; *b += ": "; self.put_text(b, v, true)? }
                b.push('}')
            }
            Value::Range(r) => *b += &if r[2] == 1 { format!("range({}, {})", r[0], r[1]) } else { format!("range({}, {}, {})", r[0], r[1], r[2]) },
            Value::Instance(i) => {
                let own = match if repr { None } else { self.magic(v, "__str__", vec![])? } { Some(s) => Some(s), None => self.magic(v, "__repr__", vec![])? };
                let args = if i.class.is(&self.errors["Exception"].clone()) { if let Some(Value::Tuple(t)) = i.has.borrow().get("args") { Some(t.clone()) } else { None } } else { None };
                if let Some(s) = own { match s.str() { Some(s) => *b += s, None => return Err(self.fail("TypeError", "__str__ должен вернуть str")) } }
                else if let Some(t) = args {
                    if repr { *b += &i.class.name; b.push('('); self.join(b, t.items.clone())?; b.push(')') }
                    else if let [one] = &t.items[..] { let s = self.show(one, false)?; *b += &s }
                    else if !t.items.is_empty() { self.put_text(b, &Value::Tuple(t), true)? }
                } else { *b += &format!("<{}>", i.class.name) }
            }
            Value::Handle(h) => *b += &self.host.show(*h),
            Value::Class(c) => *b += &format!("<class {}>", c.name),
            Value::Module(m) => *b += &format!("<module {}>", m.name),
            Value::Func(c) => *b += &format!("<function {}>", c.code.name),
            Value::Native(n) => *b += &format!("<function {}>", n.name),
            v => *b += &format!("<{}>", v.kind()),
        }
        self.room(b)?;
        self.deep -= 1;
        Ok(())
    }

    /// Формат после двоеточия: [[знак]<>^][+][0][ширина][,][.точность][вид].
    pub fn format(&mut self, v: &Value, spec: &str) -> R<String> {
        self.burn(2)?;
        if spec.is_empty() { return self.show(v, false) }
        let s: Vec<char> = spec.chars().collect();
        if s.len() > 40 { return Err(self.fail("ValueError", "слишком длинный формат")) }
        let at = |i: usize| s.get(i).copied().unwrap_or('\0');
        let side_of = |c: char| matches!(c, '<' | '>' | '^');
        let (mut i, mut fill, mut side, mut sign, mut group, mut kind, mut dot) = (0, ' ', '\0', '-', None, '\0', None);
        if side_of(at(1)) { (fill, side, i) = (s[0], s[1], 2) } else if side_of(at(0)) { (side, i) = (s[0], 1) }
        if matches!(at(i), '+' | '-' | ' ') { sign = at(i); i += 1 }
        let alt = at(i) == '#';
        i += alt as usize;
        if at(i) == '0' { i += 1; if side == '\0' { (fill, side) = ('0', '=') } }
        let digits = |i: &mut usize| { let mut n = 0usize; while let Some(d) = at(*i).to_digit(10) { n = (n * 10 + d as usize).min(1000); *i += 1 } n };
        let width = digits(&mut i);
        if matches!(at(i), ',' | '_') { group = Some(at(i)); i += 1 }
        if at(i) == '.' { i += 1; dot = Some(digits(&mut i)) }
        if width > 500 || dot.is_some_and(|d| d > 30) { return Err(self.fail("ValueError", "формат: ширина до 500, после точки до 30 знаков")) }
        if i < s.len() { kind = s[i]; i += 1 }
        if i < s.len() { return Err(self.fail("ValueError", format!("формат «{spec}» не понимаю"))) }

        let (mut body, mut head): (String, String);
        head = String::new();
        match v.num() {
            Some(n) if !(matches!(v, Value::Bool(_)) && matches!(kind, '\0' | 's')) => {
                if kind == 's' { return Err(self.fail("ValueError", format!("формат «s» не подходит для {}", v.kind()))) }
                if side == '\0' { side = '>' }
                let real = matches!(v, Value::Float(_));
                if n.is_sign_negative() && !n.is_nan() { head.push('-') } else if sign != '-' { head.push(sign) }
                let whole = matches!(kind, 'd' | 'x' | 'X' | 'b' | 'o' | 'c' | 'n') || kind == '\0' && !real && dot.is_none();
                if whole && real { return Err(self.fail("ValueError", format!("формат «{kind}» нужен целому числу, возьми int(…)"))) }
                if whole {
                    let u = v.int().unwrap().unsigned_abs();
                    body = match kind { 'x' => format!("{u:x}"), 'X' => format!("{u:X}"), 'b' => format!("{u:b}"), 'o' => format!("{u:o}"), 'c' => { head.clear(); match u32::try_from(u).ok().and_then(char::from_u32) { Some(c) => c.to_string(), None => return Err(self.fail("ValueError", "нет такого знака")) } } _ => u.to_string() };
                    if alt && matches!(kind, 'x' | 'X' | 'b' | 'o') { head.push('0'); head.push(kind) }
                } else {
                    let (n, d) = (n.abs(), dot.unwrap_or(6));
                    body = match kind { _ if !n.is_finite() => float(n), 'f' | 'F' => format!("{n:.d$}"), '%' => format!("{:.d$}%", n * 100.0), 'e' | 'E' => science(n, d, kind), '\0' if dot.is_none() => float(n), 'g' | 'G' | '\0' => short(n, d.max(1)), _ => return Err(self.fail("ValueError", format!("формат «{kind}» не понимаю"))) };
                }
                if let Some(g) = group && n.is_finite() { let mut p = body.find(|c: char| !c.is_ascii_hexdigit() || matches!(c, 'e' | 'E')).unwrap_or(body.len()); while p > 3 { p -= 3; body.insert(p, g) } }
            }
            _ => {
                if !matches!(kind, '\0' | 's') { return Err(self.fail("ValueError", format!("формат «{kind}» не подходит для {}", v.kind()))) }
                body = self.show(v, false)?;
                if let Some(d) = dot { body = body.chars().take(d).collect() }
                if matches!(side, '\0' | '=') { side = '<' }
            }
        }
        let pad = width.saturating_sub(body.chars().count() + head.chars().count());
        let f = |n: usize| fill.to_string().repeat(n);
        Ok(match side { '=' => head + &f(pad) + &body, '<' => head + &body + &f(pad), '^' => f(pad / 2) + &head + &body + &f(pad - pad / 2), _ => f(pad) + &head + &body })
    }

    /// Старый вид: "%d из %s" % (a, b).
    pub(crate) fn percent(&mut self, f: &str, args: Vec<Value>) -> R<String> {
        let (mut b, mut a, mut it) = (String::new(), args.into_iter(), f.chars().peekable());
        while let Some(c) = it.next() {
            if c != '%' { b.push(c); continue }
            if it.next_if_eq(&'%').is_some() { b.push('%'); continue }
            let mut spec = String::new();
            while let Some(c) = it.next_if(|c| matches!(c, '-' | '+' | ' ' | '.' | '0'..='9')) { spec.push(c) }
            let Some(mut kind) = it.next() else { return Err(self.fail("ValueError", "строка обрывается на %")) };
            let Some(mut v) = a.next() else { return Err(self.fail("TypeError", "для % не хватает значений")) };
            let left = spec.strip_prefix('-').map(String::from);
            match kind {
                'd' | 'i' => { if let Value::Float(n) = v { v = Value::Int(n as i64) } kind = 'd' }
                'r' | 's' => { v = self.show(&v, kind == 'r')?.into(); kind = 's' }
                'f' | 'g' | 'e' | 'x' | 'X' | 'o' => {}
                _ => return Err(self.fail("ValueError", format!("«%{kind}» не понимаю"))),
            }
            let how = match &left { Some(s) => format!("<{s}{kind}"), None if kind == 's' => format!(">{spec}s"), None => format!("{spec}{kind}") };
            b += &self.format(&v, &how)?;
            self.room(&b)?;
        }
        if a.next().is_some() { return Err(self.fail("TypeError", "для % слишком много значений")) }
        Ok(b)
    }

    /// "{} и {имя:>5}".format(…). Поля и элементы внутри скобок не разбираем.
    pub(crate) fn fill_text(&mut self, f: &str, a: &Args) -> R<String> {
        let (mut b, mut next, mut rest) = (String::new(), 1, f);
        while let Some(i) = rest.find(['{', '}']) {
            b += &rest[..i];
            let c = &rest[i..i + 1];
            rest = &rest[i + 1..];
            if rest.starts_with(c) { b += c; rest = &rest[1..]; continue }
            let Some(end) = rest.find('}').filter(|_| c == "{") else { return Err(self.fail("ValueError", "в строке format лишняя или незакрытая скобка")) };
            let (name, spec) = rest[..end].split_once(':').unwrap_or((&rest[..end], ""));
            rest = &rest[end + 1..];
            let v = if name.is_empty() { next += 1; a.list.get(next - 1) } else if let Ok(n) = name.parse::<usize>() { a.list.get(n.saturating_add(1)) } else { a.named.iter().find(|x| &*x.0 == name).map(|x| &x.1) };
            let Some(v) = v.cloned() else { return Err(self.fail("IndexError", format!("для format нет «{}»", cut(name)))) };
            b += &self.format(&v, spec)?;
            self.room(&b)?;
        }
        Ok(b + rest)
    }
}

fn quote(b: &mut String, s: &str) {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    b.push(q);
    for c in s.chars() { match c { '\n' => *b += "\\n", '\t' => *b += "\\t", '\r' => *b += "\\r", '\\' => *b += "\\\\", c if c == q => { b.push('\\'); b.push(c) } c if c < ' ' => *b += &format!("\\x{:02x}", c as u32), c => b.push(c) } }
    b.push(q);
}
