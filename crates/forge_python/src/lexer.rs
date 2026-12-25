//! Исходник по словам. Отступы превращаются в знаки «начало блока» и «конец блока».
use crate::value::Value;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum T { Name, Text, Format, Number, Sign, Word, Line, In, Out, End }
#[derive(Clone)]
pub struct Token { pub kind: T, pub s: String, pub n: Value, pub line: u32 }
pub type Bad = (String, u32);

pub const WORDS: [&str; 35] = ["False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield"];
const SIGNS: [&str; 22] = ["**=", "//=", ">>=", "<<=", "==", "!=", "<=", ">=", "->", ":=", "**", "//", ">>", "<<", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^="];

fn at(s: &[char], i: usize) -> char { s.get(i).copied().unwrap_or('\0') }

/// inside: выражение из f-строки, переносы и отступы в нём ничего не значат.
pub fn read(text: &str, mut line: u32, inside: bool) -> Result<Vec<Token>, Bad> {
    let s: Vec<char> = text.chars().collect();
    let mut t: Vec<Token> = vec![];
    let put = |t: &mut Vec<Token>, kind: T, s: &str, line: u32| t.push(Token { kind, s: s.into(), n: Value::None, line });
    let (mut indents, mut i, least) = (vec![0usize], 0, inside as i32);
    let (mut open, mut fresh) = (least, !inside);
    while i < s.len() {
        if fresh {
            let mut w = 0;
            while matches!(at(&s, i), ' ' | '\t' | '\r' | '\x0C' | '\u{FEFF}') { w = match s[i] { '\t' => w / 8 * 8 + 8, ' ' => w + 1, _ => w }; i += 1 }
            if i >= s.len() { break }
            if s[i] == '\n' { line += 1; i += 1; continue }
            if s[i] == '#' { while i < s.len() && s[i] != '\n' { i += 1 } continue }
            fresh = false;
            if w > *indents.last().unwrap() { indents.push(w); put(&mut t, T::In, "отступ", line) }
            while w < *indents.last().unwrap() {
                indents.pop();
                put(&mut t, T::Out, "конец блока", line);
                if w > *indents.last().unwrap() { return Err(("отступ не совпадает ни с одним блоком выше".into(), line)) }
            }
        }
        let c = s[i];
        if c == '\n' {
            i += 1;
            if open == 0 { put(&mut t, T::Line, "конец строки", line); fresh = true }
            line += 1;
            continue;
        }
        if c.is_whitespace() || c == '\u{FEFF}' { i += 1; continue }
        if c == '#' { while i < s.len() && s[i] != '\n' { i += 1 } continue }
        if c == '\\' && (at(&s, i + 1) == '\n' || at(&s, i + 1) == '\r' && at(&s, i + 2) == '\n') { i += if at(&s, i + 1) == '\n' { 2 } else { 3 }; line += 1; continue }
        let from = i;
        if c.is_alphabetic() || c == '_' {
            while i < s.len() && (s[i].is_alphanumeric() || s[i] == '_') { i += 1 }
            let w: String = s[from..i].iter().collect();
            let mark = w.to_lowercase();
            if matches!(at(&s, i), '"' | '\'') && matches!(mark.as_str(), "f" | "r" | "rf" | "fr" | "u") {
                let first = line;
                let (f, r) = (mark.contains('f'), mark.contains('r'));
                let text = quoted(&s, &mut i, &mut line, f, r)?;
                t.push(Token { kind: if f { T::Format } else { T::Text }, s: text, n: Value::Bool(r), line: first });
                continue;
            }
            put(&mut t, if WORDS.contains(&w.as_str()) { T::Word } else { T::Name }, &w, line);
        } else if c.is_ascii_digit() || c == '.' && at(&s, i + 1).is_ascii_digit() {
            let n = number(&s, &mut i).ok_or_else(|| (format!("непонятное или слишком большое число «{}»", s[from..i.min(from + 20)].iter().collect::<String>()), line))?;
            t.push(Token { kind: T::Number, s: "число".into(), n, line });
        } else if matches!(c, '"' | '\'') {
            let first = line;
            let text = quoted(&s, &mut i, &mut line, false, false)?;
            put(&mut t, T::Text, &text, first);
        } else {
            let here = |x: &str| x.chars().enumerate().all(|(k, c)| at(&s, i + k) == c);
            let one = c.to_string();
            let sign = match SIGNS.iter().find(|x| here(x)) { Some(x) => *x, None if "+-*/%&|^~<>=(){}[]:,.;@".contains(c) => &one, None => return Err((format!("непонятный знак «{c}»"), line)) };
            i += sign.len();
            if matches!(sign, "(" | "[" | "{") { open += 1 }
            if matches!(sign, ")" | "]" | "}") { if open == least { return Err((format!("лишняя скобка «{sign}»"), line)) } open -= 1 }
            put(&mut t, T::Sign, sign, line);
        }
    }
    if !inside {
        if open > 0 { return Err(("скобка не закрыта".into(), line)) }
        if t.last().is_some_and(|x| !matches!(x.kind, T::Line | T::Out)) { put(&mut t, T::Line, "конец строки", line) }
        for _ in 1..indents.len() { put(&mut t, T::Out, "конец блока", line) }
    }
    put(&mut t, T::End, "конец программы", line);
    Ok(t)
}

fn number(s: &[char], i: &mut usize) -> Option<Value> {
    let from = *i;
    let radix = if s[*i] == '0' { match at(s, *i + 1) { 'x' | 'X' => 16, 'b' | 'B' => 2, _ => 0 } } else { 0 };
    if radix > 0 {
        *i += 2;
        while at(s, *i).is_ascii_hexdigit() || at(s, *i) == '_' { *i += 1 }
        return i64::from_str_radix(&s[from + 2..*i].iter().filter(|c| **c != '_').collect::<String>(), radix).ok().map(Value::Int);
    }
    let mut real = false;
    while at(s, *i).is_ascii_digit() || matches!(at(s, *i), '.' | 'e' | 'E' | '_') || matches!(at(s, *i), '+' | '-') && matches!(s[*i - 1], 'e' | 'E') { real |= matches!(s[*i], '.' | 'e' | 'E'); *i += 1 }
    let text: String = s[from..*i].iter().filter(|c| **c != '_').collect();
    if at(s, *i).is_alphabetic() { return None }
    if real { text.parse().ok().filter(|n: &f64| n.is_finite()).map(Value::Float) } else { text.parse().ok().map(Value::Int) }
}

/// Строка в кавычках. У f-строки знаки после \ разбираются позже, вместе с частями в скобках.
fn quoted(s: &[char], i: &mut usize, line: &mut u32, format: bool, raw: bool) -> Result<String, Bad> {
    let q = s[*i];
    let three = at(s, *i + 1) == q && at(s, *i + 2) == q;
    let (first, mut deep, mut b) = (*line, 0, String::new());
    *i += if three { 3 } else { 1 };
    loop {
        if *i >= s.len() || s[*i] == '\n' && !three { return Err(("строка не закрыта".into(), first)) }
        let c = s[*i];
        if c == '\n' { *line += 1 }
        if deep == 0 && c == q && (!three || at(s, *i + 1) == q && at(s, *i + 2) == q) { *i += if three { 3 } else { 1 }; return Ok(b) }
        if format {
            if matches!(c, '{' | '}') && deep == 0 && at(s, *i + 1) == c { b.push(c); b.push(c); *i += 2; continue }
            if c == '{' { deep += 1 }
            if c == '}' && deep > 0 { deep -= 1 }
            b.push(c);
            if c == '\\' && deep == 0 { *i += 1; if at(s, *i) == '\n' { *line += 1 } if *i < s.len() { b.push(s[*i]) } }
        } else if c == '\\' && raw { b.push(c); *i += 1; if *i < s.len() { b.push(s[*i]) } }
        else if c == '\\' { escape(s, i, line, &mut b)? }
        else { b.push(c) }
        *i += 1;
    }
}

/// s[i] это «\». Останавливается на последнем знаке.
pub fn escape(s: &[char], i: &mut usize, line: &mut u32, b: &mut String) -> Result<(), Bad> {
    *i += 1;
    match at(s, *i) {
        'n' => b.push('\n'), 't' => b.push('\t'), 'r' => b.push('\r'), '0' => b.push('\0'),
        c @ ('\\' | '"' | '\'') => b.push(c),
        '\n' => *line += 1,
        c @ ('x' | 'u') => {
            let n = if c == 'x' { 2 } else { 4 };
            let code = s.get(*i + 1..*i + 1 + n).and_then(|x| u32::from_str_radix(&x.iter().collect::<String>(), 16).ok()).and_then(char::from_u32);
            b.push(code.ok_or_else(|| (format!("после \\{c} нужны {n} шестнадцатеричные цифры"), *line))?);
            *i += n;
        }
        // Как в Python: незнакомое остаётся как есть.
        c => { b.push('\\'); if c != '\0' { b.push(c) } }
    }
    Ok(())
}
