//! Редактор кода: подсветка, номера строк, точки остановки, поиск. Шейдеры и скрипты обновляются в игре сразу после сохранения.
use forge_core::{lang::{say, tl}, tf};
use crate::state::{Ed, Tab};
use crate::theme::colors;
use bevy::prelude::World;
use bevy_egui::egui::{self, Color32, FontId, Key, ScrollArea, Sense, TextEdit, TextFormat, Ui, pos2, text::LayoutJob, vec2};
use forge_core::Op;
use forge_runtime::{log, script};

const SIZE: f32 = 13.0;

pub fn panel(ui: &mut Ui, w: &mut World, ed: &mut Ed, file: &str) {
    let mut text = match ed.ws.text(file) { Ok(t) => t, Err(e) => { ui.label(say(e)); return } };
    let mut v = ed.codes.remove(file).unwrap_or_default();
    let ext = file.rsplit('.').next().unwrap_or("").to_string();
    // Последняя ошибка этого файла: подсветим строку.
    let bad = log::since(0).into_iter().rev().find(|l| l.level == "error" && (l.from == file || l.text.contains(file))).and_then(|l| {
        let name = file.rsplit('/').next().unwrap();
        let at = l.text.find(name)? + name.len();
        let n: String = l.text[at..].chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
        Some((n.parse::<usize>().ok()?, l.text.lines().next().unwrap_or("").to_string()))
    });
    let shader = forge_runtime::visual_shader::is(file);
    let graph = shader || file.ends_with(".graph.json");
    ui.horizontal(|ui| {
        ui.weak(say(file));
        if ed.ws.dirty(file) { ui.label(tl("• не сохранён")); }
        if ui.button(tl("Сохранить")).clicked() { let r = ed.ws.save(file); ed.check(r); }
        if ui.button("🔍").on_hover_text(tl("Найти в файле, Ctrl+F")).clicked() { v.finding = !v.finding }
        if v.finding {
            let t = ui.add(TextEdit::singleline(&mut v.find).hint_text(tl("найти")).desired_width(160.0));
            let n = if v.find.is_empty() { 0 } else { text.matches(v.find.as_str()).count() };
            ui.weak(say(format!("{n}")));
            if t.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && n > 0 {
                // Следующее место после текущего, по кругу.
                let from = v.line.unwrap_or(0);
                let hits: Vec<usize> = text.lines().enumerate().filter(|(_, l)| l.contains(v.find.as_str())).map(|x| x.0 + 1).collect();
                v.line = hits.iter().find(|n| **n > from).or(hits.first()).copied();
                t.request_focus();
            }
        }
        if graph && ui.button(say(if shader { tl("Готовый WESL") } else { tl("Готовый Python") })).clicked() && let Ok(d) = ed.ws.doc(file) { match if shader { forge_runtime::visual_shader::to_wesl(&d.to_value()) } else { forge_runtime::visual_graph::to_python(&d.to_value()) } { Ok(l) => { ui.ctx().copy_text(l); ed.say(tl("Код скопирован")) } Err(e) => ed.fail(e) } }
        if let Some((n, t)) = &bad && ui.link(egui::RichText::new(tf!("✖ строка {n}: {t}")).color(colors(ui).bad)).clicked() { v.line = Some(*n) }
    });
    if ui.input(|i| i.modifiers.command && i.key_pressed(Key::F) && !i.modifiers.shift) { v.finding = true }
    let dark = ui.visuals().dark_mode;
    let c = colors(ui);
    let count = text.lines().count().max(1) + text.ends_with('\n') as usize;
    let gutter = 16.0 + (count.max(100).ilog10() + 1) as f32 * 8.0;
    let stop = script::debug(w, script::Debug::Where).filter(|s| s["file"] == file).and_then(|s| s["line"].as_u64()).map(|n| n as usize);
    let jump = v.line.take();
    ScrollArea::both().auto_shrink(false).id_salt((tl("код"), file)).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            let (bar, _) = ui.allocate_exact_size(vec2(gutter, 1.0), Sense::hover());
            let mut lay = |ui: &Ui, t: &dyn egui::TextBuffer, _: f32| { let job = highlight(t.as_str(), &ext, dark); ui.fonts_mut(|f| f.layout_job(job)) };
            let out = TextEdit::multiline(&mut text).id_salt((tl("текст"), file)).code_editor().frame(egui::Frame::NONE).desired_width(f32::INFINITY).desired_rows(30).lock_focus(true).layouter(&mut lay).show(ui);
            // Номера строк берём у раскладки: переносов нет, строка к строке.
            let mut n = 1;
            let mut fresh = true;
            let clip = ui.clip_rect();
            for row in &out.galley.rows {
                if fresh {
                    let y = out.galley_pos.y + row.pos.y;
                    let h = row.size.y.max(14.0);
                    if y + h > clip.top() && y < clip.bottom() {
                        let spot = egui::Rect::from_min_size(pos2(bar.left(), y), vec2(gutter, h));
                        let whole = egui::Rect::from_min_max(pos2(clip.left(), y), pos2(clip.right(), y + h));
                        if stop == Some(n) { ui.painter().rect_filled(whole, 0.0, c.warn.gamma_multiply(0.25)); }
                        if bad.as_ref().is_some_and(|b| b.0 == n) { ui.painter().rect_filled(whole, 0.0, c.bad.gamma_multiply(0.18)); }
                        let r = ui.interact(spot, ui.id().with((tl("строка"), n)), Sense::click());
                        let list = ed.points.entry(file.into()).or_default();
                        if r.clicked() && matches!(&*ext, "py" | "lua") { if list.contains(&(n as u32)) { list.retain(|x| *x != n as u32) } else { list.push(n as u32) } script::debug(w, script::Debug::Points(ed.points.clone())); }
                        let on = ed.points[file].contains(&(n as u32));
                        if on || r.hovered() { ui.painter().circle_filled(spot.left_center() + vec2(5.0, 0.0), 4.0, if on { c.bad } else { c.bad.gamma_multiply(0.3) }); }
                        ui.painter().text(spot.right_center() - vec2(6.0, 0.0), egui::Align2::RIGHT_CENTER, n, FontId::monospace(11.0), ui.visuals().weak_text_color());
                    }
                    if jump == Some(n) { ui.scroll_to_rect(egui::Rect::from_min_size(pos2(bar.left(), y), vec2(10.0, h)), Some(egui::Align::Center)) }
                }
                fresh = row.ends_with_newline;
                if fresh { n += 1 }
            }
            if out.response.changed() {
                let r = ed.ws.edit(&tf!("Код {file}"), vec![Op::Text { file: file.into(), text: text.clone() }]);
                // Недописанный JSON разобрать нельзя: держим его как есть, пока не станет верным.
                if let Err(e) = r { ed.note = Some((e, true, std::time::Instant::now())) }
            }
        });
    });
    if jump.is_some() { v.line = None }
    ed.codes.insert(file.into(), v);
    let _ = Tab::Scene;
}

fn highlight(t: &str, ext: &str, dark: bool) -> LayoutJob {
    let pick = |d: u32, l: u32| { let x = if dark { d } else { l }; Color32::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8) };
    let (plain, word, text, note, num, call) = (pick(0xD6D6D6, 0x202020), pick(0xC586C0, 0x8A2A9A), pick(0xCE9178, 0xA3401A), pick(0x6A9955, 0x3F7F3F), pick(0xB5CEA8, 0x0A6A50), pick(0xDCDCAA, 0x6A5410));
    let words: &[&str] = match ext {
        "py" => &["and", "as", "assert", "break", "class", "continue", "def", "del", "elif", "else", "except", "False", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return", "self", "True", "try", "while"],
        "lua" => &["and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while", "self"],
        "cs" => &["using", "namespace", "class", "struct", "record", "public", "private", "protected", "internal", "static", "readonly", "const", "override", "virtual", "abstract", "void", "var", "new", "return", "if", "else", "for", "foreach", "in", "while", "switch", "case", "break", "continue", "true", "false", "null", "this", "base", "float", "int", "bool", "string", "double", "async", "await", "is", "not", "and", "or"],
        "rs" => &["fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "impl", "trait", "for", "in", "if", "else", "match", "while", "loop", "return", "self", "Self", "true", "false", "const", "static", "move", "ref", "where", "as"],
        "json" => &["true", "false", "null"],
        _ => &["import", "fn", "let", "var", "const", "struct", "return", "if", "else", "for", "while", "loop", "vec2", "vec3", "vec4", "mat3x3", "mat4x4", "f32", "u32", "i32", "bool", "float", "int", "void", "in", "out", "uniform", "layout", "true", "false"],
    };
    let line_note = match ext { "lua" => "--", "py" | "toml" | "ps1" | "yml" => "#", "json" | "md" | "txt" => "\0", _ => "//" };
    let plainly = matches!(ext, "md" | "txt");
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let mut add = |s: &str, c: Color32| job.append(s, 0.0, TextFormat::simple(FontId::monospace(SIZE), c));
    let b = t.as_bytes();
    let mut i = 0;
    let mut from = 0;
    // Большой файл подсвечивать каждый раз дорого: показываем без цвета.
    if plainly || t.len() > 200_000 { add(t, plain); return job }
    while i < b.len() {
        let rest = &t[i..];
        let (len, color) = if rest.starts_with(line_note) { (rest.find('\n').unwrap_or(rest.len()), note) }
            else if !matches!(ext, "lua" | "py") && rest.starts_with("/*") { (rest.find("*/").map_or(rest.len(), |x| x + 2), note) }
            else if ext == "py" && (rest.starts_with("\"\"\"") || rest.starts_with("'''")) { (rest[3..].find(&rest[..3]).map_or(rest.len(), |x| x + 6), text) }
            else if b[i] == b'"' || (b[i] == b'\'' && ext != "rs") {
                let mut j = i + 1;
                while j < b.len() && b[j] != b[i] && b[j] != b'\n' { j += if b[j] == b'\\' { 2 } else { 1 } }
                let mut e = (j + 1).min(b.len());
                while !t.is_char_boundary(e) { e += 1 }
                let key = ext == "json" && t[e..].trim_start().starts_with(':');
                (e - i, if key { call } else { text })
            }
            else if b[i].is_ascii_digit() { (rest.bytes().take_while(|c| c.is_ascii_alphanumeric() || *c == b'.').count(), num) }
            else if b[i].is_ascii_alphabetic() || b[i] == b'_' {
                let n = rest.bytes().take_while(|c| c.is_ascii_alphanumeric() || *c == b'_').count();
                (n, if words.contains(&&rest[..n]) { word } else if b.get(i + n) == Some(&b'(') { call } else { plain })
            }
            else { i += rest.chars().next().unwrap().len_utf8(); continue };
        if from < i { add(&t[from..i], plain) }
        add(&t[i..i + len], color);
        i += len;
        from = i;
    }
    if from < b.len() { add(&t[from..], plain) }
    job
}
#[cfg(test)]
mod tests {
    #[test]
    fn colours_never_lose_text() {
        for (e, t) in [("py", "a = 'при\\'вет' # да\n\"\"\"много\nстрок\"\"\"\nif a: f(12.5)\n\"не закрыто"), ("py", "\"\"\"открыто"), ("lua", "local a = \"при\\\"вет\" -- да\nif a then f(12.5) end\n'не закрыто"), ("json", "{ \"ключ\": [1, true, \"\\u00e9 é\"] }"), ("cs", "/* а */ var x = 'я'; //"), ("wesl", "")] {
            assert_eq!(super::highlight(t, e, true).text, t);
        }
    }
}
