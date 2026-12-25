//! Учёт: каждая монета и вещь появляется и исчезает с названной причиной.
//! Об игре не знает ничего: имена, причины и измерения даёт она сама.
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Чего хочет автор игры. Ноль: не проверять.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Limits {
    /// Рост денег на игрока, процентов в час.
    pub inflation: f64,
    /// Цены в долях от обычной.
    pub low: f64,
    pub high: f64,
}
impl Default for Limits {
    fn default() -> Self {
        Limits { inflation: 10.0, low: 0.5, high: 1.5 }
    }
}
#[derive(Clone, Debug)]
pub struct Knob {
    pub key: String,
    pub value: f64,
    pub default: f64,
    pub min: f64,
    pub max: f64,
}
struct Line {
    title: String,
    group: String,
    now: f64,
    values: Vec<Option<f64>>,
}

pub struct Books {
    /// Главные деньги игры: по ним считается инфляция.
    pub money: String,
    pub limits: Limits,
    flows: BTreeMap<(String, String), (f64, f64)>,
    step: f64,
    at: Vec<f64>,
    lines: Vec<(String, Line)>,
    pub knobs: Vec<Knob>,
    /// Значения, заданные снаружи раньше, чем игра объявила число.
    pub preset: BTreeMap<String, f64>,
}
const SIZE: usize = 480;

impl Books {
    pub fn new(money: &str, step: f64) -> Books {
        Books { money: money.into(), limits: Limits::default(), flows: BTreeMap::new(), step: step.max(0.1), at: vec![], lines: vec![], knobs: vec![], preset: BTreeMap::new() }
    }
    pub fn flow(&mut self, asset: &str, reason: &str, n: f64) -> Result<(), String> {
        if !n.is_finite() { return Err(format!("{asset}: количество не число")) }
        if n == 0.0 { return Ok(()) }
        if self.flows.len() > 4000 { return Err("слишком много причин: в причину не пишут имя игрока или номер вещи".into()) }
        let f = self.flows.entry((asset.into(), reason.into())).or_default();
        if n > 0.0 { f.0 += n } else { f.1 -= n }
        Ok(())
    }
    pub fn net(&self, asset: &str) -> f64 {
        self.flows.iter().filter(|f| f.0.0 == asset).map(|f| f.1.0 - f.1.1).sum()
    }
    /// Текущее значение измерения. В историю оно попадёт со следующей точкой.
    pub fn gauge(&mut self, id: &str, title: &str, group: &str, v: f64) -> Result<(), String> {
        if let Some((_, l)) = self.lines.iter_mut().find(|l| l.0 == id) { l.now = v; return Ok(()) }
        if self.lines.len() >= 500 { return Err("измерений не больше 500".into()) }
        self.lines.push((id.into(), Line { title: title.into(), group: group.into(), now: v, values: vec![None; self.at.len()] }));
        Ok(())
    }
    /// Число, которое автор крутит на ходу. Первый вызов объявляет его.
    pub fn knob(&mut self, key: &str, default: f64, min: f64, max: f64) -> f64 {
        if let Some(k) = self.knobs.iter().find(|k| k.key == key) { return k.value }
        let value = self.preset.get(key).copied().unwrap_or(default).clamp(min.min(max), max.max(min));
        self.knobs.push(Knob { key: key.into(), value, default, min, max });
        value
    }
    pub fn tune(&mut self, key: &str, v: f64) -> Result<(), String> {
        let k = self.knobs.iter_mut().find(|k| k.key == key).ok_or(format!("нет настройки «{key}»"))?;
        if !(v >= k.min && v <= k.max) { return Err(format!("{key}: от {} до {}", k.min, k.max)) }
        k.value = v;
        Ok(())
    }
    /// Время игры в секундах. Точка ставится, когда пора; когда место кончается, остаётся каждая вторая.
    pub fn tick(&mut self, time: f64) {
        if self.at.last().is_some_and(|t| time - t < self.step - 1e-6) { return }
        if self.at.len() >= SIZE {
            fn half<T>(v: &mut Vec<T>) { let mut n = 0; v.retain(|_| { n += 1; n % 2 == 1 }) }
            half(&mut self.at);
            for l in &mut self.lines { half(&mut l.1.values) }
            self.step *= 2.0;
            if time - self.at.last().unwrap() < self.step - 1e-6 { return }
        }
        self.at.push(time);
        for (_, l) in &mut self.lines { l.values.push(l.now.is_finite().then_some((l.now * 1e4).round() / 1e4)) }
    }
    pub fn history(&self) -> Value {
        json!({ "at": self.at.iter().map(|t| (t / 3600.0 * 1e4).round() / 1e4).collect::<Vec<_>>(), "lines": self.lines.iter().map(|(id, l)| json!({ "id": id, "title": l.title, "group": l.group, "values": l.values })).collect::<Vec<_>>() })
    }
    pub fn flows(&self) -> Value {
        self.flows.iter().map(|((a, r), (i, o))| json!({ "asset": a, "title": a, "reason": r, "in": i, "out": o })).collect()
    }
    fn growth(&self, id: &str) -> Option<f64> {
        let l = &self.lines.iter().find(|l| l.0 == id)?.1.values;
        let (a, b) = (l.len() / 2, l.len().checked_sub(1)?);
        if l.len() < 4 { return None }
        let (x, y) = (l[a]?, l[b]?);
        (x > 0.0 && y > 0.0 && self.at[b] > self.at[a]).then(|| ((y / x).powf(3600.0 / (self.at[b] - self.at[a])) - 1.0) * 100.0)
    }
    /// Читает цифры за человека: где экономика ломается и почему.
    pub fn notes(&self) -> Value {
        let mut out: Vec<(u8, String)> = vec![];
        let cash: Vec<_> = self.flows.iter().filter(|f| f.0.0 == self.money).collect();
        let (got, spent): (f64, f64) = cash.iter().fold((0.0, 0.0), |s, f| (s.0 + f.1.0, s.1 + f.1.1));
        if got > 0.0 {
            let top = cash.iter().max_by(|a, b| a.1.0.total_cmp(&b.1.0)).unwrap();
            out.push((if spent < got * 0.5 { 1 } else { 2 }, format!("Из каждых 100 созданных денег игра забирает обратно {:.0}. Главный источник: {} ({:.0}%).", spent / got * 100.0, top.0.1, top.1.0 / got * 100.0)));
        }
        if self.limits.inflation > 0.0 && let Some(g) = self.growth("money.each") { out.push((if g > self.limits.inflation { 0 } else { 2 }, format!("Денег на игрока: {g:+.1}% в час при пределе {}%.", self.limits.inflation))) }
        for (_, l) in self.lines.iter().filter(|l| l.1.group == "Цены") {
            if let Some(Some(v)) = l.values.last() {
                if *v < self.limits.low { out.push((1, format!("{}: цена упала до {:.0}% обычной. Его больше, чем нужно игре.", l.title, v * 100.0))) }
                if *v > self.limits.high { out.push((1, format!("{}: цена выросла до {:.0}% обычной. Не хватает.", l.title, v * 100.0))) }
            }
        }
        let mut goods: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
        for ((a, _), (i, o)) in self.flows.iter().filter(|f| f.0.0 != self.money) { let g = goods.entry(a).or_default(); g.0 += i; g.1 += o; }
        for (a, (i, o)) in goods { if i > 0.0 && o == 0.0 { out.push((1, format!("{a}: получено {i:.0}, а тратить не на что."))) } }
        out.sort_by_key(|n| n.0);
        out.into_iter().map(|(n, t)| { let level = ["bad", "warn", "good"][n as usize]; json!({ "level": level, "text": t }) }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn books_add_up_and_notice_trouble() {
        let mut b = Books::new("золото", 60.0);
        assert_eq!(b.knob("налог", 0.1, 0.0, 1.0), 0.1);
        assert!(b.tune("налог", 5.0).is_err());
        b.tune("налог", 0.3).unwrap();
        assert_eq!(b.knob("налог", 0.1, 0.0, 1.0), 0.3);
        for n in 0..2000 {
            b.flow("золото", "квесты", 10.0).unwrap();
            b.flow("золото", "починка", -1.0).unwrap();
            b.flow("грибы", "сбор", 1.0).unwrap();
            b.gauge("money.each", "На игрока", "Деньги", 100.0 + n as f64 * 9.0).unwrap();
            b.gauge("price.x", "грибы", "Цены", 0.2).unwrap();
            b.tick(n as f64 * 60.0);
        }
        assert_eq!(b.net("золото"), 18000.0);
        assert!((240..=480).contains(&b.at.len()), "{}", b.at.len());
        let t = b.notes().to_string();
        for s in ["квесты", "грибы: получено", "упала до 20%"] { assert!(t.contains(s), "{t}") }
        assert!(b.flow("золото", "дыра", f64::NAN).is_err());
    }
}
