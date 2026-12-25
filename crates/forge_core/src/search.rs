//! Один поиск на всё: файлы, записи, поля, числа, сущности, команды.
//! Понимает «hp>500» и запрос, набранный не в той раскладке.

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct Hit {
    pub score: i32,
    /// data, file, entity, command: по нему редактор решает, что открыть.
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
    pub file: String,
    pub path: String,
}

const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`";
const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбюё";

fn swap(q: &str, from: &str, to: &str) -> String {
    q.chars().map(|c| from.chars().position(|x| x == c).map_or(c, |i| to.chars().nth(i).unwrap())).collect()
}

pub struct Query {
    /// Варианты запроса: как набрано и в другой раскладке. Слова уже в нижнем регистре.
    ways: Vec<Vec<String>>,
    pub compare: Option<(String, char, f64)>,
}

impl Query {
    pub fn new(text: &str) -> Query {
        let low = text.trim().to_lowercase();
        let compare = low.find(['>', '<', '=']).and_then(|i| {
            let (key, rest) = low.split_at(i);
            Some((key.trim().to_string(), rest.chars().next()?, rest[1..].trim().replace(',', ".").parse().ok()?)).filter(|(k, _, _)| !k.is_empty())
        });
        let mut all = vec![low.clone(), swap(&low, EN, RU), swap(&low, RU, EN)];
        all.dedup();
        Query { ways: all.iter().map(|w| w.split_whitespace().map(Into::into).collect()).collect(), compare }
    }
    pub fn is_empty(&self) -> bool {
        self.ways[0].is_empty()
    }
    /// Насколько подходит строка; 0: не подходит. Все слова должны найтись, порядок не важен.
    pub fn score(&self, text: &str) -> i32 {
        let low = text.to_lowercase();
        let best = self.ways.iter().enumerate().map(|(n, words)| {
            let mut sum = 0;
            for w in words {
                let s = word(&low, w);
                if s == 0 {
                    return 0;
                }
                sum += s;
            }
            if words.is_empty() { 0 } else { sum / words.len() as i32 - n as i32 * 5 }
        });
        best.max().unwrap_or(0).max(0)
    }
}

fn word(text: &str, w: &str) -> i32 {
    if let Some(i) = text.find(w) {
        let start = i == 0 || !text[..i].ends_with(char::is_alphanumeric);
        let whole = start && !text[i + w.len()..].starts_with(char::is_alphanumeric);
        // Короткое совпадение целиком важнее, чем кусок длинного текста.
        return 100 + if whole { 40 } else { 0 } + if start { 30 } else { 0 } - (text.len() / 12).min(40) as i32;
    }
    // Буквы по порядку с пропусками: «дфлот» находит «Дежурный по флоту».
    if w.chars().count() < 3 || text.len() > 80 {
        return 0;
    }
    let (mut gaps, mut it) = (0, text.chars());
    for c in w.chars() {
        loop {
            match it.next() {
                Some(x) if x == c => break,
                Some(_) => gaps += 1,
                None => return 0,
            }
        }
    }
    (45 - gaps * 2).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_words_in_any_order_layout_and_with_gaps() {
        assert!(Query::new("корабль добыт").score("Добытчик, корабль") > 0);
        assert!(Query::new("ghtrjhj").score("прекоро") > 0, "не та раскладка");
        assert!(Query::new("ышщз").score("ship") == 0 && Query::new("ыршз").score("ship") > 0);
        assert!(Query::new("hp").score("hp") > Query::new("hp").score("ship park"));
        assert_eq!(Query::new("скорость").score("прочность"), 0);
        assert_eq!(Query::new("hp >= x").compare, None);
        assert_eq!(Query::new("Цена>1,5").compare, Some(("цена".into(), '>', 1.5)));
    }
}
