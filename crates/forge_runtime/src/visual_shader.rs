//! Шейдер из блоков. Граф превращается в обычный WESL, поэтому работает так же быстро, как написанный руками.
//!
//! Вид файла тот же, что у графа логики: { "format": "forge.shader/1", "nodes": […], "links": [["a", "value", "out", "color"]] }
//! Связи переносят числа, пары, тройки и четвёрки; движок сам приводит одно к другому, поэтому граф нельзя собрать «не того типа».
use crate::visual_graph::Kind;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

type Ins = &'static [(&'static str, &'static str, &'static str)];
type Outs = &'static [(&'static str, &'static str)];
/// types: по букве на вход, после «>» тип результата. 1–4 число чисел, «*»: самый широкий из входов со звёздочкой.
const fn k(id: &'static str, title: &'static str, group: &'static str, ins: Ins, outs: Outs, types: &'static str, code: &'static str) -> Kind {
    Kind { id, title, group, ins, outs, code, types }
}
const V: Outs = &[("value", "")];
const A: Ins = &[("a", "a", "0")];
const AB: Ins = &[("a", "a", "0"), ("b", "b", "0")];

pub const KINDS: &[Kind] = &[
    k("surface", "Поверхность со светом", "Результат", &[("color", "цвет", "color(#CCCCCC)"), ("metallic", "металл", "0"), ("roughness", "шероховатость", "0.6"), ("glow", "свечение", "color(#000000)"), ("alpha", "непрозрачность", "1"), ("normal", "нормаль", "?")], &[], "311313>", ""),
    k("plain", "Просто цвет", "Результат", &[("color", "цвет", "color(#CCCCCC)"), ("alpha", "непрозрачность", "1")], &[], "31>", ""),
    k("number", "Число", "Откуда взять", &[("value", "", "1")], V, "1>1", "$value"),
    k("color", "Цвет", "Откуда взять", &[("value", "", "color(#4C9AFF)")], V, "3>3", "$value"),
    k("param", "Настройка: число", "Откуда взять", &[("name", "имя", "\"число\""), ("value", "сразу", "1")], V, "t1>1", "$param.x"),
    k("tint", "Настройка: цвет", "Откуда взять", &[("name", "имя", "\"цвет\""), ("value", "сразу", "color(#4C9AFF)")], V, "t3>3", "$param.xyz"),
    k("time", "Время", "Откуда взять", &[("speed", "скорость", "1")], V, "1>1", "at.time * $speed"),
    k("position", "Место в мире", "Откуда взять", &[], V, ">3", "at.position"),
    k("normal", "Нормаль", "Откуда взять", &[], V, ">3", "at.normal"),
    k("view", "Взгляд", "Откуда взять", &[], V, ">3", "at.view"),
    k("uv", "Развёртка", "Откуда взять", &[], V, ">2", "at.uv"),
    k("picture", "Картинка материала", "Откуда взять", &[("uv", "где", "?")], &[("rgb", "цвет"), ("a", "прозрачность")], "2>4", "textureSample(picture, picture_sampler, $uv)"),
    k("vector", "Собрать", "Числа", &[("x", "x", "0"), ("y", "y", "0"), ("z", "z", "0")], V, "111>3", "vec3<f32>($x, $y, $z)"),
    k("pair", "Собрать пару", "Числа", &[("x", "x", "0"), ("y", "y", "0")], V, "11>2", "vec2<f32>($x, $y)"),
    k("split", "Разобрать", "Числа", A, &[("x", "x"), ("y", "y"), ("z", "z")], "3>3", "$a"),
    k("add", "Сложить", "Числа", AB, V, "**>*", "$a + $b"),
    k("sub", "Вычесть", "Числа", AB, V, "**>*", "$a - $b"),
    k("mul", "Умножить", "Числа", &[("a", "a", "1"), ("b", "b", "1")], V, "**>*", "$a * $b"),
    k("div", "Разделить", "Числа", &[("a", "a", "1"), ("b", "b", "1")], V, "**>*", "$a / ($b + step(abs($b), $b * 0.0) * 0.00001)"),
    k("pow", "Степень", "Числа", &[("a", "a", "1"), ("b", "степень", "2")], V, "**>*", "pow(max($a, $a * 0.0), $b)"),
    k("mix", "Смешать", "Числа", &[("a", "a", "0"), ("b", "b", "1"), ("t", "доля b", "0.5")], V, "**1>*", "mix($a, $b, clamp($t, 0.0, 1.0))"),
    k("clamp", "Ограничить", "Числа", &[("a", "a", "0"), ("min", "от", "0"), ("max", "до", "1")], V, "***>*", "min(max($a, $min), $max)"),
    k("remap", "Перенести диапазон", "Числа", &[("a", "a", "0"), ("from", "было от", "-1"), ("to", "было до", "1"), ("low", "стало от", "0"), ("high", "стало до", "1")], V, "*1111>*", "$low + ($a - $from) / max($to - $from, 0.00001) * ($high - $low)"),
    k("step", "Порог", "Числа", &[("a", "a", "0"), ("edge", "порог", "0.5"), ("soft", "мягкость", "0.02")], V, "111>1", "smoothstep($edge - max($soft, 0.00001), $edge + max($soft, 0.00001), $a)"),
    k("one", "1 минус", "Числа", A, V, "*>*", "1.0 - $a"),
    k("sin", "Синус", "Числа", A, V, "*>*", "sin($a)"),
    k("abs", "Без знака", "Числа", A, V, "*>*", "abs($a)"),
    k("fract", "Дробная часть", "Числа", A, V, "*>*", "fract($a)"),
    k("floor", "Целая часть", "Числа", A, V, "*>*", "floor($a)"),
    k("length", "Длина", "Числа", &[("a", "a", "vec(0, 0, 0)")], V, "3>1", "length($a)"),
    k("dot", "Сонаправленность", "Числа", &[("a", "a", "vec(0, 1, 0)"), ("b", "b", "vec(0, 1, 0)")], V, "33>1", "dot($a, $b)"),
    k("normalize", "Единичный вектор", "Числа", &[("a", "a", "vec(0, 1, 0)")], V, "3>3", "$a / max(length($a), 0.00001)"),
    k("noise", "Шум", "Узоры", &[("at", "где", "?"), ("scale", "мельче", "4")], V, "31>1", "forge_noise($at * $scale)"),
    k("clouds", "Облака", "Узоры", &[("at", "где", "?"), ("scale", "мельче", "2"), ("layers", "слоёв", "5")], V, "311>1", "forge_clouds($at * $scale, $layers)"),
    k("cells", "Ячейки", "Узоры", &[("at", "где", "?"), ("scale", "мельче", "4")], &[("x", "до центра"), ("y", "до края"), ("z", "номер")], "31>3", "forge_cells($at * $scale)"),
    k("checker", "Шашки", "Узоры", &[("at", "где", "?"), ("scale", "мельче", "2")], V, "31>1", "forge_checker($at * $scale)"),
    k("stripes", "Полосы", "Узоры", &[("a", "вдоль", "0"), ("count", "сколько", "5")], V, "11>1", "0.5 + 0.5 * sin($a * $count * 6.2831853)"),
    k("rotate", "Повернуть развёртку", "Узоры", &[("uv", "где", "?"), ("angle", "градусы", "0")], V, "21>2", "forge_rotate($uv, $angle)"),
    k("rim", "Свет по краю", "Узоры", &[("power", "резкость", "3")], V, "1>1", "pow(1.0 - clamp(dot(at.normal, at.view), 0.0, 1.0), max($power, 0.01))"),
    k("bump", "Рельеф из числа", "Узоры", &[("height", "высота", "0"), ("power", "сила", "0.05")], V, "11>3", "forge_bump(at, $height * $power)"),
    k("rainbow", "Радуга", "Узоры", &[("a", "a", "0")], V, "1>3", "0.5 + 0.5 * cos(6.2831853 * ($a + vec3<f32>(0.0, 0.33, 0.67)))"),
    k("code", "Своя формула", "Узоры", &[("text", "WGSL", "\"a * 0.5\""), ("a", "a", "vec(0, 0, 0)"), ("b", "b", "vec(0, 0, 0)")], V, "t33>3", "$raw"),
];

pub fn kind(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.id == id)
}
pub fn is(file: &str) -> bool {
    file.ends_with(".shader.json")
}

/// Общие для всех графов функции. Своя реализация, без чужого кода.
const LIBRARY: &str = include_str!("visual_shader.wgsl");

/// Настройки шейдера по порядку их мест в памяти: имя и начальное значение.
pub fn params(g: &Value) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = vec![];
    for n in g["nodes"].as_array().into_iter().flatten() {
        let (name, by) = match n["kind"].as_str() { Some("param") => ("число", json!(1.0)), Some("tint") => ("цвет", json!("#4C9AFF")), _ => continue };
        let name = n["values"]["name"].as_str().unwrap_or(name);
        if !out.iter().any(|p| p.0 == name) { out.push((name.into(), n["values"].get("value").cloned().unwrap_or(by))) }
    }
    out
}
/// Значения материала, расставленные по местам графа. Чего в материале нет, берётся из графа.
pub fn fill(g: &Value, own: &Value) -> Value {
    Value::Object(params(g).into_iter().map(|(k, v)| { let v = own.get(&k).cloned().unwrap_or(v); (k, v) }).collect::<Map<_, _>>())
}

fn float(v: f64) -> String {
    let v = v as f32;
    // Буква f обязательна: без неё число «без типа», и часть переводчиков шейдеров на нём спотыкается.
    if v.is_finite() { format!("{v:?}f") } else { "0.0f".into() }
}
fn numbers(list: &[f64]) -> (String, u8) {
    match list {
        [] => ("0.0f".into(), 1),
        [a] => (float(*a), 1),
        l => { let l = &l[..l.len().min(4)]; (format!("vec{}<f32>({})", l.len(), l.iter().map(|x| float(*x)).collect::<Vec<_>>().join(", ")), l.len() as u8) }
    }
}
fn color(s: &str) -> (String, u8) {
    let c = crate::registry::to_color(&json!(s)).to_linear();
    numbers(&[c.red as f64, c.green as f64, c.blue as f64])
}
/// Значение поля узла. В шейдер попадают только числа: текст из файла кодом не станет.
fn literal(v: Option<&Value>, by: &str) -> (String, u8) {
    match v {
        Some(Value::Number(n)) => numbers(&[n.as_f64().unwrap_or(0.0)]),
        Some(Value::Bool(b)) => numbers(&[*b as u8 as f64]),
        Some(Value::Array(a)) => numbers(&a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect::<Vec<_>>()),
        Some(Value::String(s)) if s.starts_with('#') => color(s),
        _ => match (by.strip_prefix("color("), by.strip_prefix("vec(")) {
            (Some(c), _) => color(c.trim_end_matches(')')),
            (_, Some(l)) => numbers(&l.trim_end_matches(')').split(',').filter_map(|x| x.trim().parse().ok()).collect::<Vec<_>>()),
            _ => numbers(&[by.parse().unwrap_or(0.0)]),
        },
    }
}
/// Приводит к нужной ширине: число размножается, лишнее отбрасывается, недостающее дополняется нулями, прозрачность единицей.
fn cast(e: &str, from: u8, to: u8) -> String {
    match (from, to) {
        (a, b) if a == b => e.into(),
        (1, n) => format!("vec{n}<f32>({e})"),
        (_, 1) => format!("({e}).x"),
        (3 | 4, 2) => format!("({e}).xy"),
        (4, 3) => format!("({e}).xyz"),
        (2, 3) => format!("vec3<f32>({e}, 0.0)"),
        (2, _) => format!("vec4<f32>({e}, 0.0, 1.0)"),
        _ => format!("vec4<f32>({e}, 1.0)"),
    }
}
fn type_name(n: u8) -> String {
    if n == 1 { "f32".into() } else { format!("vec{n}<f32>") }
}

struct Build<'a> {
    nodes: HashMap<&'a str, &'a Value>,
    links: HashMap<(&'a str, &'a str), (&'a str, &'a str)>,
    params: Vec<(String, Value)>,
    /// Узел → имя переменной и её ширина. Каждый узел считается один раз, сколько бы связей из него ни шло.
    done: HashMap<&'a str, (String, u8)>,
    code: String,
}
impl<'a> Build<'a> {
    fn input(&mut self, id: &'a str, port: (&'static str, &'static str, &'static str), path: &mut HashSet<&'a str>) -> Result<(String, u8), String> {
        if let Some((from, out)) = self.links.get(&(id, port.0)).copied() {
            let (name, n) = self.node(from, path)?;
            return Ok(match out { "value" => (name, n), "rgb" => (format!("{name}.xyz"), 3), o if ["x", "y", "z", "a"].contains(&o) => (format!("{name}.{o}"), 1), o => return Err(format!("у узла «{from}» нет выхода «{o}»")) });
        }
        // «?»: если не соединено, берётся то, чего обычно и ждут.
        if port.2 == "?" { return Ok(match port.0 { "uv" => ("at.uv".into(), 2), "normal" => ("at.normal".into(), 3), _ => ("at.position".into(), 3) }) }
        Ok(literal(self.nodes[id]["values"].get(port.0), port.2))
    }
    fn node(&mut self, id: &'a str, path: &mut HashSet<&'a str>) -> Result<(String, u8), String> {
        if let Some(d) = self.done.get(id) { return Ok(d.clone()) }
        let node = *self.nodes.get(id).ok_or(format!("узла «{id}» нет"))?;
        let k = kind(node["kind"].as_str().unwrap_or("")).ok_or(format!("узел «{id}»: неизвестный вид"))?;
        if k.outs.is_empty() { return Err(format!("из узла «{}» ничего не выходит", k.title)) }
        if path.len() > 200 || !path.insert(id) { return Err(format!("связи ходят по кругу через «{}»", k.title)) }
        let (types, out) = k.types.split_once('>').unwrap();
        let mut got = vec![];
        for (port, t) in k.ins.iter().zip(types.chars()) { if t != 't' { got.push((port.0, self.input(id, *port, path)?, t)) } }
        path.remove(id);
        let wide = got.iter().filter(|g| g.2 == '*').map(|g| g.1.1).max().unwrap_or(1);
        let width = |t: char| if t == '*' { wide } else { t as u8 - b'0' };
        let n = width(out.chars().next().unwrap());
        let mut code = k.code.to_string();
        if k.id == "code" {
            code = format!("forge_own_{}({}, {}, at)", self.done.len(), cast(&got[0].1.0, got[0].1.1, 3), cast(&got[1].1.0, got[1].1.1, 3));
        } else if types.starts_with('t') {
            let name = node["values"]["name"].as_str().unwrap_or(k.ins[0].2.trim_matches('"'));
            let i = self.params.iter().position(|p| p.0 == name).filter(|i| *i < 16).ok_or("настроек больше шестнадцати")?;
            code = code.replace("$param", &format!("params.p[{i}]"));
        }
        // Длинные имена раньше коротких: иначе $a испортит $angle. Метки не дают подставить внутрь подставленного.
        got.sort_by_key(|g| std::cmp::Reverse(g.0.len()));
        for (i, g) in got.iter().enumerate() { code = code.replace(&format!("${}", g.0), &format!("\u{1}{i}\u{2}")) }
        for (i, g) in got.iter().enumerate() { code = code.replace(&format!("\u{1}{i}\u{2}"), &format!("({})", cast(&g.1.0, g.1.1, width(g.2)))) }
        let name = format!("v{}", self.done.len());
        self.code += &format!("    let {name}: {} = {code};\n", type_name(n));
        self.done.insert(id, (name.clone(), n));
        Ok((name, n))
    }
}

/// Счётная часть шейдера: обычный WGSL без единой ссылки на движок. Её проверяют тесты для всех видеокарт сразу.
pub fn body(g: &Value) -> Result<(String, bool), String> {
    let empty = vec![];
    let mut b = Build { nodes: HashMap::new(), links: HashMap::new(), params: params(g), done: HashMap::new(), code: String::new() };
    let nodes = g["nodes"].as_array().unwrap_or(&empty);
    for n in nodes { b.nodes.insert(n["id"].as_str().ok_or("узел без id")?, n); }
    for l in g["links"].as_array().unwrap_or(&empty) {
        let s = |i: usize| l[i].as_str().ok_or("связь с ошибкой");
        b.links.insert((s(2)?, s(3)?), (s(0)?, s(1)?));
    }
    let end = nodes.iter().filter(|n| matches!(n["kind"].as_str(), Some("surface" | "plain"))).collect::<Vec<_>>();
    let [end] = end[..] else { return Err(if end.is_empty() { "нет узла «Поверхность со светом» или «Просто цвет»".into() } else { "узел результата должен быть один".into() }) };
    let (id, lit) = (end["id"].as_str().unwrap(), end["kind"] == "surface");
    let k = kind(end["kind"].as_str().unwrap()).unwrap();
    let mut set = String::new();
    for (port, t) in k.ins.iter().zip(k.types.chars()) {
        let (e, n) = b.input(id, *port, &mut HashSet::from([id]))?;
        set += &format!("    out.{} = {};\n", port.0, cast(&e, n, t as u8 - b'0'));
    }
    // Свои формулы: каждая отдельной функцией, чтобы ошибка была видна по имени.
    let mut own = String::new();
    for n in nodes.iter().filter(|n| n["kind"] == "code") {
        let Some((name, _)) = b.done.get(n["id"].as_str().unwrap()) else { continue };
        let text = n["values"]["text"].as_str().unwrap_or("a * 0.5");
        if text.contains([';', '{', '}', '@']) { return Err("своя формула: одно выражение без ; и скобок { }".into()) }
        own += &format!("fn forge_own_{}(a: vec3<f32>, b: vec3<f32>, at: Point) -> vec3<f32> {{ return vec3<f32>({text}); }}\n", &name[1..]);
    }
    Ok((format!("{LIBRARY}\n{own}\nfn forge_surface(at: Point) -> Surface {{\n    var out: Surface;\n{}{set}    return out;\n}}\n", b.code), lit))
}

/// Готовый шейдер для движка.
pub fn to_wesl(g: &Value) -> Result<String, String> {
    let (body, lit) = body(g)?;
    let head = "import bevy_pbr::render::{forward_io::VertexOutput, mesh_view_bindings::{globals, view}, pbr_fragment::pbr_input_from_vertex_output, pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing}};\n\nstruct Params { p: array<vec4<f32>, 16> }\n@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: Params;\n@group(constants::MATERIAL_BIND_GROUP) @binding(1) var picture: texture_2d<f32>;\n@group(constants::MATERIAL_BIND_GROUP) @binding(2) var picture_sampler: sampler;\n";
    let start = "\n@fragment\nfn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {\n    var pbr = pbr_input_from_vertex_output(in, front, true);\n    var at: Point;\n    at.position = in.world_position.xyz;\n    at.normal = normalize(pbr.world_normal);\n    at.view = pbr.V;\n    at.time = globals.time;\n    @if(VERTEX_UVS_A)\n    at.uv = in.uv;\n    let s = forge_surface(at);\n";
    let end = if lit {
        "    pbr.material.base_color = vec4<f32>(s.color, s.alpha);\n    pbr.material.metallic = clamp(s.metallic, 0.0, 1.0);\n    pbr.material.perceptual_roughness = clamp(s.roughness, 0.045, 1.0);\n    pbr.material.emissive = vec4<f32>(s.glow * 4.0, 0.0);\n    pbr.material.flags = 2u << 29u;\n    pbr.N = normalize(s.normal);\n    let lit = apply_pbr_lighting(pbr);\n    return main_pass_post_lighting_processing(pbr, vec4<f32>(lit.rgb, s.alpha));\n}\n"
    } else {
        "    return vec4<f32>(s.color, s.alpha);\n}\n"
    };
    Ok(format!("{head}\n{body}{start}{end}"))
}

/// Чего нельзя собрать, то видно сразу: ровный пурпурный цвет.
pub const BROKEN: &str = "@fragment\nfn fragment() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.0, 1.0, 1.0); }\n";

pub mod load {
    use super::*;
    use bevy::asset::{AssetLoader, LoadContext, io::Reader};
    use bevy::prelude::*;

    /// Файл *.shader.json открывается движком как шейдер: замена на ходу и сборка игры работают сами.
    #[derive(Default, TypePath)]
    pub struct Loader;
    impl AssetLoader for Loader {
        type Asset = Shader;
        type Settings = ();
        type Error = std::io::Error;
        async fn load(&self, reader: &mut dyn Reader, _: &(), c: &mut LoadContext<'_>) -> Result<Shader, std::io::Error> {
            let mut bytes = vec![];
            reader.read_to_end(&mut bytes).await?;
            let file = c.path().to_string();
            let g = String::from_utf8(bytes).map_err(|e| e.to_string()).and_then(|t| forge_core::Doc::parse(t).map_err(|e| e.to_string())).map(|d| d.to_value());
            Ok(shader(&file, g))
        }
        fn extensions(&self) -> &[&str] {
            &["shader.json"]
        }
    }
    fn shader(file: &str, g: Result<Value, String>) -> Shader {
        let text = g.and_then(|g| to_wesl(&g)).unwrap_or_else(|e| { crate::log::push("error", file, e); BROKEN.into() });
        Shader::from_wesl(text, file.replace('\\', "/"))
    }
    /// Графы, которые правят прямо сейчас: их настройки важнее записанных на диск.
    #[derive(Resource, Default)]
    pub struct Drafts(pub HashMap<String, Value>);
    pub fn graph(w: &World, file: &str) -> Option<Value> {
        w.get_resource::<Drafts>().and_then(|d| d.0.get(file).cloned()).or_else(|| crate::level::read(&w.resource::<crate::Game>().root, file))
    }
    /// Показывает ещё не сохранённый граф всем, кто этим шейдером уже нарисован.
    pub fn show(w: &mut World, file: &str, g: &Value) {
        let Some(h) = w.get_resource::<AssetServer>().and_then(|s| s.get_handle::<Shader>(file.to_string())) else { return };
        if to_wesl(g).is_err() { return }
        let _ = w.resource_mut::<Assets<Shader>>().insert(h.id(), shader(file, Ok(g.clone())));
        w.get_resource_or_init::<Drafts>().0.insert(file.into(), g.clone());
        // Начальные значения настроек могли измениться: раскладываем их заново.
        let mut all = w.query::<(Entity, &crate::level::Parts)>();
        let list: Vec<_> = all.iter(w).flat_map(|(e, p)| p.0.iter().filter(|(_, v)| v["shader"] == file).map(move |(id, v)| (e, id.clone(), v.clone()))).collect();
        for (e, id, v) in list { let _ = crate::level::put(w, e, &id, v); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use naga::valid::{Capabilities, ValidationFlags, Validator};

    /// Собирает счётную часть так, как её увидела бы видеокарта: через проверку и перевод на языки всех систем.
    fn translate(g: &Value) -> [String; 2] {
        let (code, _) = body(g).unwrap_or_else(|e| panic!("{e}\n{g}"));
        let text = format!("struct Params {{ p: array<vec4<f32>, 16> }}\n@group(3) @binding(0) var<uniform> params: Params;\n@group(3) @binding(1) var picture: texture_2d<f32>;\n@group(3) @binding(2) var picture_sampler: sampler;\n{code}\n@fragment\nfn main(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>) -> @location(0) vec4<f32> {{\n    let s = forge_surface(Point(p, normalize(p), normalize(p), uv, p.x));\n    return vec4<f32>(s.color + s.glow + s.normal, s.alpha + s.metallic + s.roughness);\n}}");
        let m = naga::front::wgsl::parse_str(&text).unwrap_or_else(|e| panic!("{}\n{text}", e.emit_to_string(&text)));
        let info = Validator::new(ValidationFlags::all(), Capabilities::empty()).validate(&m).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
        let msl = naga::back::msl::write_string(&m, &info, &naga::back::msl::Options { fake_missing_bindings: true, ..Default::default() }, &Default::default()).unwrap().0;
        let mut hlsl = String::new();
        naga::back::hlsl::Writer::new(&mut hlsl, &naga::back::hlsl::Options { fake_missing_bindings: true, ..Default::default() }, &Default::default()).write(&m, &info, None).unwrap();
        naga::back::spv::write_vec(&m, &info, &Default::default(), None).unwrap();
        [msl, hlsl]
    }

    #[test]
    fn every_block_works_on_vulkan_directx_and_metal() {
        for k in KINDS.iter().filter(|k| !k.outs.is_empty()) {
            for o in k.outs {
                let g = json!({ "nodes": [{ "id": "n", "kind": k.id }, { "id": "o", "kind": "surface" }], "links": [["n", o.0, "o", "color"], ["n", o.0, "o", "roughness"], ["n", o.0, "o", "normal"]] });
                let [msl, hlsl] = translate(&g);
                assert!(msl.contains("fragment") && hlsl.contains("SV_Target"), "{}", k.id);
            }
        }
    }
    #[test]
    fn widths_fit_each_other_and_a_node_is_counted_once() {
        let g = json!({ "nodes": [{ "id": "u", "kind": "uv" }, { "id": "c", "kind": "color" }, { "id": "m", "kind": "mul", "values": { "b": 3 } }, { "id": "a", "kind": "add" }, { "id": "o", "kind": "plain" }],
            "links": [["u", "value", "m", "a"], ["m", "value", "a", "a"], ["c", "value", "a", "b"], ["a", "value", "o", "color"], ["m", "value", "o", "alpha"]] });
        let code = body(&g).unwrap().0;
        assert_eq!(code.matches("at.uv").count(), 1, "{code}");
        assert!(code.contains(": vec2<f32> = ") && code.contains(", 0.0)"), "{code}");
        translate(&g);
    }
    #[test]
    fn mistakes_are_named_and_text_is_not_code() {
        let e = |g: Value| body(&g).unwrap_err();
        assert!(e(json!({ "nodes": [] })).contains("нет узла"));
        assert!(e(json!({ "nodes": [{ "id": "a", "kind": "add" }, { "id": "o", "kind": "plain" }], "links": [["a", "value", "a", "a"], ["a", "value", "o", "color"]] })).contains("по кругу"));
        assert!(e(json!({ "nodes": [{ "id": "a", "kind": "code", "values": { "text": "a; discard" } }, { "id": "o", "kind": "plain" }], "links": [["a", "value", "o", "color"]] })).contains("одно выражение"));
        let sly = json!({ "nodes": [{ "id": "n", "kind": "number", "values": { "value": "1.0); discard; (" } }, { "id": "o", "kind": "plain" }], "links": [["n", "value", "o", "alpha"]] });
        assert!(!body(&sly).unwrap().0.contains("discard"));
    }
    #[test]
    fn settings_keep_their_places() {
        let g = json!({ "nodes": [{ "id": "a", "kind": "param", "values": { "name": "сила", "value": 2 } }, { "id": "b", "kind": "tint", "values": { "name": "пламя" } }, { "id": "o", "kind": "plain" }], "links": [["b", "value", "o", "color"], ["a", "value", "o", "alpha"]] });
        assert_eq!(fill(&g, &json!({ "пламя": "#FF0000", "лишнее": 1 })), json!({ "сила": 2, "пламя": "#FF0000" }));
        let code = body(&g).unwrap().0;
        assert!(code.contains("params.p[1].xyz") && code.contains("params.p[0].x"), "{code}");
    }
}
