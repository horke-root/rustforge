//! Кто сколько заработал за активную минуту. Возврат вложенного здесь не доход.
//! Зеркало engine/Forge.Economy (Diary.cs, Analysis.cs): формулы и числа одни, это держат tests/cases.json.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Меняется вместе с формулами: отчёты разных версий сравнивать нельзя.
pub const VERSION: u32 = 1;
const DAY: f64 = 86400.0;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role { Earn, Reward, Sale, Upkeep, Capital, Progress, Convert, Exchange }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    pub player: String,
    pub day: i64,
    pub minutes: BTreeMap<String, f64>,
    pub income: f64,
    pub cost: f64,
    pub upkeep: f64,
    pub progress: f64,
    pub unknown: f64,
    pub made: BTreeMap<String, f64>,
    pub burnt: BTreeMap<String, f64>,
}
impl Day {
    pub fn active(&self) -> f64 {
        self.minutes.values().sum()
    }
    pub fn net(&self) -> f64 {
        self.income - self.cost - self.upkeep
    }
    fn game(&mut self, reason: &str, n: f64) {
        *(if n > 0.0 { &mut self.made } else { &mut self.burnt }).entry(reason.into()).or_default() += n.abs()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Diary {
    pub money: String,
    pub roles: BTreeMap<String, Role>,
    pub days: BTreeMap<(String, i64), Day>,
    basis: BTreeMap<(String, String), (f64, f64)>,
    pocket: BTreeMap<String, f64>,
    pub strange: BTreeSet<String>,
    pub today: i64,
}
const KEEP: i64 = 14;

impl Diary {
    pub fn new(money: &str) -> Diary {
        Diary { money: money.into(), ..Default::default() }
    }
    pub fn now(&mut self, time: f64) {
        let d = (time / DAY).floor() as i64;
        if d != self.today { self.today = d; self.days.retain(|k, _| k.1 > d - KEEP) }
    }
    fn of(&mut self, p: &str) -> &mut Day {
        let day = self.today;
        self.days.entry((p.into(), day)).or_insert_with(|| Day { player: p.into(), day, ..Default::default() })
    }
    fn role(&mut self, reason: &str) -> Role {
        if let Some(r) = self.roles.get(reason) { return *r }
        if self.strange.len() < 100 { self.strange.insert(reason.into()); }
        Role::Exchange
    }
    pub fn active(&mut self, p: &str, act: &str, seconds: f64) {
        *self.of(p).minutes.entry(act.into()).or_default() += seconds / 60.0
    }
    /// Деньги или вещи появились у игрока или пропали, взамен он ничего не получил.
    pub fn moved(&mut self, p: &str, asset: &str, reason: &str, n: f64) {
        let role = self.role(reason);
        if asset == self.money {
            let d = self.of(p);
            d.game(reason, n);
            match role {
                Role::Earn | Role::Reward | Role::Sale => d.income += n,
                Role::Upkeep => d.upkeep -= n,
                Role::Progress | Role::Capital => d.progress -= n,
                _ => {}
            }
        } else if n > 0.0 {
            // Подарок пришёл без цены: пусть при продаже это будет видно.
            if role == Role::Exchange { return }
            let cost = if role == Role::Convert { self.pocket.remove(p).unwrap_or(0.0) } else { 0.0 };
            self.put(p, asset, n, cost);
        } else {
            let (_, spent) = self.take(p, asset, -n);
            match role { Role::Convert => *self.pocket.entry(p.into()).or_default() += spent, Role::Upkeep => self.of(p).cost += spent, _ => self.of(p).progress += spent }
        }
    }
    /// Сделка: вещь в одну сторону, деньги в другую. by_game: вторая сторона сама игра, деньги созданы или уничтожены.
    pub fn deal(&mut self, p: &str, asset: &str, n: f64, sum: f64, reason: &str, by_game: bool) {
        if n == 0.0 { return }
        self.role(reason);
        if by_game { self.of(p).game(reason, if n > 0.0 { -sum } else { sum }) }
        if n > 0.0 { return self.put(p, asset, n, sum) }
        let (known, cost) = self.take(p, asset, -n);
        let part = sum * known / -n;
        let d = self.of(p);
        d.income += part;
        d.cost += cost;
        d.unknown += sum - part;
    }
    /// Вложение в вещь, которая уже есть: ремонт или улучшение перед продажей.
    pub fn improve(&mut self, p: &str, asset: &str, sum: f64, reason: &str) {
        self.role(reason);
        self.of(p).game(reason, -sum);
        match self.basis.get_mut(&(p.to_string(), asset.to_string())) { Some(b) if b.0 > 0.0 => b.1 += sum, _ => self.of(p).upkeep += sum }
    }
    fn put(&mut self, p: &str, a: &str, n: f64, cost: f64) {
        let b = self.basis.entry((p.into(), a.into())).or_default();
        b.0 += n;
        b.1 += cost;
    }
    fn take(&mut self, p: &str, a: &str, n: f64) -> (f64, f64) {
        let k = (p.to_string(), a.to_string());
        let Some(b) = self.basis.get_mut(&k) else { return (0.0, 0.0) };
        let known = n.min(b.0);
        let cost = if b.0 > 0.0 { b.1 * known / b.0 } else { 0.0 };
        *b = (b.0 - known, b.1 - cost);
        if b.0 < 1e-9 { self.basis.remove(&k); }
        (known, cost)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Style {
    pub id: String,
    pub title: String,
    pub acts: Vec<String>,
    #[serde(default = "half")]
    pub share: f64,
}
fn half() -> f64 {
    0.5
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Rules {
    pub styles: Vec<Style>,
    pub low: f64,
    pub high: f64,
    pub min_players: usize,
    pub min_minutes: f64,
    pub days: i64,
    pub tap: f64,
    pub source: f64,
    pub odd: f64,
    pub odd_group: usize,
}
impl Default for Rules {
    fn default() -> Self {
        Rules { styles: vec![], low: 0.8, high: 1.25, min_players: 5, min_minutes: 5.0, days: 7, tap: 1.3, source: 0.6, odd: 5.0, odd_group: 8 }
    }
}

pub fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    match v.len() { 0 => 0.0, n if n % 2 == 1 => v[n / 2], n => (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}
/// Во сколько раз поправить число за один раз: чем меньше данных, тем осторожнее, меньше 4% не трогаем.
pub fn step(target: f64, fact: f64, n: usize, low: f64, high: f64) -> f64 {
    if target <= 0.0 || fact <= 0.0 || n == 0 { return 1.0 }
    let k = (target / fact).powf(n as f64 / (n as f64 + 40.0));
    if (k - 1.0).abs() < 0.04 { 1.0 } else { k.clamp(low, high) }
}
/// Стиль по долям времени, а не по доходу: доход и есть то, что сравнивают.
pub fn style_of<'a>(minutes: &BTreeMap<String, f64>, styles: &'a [Style]) -> &'a str {
    let all: f64 = minutes.values().sum();
    styles.iter().find(|s| all > 0.0 && s.acts.iter().filter_map(|a| minutes.get(a)).sum::<f64>() / all >= s.share).map_or("mixed", |s| &s.id)
}

/// whole: брать и неполный сегодняшний день. Без него живой мир судят только по законченным дням.
pub fn look(all: &[Day], today: i64, r: &Rules, strange: &BTreeSet<String>, whole: bool) -> Value {
    let round = |v: f64, n: i32| { let k = 10f64.powi(n); (v * k).round() / k };
    let full = !whole && all.iter().any(|d| d.day < today);
    let to = if full { today - 1 } else { today };
    let days: Vec<&Day> = all.iter().filter(|d| d.day <= to && (whole || d.day > to - r.days)).collect();
    let mut who: BTreeMap<&str, (BTreeMap<String, f64>, f64)> = BTreeMap::new();
    for d in &days { let w = who.entry(&d.player).or_default(); w.1 += d.net(); for (a, m) in &d.minutes { *w.0.entry(a.clone()).or_default() += m } }
    // Игрок, его минуты, доход за минуту, стиль.
    let players: Vec<(&str, f64, f64, &str)> = who.iter().map(|(p, (m, net))| { let a: f64 = m.values().sum(); (*p, a, if a > 0.0 { net / a } else { 0.0 }, style_of(m, &r.styles)) }).filter(|p| p.1 >= r.min_minutes).collect();
    let ids: BTreeSet<&str> = players.iter().map(|p| p.3).collect();
    let mut groups: Vec<(&str, usize, f64, f64)> = ids.iter().map(|id| { let g: Vec<_> = players.iter().filter(|p| p.3 == *id).collect(); (*id, g.len(), median(g.iter().map(|p| p.2).collect()), median(g.iter().map(|p| p.1).collect())) }).collect();
    let place = |id: &str| r.styles.iter().position(|s| s.id == id).unwrap_or(r.styles.len());
    groups.sort_by(|a, b| b.1.cmp(&a.1).then(place(a.0).cmp(&place(b.0))));
    // Эталон: самый людный стиль, при равенстве тот, что в правилах назван первым.
    let base = groups.iter().find(|g| g.1 >= r.min_players && g.2 > 0.0).copied();
    let title = |id: &str| r.styles.iter().find(|s| s.id == id).map_or("Смешанный", |s| &s.title).to_string();
    let (mut table, mut notes) = (vec![], vec![]);
    let mut say = |level: &str, text: String| notes.push(json!({ "level": level, "text": text }));
    for s in strange { say("bad", format!("У причины «{s}» нет роли, поэтому в заработок она не вошла.")) }
    for g in &groups {
        let index = base.filter(|_| g.1 >= r.min_players).map(|b| g.2 / b.2);
        let verdict = match index { None => "few", Some(_) if base.unwrap().0 == g.0 => "base", Some(i) if i < r.low => "low", Some(i) if i > r.high => "high", _ => "ok" };
        if matches!(verdict, "low" | "high") { say("bad", format!("«{}»: доход за минуту {:.2} от «{}». Коридор: от {} до {}.", title(g.0), index.unwrap(), title(base.unwrap().0), r.low, r.high)) }
        table.push(json!({ "id": g.0, "title": title(g.0), "players": g.1, "net": round(g.2, 2), "minutes": round(g.3, 1), "index": index.map(|i| round(i, 2)), "verdict": verdict }));
        if g.1 >= r.odd_group && g.2 > 0.0 { for p in players.iter().filter(|p| p.3 == g.0 && p.2 > g.2 * r.odd) { say("warn", format!("Игрок {}: за минуту в {:.1} раза больше, чем обычно в стиле «{}». Проверьте, нет ли лазейки.", p.0, p.2 / g.2, title(g.0))) } }
    }
    let mut made: BTreeMap<&str, f64> = BTreeMap::new();
    for (k, v) in days.iter().flat_map(|d| &d.made) { *made.entry(k).or_default() += v }
    let (income, burnt): (f64, f64) = (made.values().sum(), days.iter().flat_map(|d| d.burnt.values()).sum());
    let (known, unknown): (f64, f64) = days.iter().fold((0.0, 0.0), |s, d| (s.0 + d.income, s.1 + d.unknown));
    let lost = if known + unknown > 0.0 { unknown / (known + unknown) } else { 0.0 };
    if burnt > 0.0 && income / burnt > r.tap { say("bad", format!("Денег создаётся в {:.2} раза больше, чем тратится. Больше {} это инфляция.", income / burnt, r.tap)) }
    if let Some((k, v)) = made.iter().max_by(|a, b| a.1.total_cmp(b.1)) && v / income > r.source { say("warn", format!("{:.0}% денег даёт одна причина: {k}. Остальные способы заработать почти не нужны.", v / income * 100.0)) }
    if lost > 0.02 { say("warn", format!("{:.0}% выручки за вещи, цена которых неизвестна. В заработок она не вошла.", lost * 100.0)) }
    json!({ "version": VERSION, "from": days.iter().map(|d| d.day).min().unwrap_or(today), "to": to, "full": full || whole, "players": players.len(), "net": if players.is_empty() { Value::Null } else { json!(round(median(players.iter().map(|p| p.2).collect()), 2)) }, "unknown": round(lost, 4), "tap": if burnt > 0.0 { json!(round(income / burnt, 2)) } else { Value::Null }, "styles": table, "notes": notes })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(d: &mut Diary, p: &str, steps: &Value) {
        for s in steps.as_array().unwrap() {
            let (t, n) = (|i: usize| s[i].as_str().unwrap(), |i: usize| s[i].as_f64().unwrap());
            match t(0) {
                "active" => d.active(p, t(1), n(2) * 60.0),
                "move" => d.moved(p, t(1), t(2), n(3)),
                "deal" => d.deal(p, t(1), n(2), n(3), t(4), true),
                "improve" => d.improve(p, t(1), n(2), t(3)),
                x => panic!("{x}"),
            }
        }
    }
    #[test]
    fn control_cases_give_the_same_numbers() {
        let c: Value = serde_json::from_str(include_str!("../tests/cases.json")).unwrap();
        let rules: Rules = serde_json::from_value(c["rules"].clone()).unwrap();
        let mut d = Diary { money: "coins".into(), roles: serde_json::from_value(c["roles"].clone()).unwrap(), ..Default::default() };
        for p in c["players"].as_array().unwrap() {
            let name = p["name"].as_str().unwrap();
            run(&mut d, name, &p["do"]);
            let x = &d.days[&(name.to_string(), 0)];
            assert!((x.net() / x.active() - p["net"].as_f64().unwrap()).abs() < 0.001, "{name}: {x:?}");
            assert_eq!(x.unknown, p["unknown"].as_f64().unwrap_or(0.0), "{name}");
            assert_eq!(style_of(&x.minutes, &rules.styles), p["style"].as_str().unwrap(), "{name}");
        }
        assert!(d.strange.is_empty());
        run(&mut d, "я", &c["strange"]["do"]);
        assert!(d.strange.contains(c["strange"]["reason"].as_str().unwrap()));
        for s in c["steps"].as_array().unwrap() { let n = |i: usize| s[i].as_f64().unwrap(); assert!((step(n(0), n(1), n(2) as usize, 0.8, 1.25) - n(3)).abs() < 0.001, "{s}") }
        for g in c["groups"].as_array().unwrap() {
            let all: Vec<Day> = [("racer", "race"), ("garage", "garage")].iter().flat_map(|(id, act)| g[id].as_array().unwrap().iter().enumerate().map(move |(i, v)| Day { player: format!("{id}{i}"), minutes: [(act.to_string(), 10.0)].into(), income: v.as_f64().unwrap() * 10.0, ..Default::default() })).collect();
            let v = look(&all, 0, &rules, &BTreeSet::new(), false);
            let x = v["styles"].as_array().unwrap().iter().find(|s| s["id"] == "garage").unwrap();
            assert_eq!((&x["index"], &x["verdict"]), (&g["index"], &g["verdict"]), "{v}");
        }
    }
}
