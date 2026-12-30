//! Разбор запроса и случайный выбор. Без сети, чтобы легко тестировать.

use std::sync::LazyLock;

use frankenstein::rich_message::{
    InputRichBlock, InputRichBlockExpandableBlockQuotation, InputRichBlockList,
    InputRichBlockListItem, InputRichBlockParagraph, InputRichBlockSectionHeading,
    InputRichMessage, RichText, RichTextBold, RichTextObject,
};
use regex::Regex;

static RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:от\s+)?(-?[0-9]+)(?:\s*(?:\.{2,3}|…|[-–—:])\s*|\s+до\s+|\s+)(-?[0-9]+)$")
        .unwrap()
});
static COMMA_PAIR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(-?[0-9]+)\s*,\s*(-?[0-9]+)$").unwrap());
static OR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+или\s+").unwrap());

/// Строка в меню. Результат в title и description не показываем:
/// иначе можно перебирать запросы, пока не выпадет нужное.
pub struct Choice {
    pub id: &'static str,
    pub title: String,
    pub description: String,
    pub message: InputRichMessage,
}

/// Равномерное число от 0 до `max` включительно из генератора операционной системы.
fn random_up_to(max: u128) -> u128 {
    // Маска и повтор вместо остатка от деления: остаток дал бы перекос.
    let mask = u128::MAX.checked_shr(max.leading_zeros()).unwrap_or(0);
    loop {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).expect("генератор случайных чисел ОС недоступен");
        let value = u128::from_ne_bytes(bytes) & mask;
        if value <= max {
            return value;
        }
    }
}

fn random_index(len: usize) -> usize {
    random_up_to(len as u128 - 1) as usize
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn html(html: String) -> InputRichMessage {
    InputRichMessage::builder().html(html).build()
}

fn number(a: i128, b: i128) -> Choice {
    let (low, high) = (a.min(b), a.max(b));
    let value = low.wrapping_add_unsigned(random_up_to(high.abs_diff(low)));
    Choice {
        id: "number",
        title: format!("🎲 Число от {low} до {high}"),
        description: "Нажми, чтобы бросить".into(),
        message: html(format!(
            "<h2>🎲 {value}</h2><footer>от {low} до {high}</footer>"
        )),
    }
}

fn yes_no(question: &str) -> Choice {
    let answer = ["✅ Да", "❌ Нет"][random_index(2)];
    let (description, quote) = if question.is_empty() {
        ("Нажми, чтобы узнать ответ".into(), String::new())
    } else {
        (
            question.into(),
            format!("<blockquote>{}</blockquote>", escape(question)),
        )
    };
    Choice {
        id: "yesno",
        title: "🪙 Да или нет".into(),
        description,
        message: html(format!("{quote}<h2>{answer}</h2>")),
    }
}

fn pick(items: &[&str]) -> Choice {
    let count = items.len();
    let winner = random_index(count);
    let noun = if count % 10 == 1 && count % 100 != 11 {
        "варианта"
    } else {
        "вариантов"
    };
    let numbered = items
        .iter()
        .enumerate()
        .map(|(i, &item)| {
            let text = if i == winner {
                RichText::Object(RichTextObject::Bold(
                    RichTextBold::builder().text(RichText::from(item)).build(),
                ))
            } else {
                RichText::from(item)
            };
            InputRichBlockListItem::builder()
                .blocks(vec![InputRichBlock::Paragraph(
                    InputRichBlockParagraph::builder().text(text).build(),
                )])
                .value(i as i32 + 1)
                .type_field("1")
                .build()
        })
        .collect();
    let heading = InputRichBlockSectionHeading::builder()
        .text(format!("🎯 {}", items[winner]).into())
        .size(2)
        .build();
    // Длинную цитату Telegram сворачивает сам.
    let quote = InputRichBlockExpandableBlockQuotation::builder()
        .blocks(vec![InputRichBlock::List(
            InputRichBlockList::builder().items(numbered).build(),
        )])
        .credit(format!("Выбрано из {count} {noun}").into())
        .build();
    Choice {
        id: "pick",
        title: format!("🎯 Выбрать из списка ({count})"),
        description: items.join(", "),
        message: InputRichMessage::builder()
            .blocks(vec![
                InputRichBlock::Heading(heading),
                InputRichBlock::ExpandableBlockquote(quote),
            ])
            .build(),
    }
}

fn split_items(query: &str) -> Vec<&str> {
    let separators = [',', ';', '\n'];
    let parts: Vec<&str> = if query.contains(separators) {
        query.split(separators).collect()
    } else {
        OR.split(query.trim_end_matches('?')).collect()
    };
    parts
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

fn parse_pair(pattern: &Regex, query: &str) -> Option<(i128, i128)> {
    let found = pattern.captures(query)?;
    Some((found[1].parse().ok()?, found[2].parse().ok()?))
}

/// Что показать в меню на такой запрос.
pub fn choices(query: &str) -> Vec<Choice> {
    let query = query.trim();
    if query.is_empty() {
        return vec![number(1, 100), yes_no("")];
    }
    if query.bytes().all(|b| b.is_ascii_digit())
        && let Ok(high) = query.parse()
    {
        return vec![number(1, high)];
    }
    if let Some((a, b)) = parse_pair(&RANGE, query) {
        return vec![number(a, b)];
    }

    let items = split_items(query);
    if items.len() > 1 {
        let mut result = vec![pick(&items)];
        // «1, 100» может быть и диапазоном
        if let Some((a, b)) = parse_pair(&COMMA_PAIR, query) {
            result.push(number(a, b));
        }
        return result;
    }

    let mut result = vec![yes_no(query)];
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.len() > 1 && !query.ends_with('?') {
        result.push(pick(&words));
    }
    result
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::{Value, json};

    use super::*;

    fn message(choice: &Choice) -> Value {
        serde_json::to_value(&choice.message).unwrap()
    }

    fn html_of(choice: &Choice) -> String {
        message(choice)["html"].as_str().unwrap().to_owned()
    }

    /// Победитель и все варианты из сообщения о выборе.
    fn parse_pick(choice: &Choice) -> (String, Vec<String>) {
        let message = message(choice);
        let head = message["blocks"][0]["text"].as_str().unwrap();
        let head = head.strip_prefix("🎯 ").unwrap().to_owned();
        let mut items = Vec::new();
        let mut marked = Vec::new();
        let rows = &message["blocks"][1]["blocks"][0]["items"];
        for (i, row) in rows.as_array().unwrap().iter().enumerate() {
            assert_eq!(row["value"], i + 1);
            let text = &row["blocks"][0]["text"];
            if text.is_object() {
                assert_eq!(text["type"], "bold");
                marked.push(text["text"].as_str().unwrap().to_owned());
            }
            let text = text.as_str().or(text["text"].as_str()).unwrap();
            items.push(text.to_owned());
        }
        assert_eq!(marked, std::slice::from_ref(&head)); // выделен ровно один, тот же, что в заголовке
        (head, items)
    }

    #[test]
    fn numbers_cover_whole_range() {
        for (query, low, high) in [
            ("", 1, 100),
            ("20", 1, 20),
            ("0", 0, 1),
            ("5-15", 5, 15),
            ("5 15", 5, 15),
            ("15..5", 5, 15),
            ("От 1 до 10", 1, 10),
            ("-5 5", -5, 5),
            ("-5--1", -5, -1),
        ] {
            let mut seen = BTreeSet::new();
            for _ in 0..3000 {
                let choice = &choices(query)[0];
                assert_eq!(choice.title, format!("🎲 Число от {low} до {high}"));
                let html = html_of(choice);
                let value = html.strip_prefix("<h2>🎲 ").unwrap();
                seen.insert(value.split('<').next().unwrap().parse::<i32>().unwrap());
            }
            assert_eq!(seen, (low..=high).collect(), "{query}");
        }
    }

    #[test]
    fn random_is_uniform() {
        for len in [2, 3, 10] {
            let mut counts = vec![0_i32; len];
            for _ in 0..30_000 * len {
                counts[random_index(len)] += 1;
            }
            // 30 000 ± 6 стандартных отклонений
            assert!(
                counts.iter().all(|c| (c - 30_000).abs() < 1040),
                "{counts:?}"
            );
        }
    }

    #[test]
    fn widest_range_does_not_overflow() {
        for (a, b) in [(i128::MIN, i128::MAX), (i128::MAX, i128::MAX), (0, 0)] {
            choices(&format!("{a} {b}"));
        }
    }

    #[test]
    fn picks_every_item() {
        for (query, items) in [
            ("пицца, суши, бургер", vec!["бургер", "пицца", "суши"]),
            ("чай ИЛИ кофе?", vec!["кофе", "чай"]),
            ("a;b\nc,,", vec!["a", "b", "c"]),
            ("1, 100", vec!["1", "100"]),
        ] {
            let seen: BTreeSet<_> = (0..300).map(|_| parse_pick(&choices(query)[0]).0).collect();
            assert_eq!(seen.into_iter().collect::<Vec<_>>(), items);
        }
        assert_eq!(parse_pick(&choices("a, a, a")[0]).1, ["a", "a", "a"]);
    }

    #[test]
    fn yes_no_answers() {
        let seen: BTreeSet<_> = (0..100)
            .map(|_| html_of(&choices("идём гулять?")[0]))
            .collect();
        let quote = "<blockquote>идём гулять?</blockquote>";
        let expected = [
            format!("{quote}<h2>✅ Да</h2>"),
            format!("{quote}<h2>❌ Нет</h2>"),
        ];
        assert_eq!(seen, expected.into());
        assert!(!html_of(&choices("")[1]).contains("blockquote"));
        assert!(!html_of(&choices("<i>?")[0]).contains("<i>"));
    }

    #[test]
    fn menu() {
        let ids = |query: &str| choices(query).iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids("Вася Петя"), ["yesno", "pick"]);
        assert_eq!(ids("1, 100"), ["pick", "number"]);
        assert_eq!(ids(","), ["yesno"]);
        assert_eq!(ids(&"9".repeat(256)), ["yesno"]); // такое число не помещается
        assert_eq!(ids(&"<,".repeat(128)), ["pick"]);
    }

    #[test]
    fn quote_shape() {
        for (count, words) in [
            (2, "2 вариантов"),
            (11, "11 вариантов"),
            (21, "21 варианта"),
        ] {
            let items: Vec<_> = (0..count).map(|i| i.to_string()).collect();
            let choice = &choices(&items.join(", "))[0];
            assert_eq!(parse_pick(choice).1, items);
            let quote = &message(choice)["blocks"][1];
            assert_eq!(quote["type"], "expandable_blockquote");
            assert_eq!(quote["credit"], json!(format!("Выбрано из {words}")));
        }
    }
}
