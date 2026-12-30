//! Разбор запроса и случайный выбор. Без сети, чтобы легко тестировать.

use std::sync::LazyLock;

use frankenstein::rich_message::{
    InputRichBlock, InputRichBlockExpandableBlockQuotation, InputRichBlockList,
    InputRichBlockListItem, InputRichBlockParagraph, InputRichBlockSectionHeading,
    InputRichMessage, RichText, RichTextBold, RichTextStrikethrough,
};
use regex::Regex;

use crate::store::List;

/// Больше строк Telegram в меню не принимает.
const MAX_CHOICES: usize = 50;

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
    pub id: String,
    /// Имя картинки из `assets/icons`.
    pub icon: &'static str,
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

pub fn escape(text: &str) -> String {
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
        id: "number".into(),
        icon: "chislo",
        title: format!("Число от {low} до {high}"),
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
        id: "yesno".into(),
        icon: "da-net",
        title: "Да или нет".into(),
        description,
        message: html(format!("{quote}<h2>{answer}</h2>")),
    }
}

/// Склонение после «из»: из 21 варианта, из 5 вариантов.
fn of_items(count: usize) -> String {
    let noun = if count % 10 == 1 && count % 100 != 11 {
        "варианта"
    } else {
        "вариантов"
    };
    format!("{count} {noun}")
}

/// Победитель заголовком, под ним все варианты в цитате. Выпавшие раньше зачёркнуты.
fn verdict(items: &[(&str, bool)], winner: usize, credit: String) -> InputRichMessage {
    let numbered = items
        .iter()
        .enumerate()
        .map(|(i, &(item, out))| {
            let text = RichText::from(item);
            let text = if i == winner {
                RichTextBold::builder().text(text).build().into()
            } else if out {
                RichTextStrikethrough::builder().text(text).build().into()
            } else {
                text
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
        .text(format!("🎯 {}", items[winner].0).into())
        .size(2)
        .build();
    // Длинную цитату Telegram сворачивает сам.
    let quote = InputRichBlockExpandableBlockQuotation::builder()
        .blocks(vec![InputRichBlock::List(
            InputRichBlockList::builder().items(numbered).build(),
        )])
        .credit(credit.into())
        .build();
    InputRichMessage::builder()
        .blocks(vec![
            InputRichBlock::Heading(heading),
            InputRichBlock::ExpandableBlockquote(quote),
        ])
        .build()
}

fn pick(items: &[&str]) -> Choice {
    let count = items.len();
    let rows: Vec<_> = items.iter().map(|&item| (item, false)).collect();
    Choice {
        id: "pick".into(),
        icon: "iz-spiska",
        title: format!("Выбрать из списка ({count})"),
        description: items.join(", "),
        message: verdict(
            &rows,
            random_index(count),
            format!("Выбрано из {}", of_items(count)),
        ),
    }
}

/// Обычный выбор из сохранённого списка.
fn pick_saved(list: &List) -> Choice {
    let rows: Vec<_> = list
        .items
        .iter()
        .map(|i| (i.text.as_str(), false))
        .collect();
    let names: Vec<_> = rows.iter().map(|row| row.0).collect();
    Choice {
        id: format!("s{}", list.id),
        icon: "svoy-spisok",
        title: list.name.clone(),
        description: names.join(", "),
        message: verdict(
            &rows,
            random_index(rows.len()),
            format!("{}: выбрано из {}", list.name, of_items(rows.len())),
        ),
    }
}

/// Выбор на вылет: только из тех, кто ещё не выпал. Вариант вычёркивается
/// после отправки, его номер едет в `id` и вернётся в `chosen_inline_result`.
fn knock_out(list: &List) -> Choice {
    let total = list.items.len();
    let new_round = list.left() == 0;
    let (mut items, alive) = if new_round {
        (list.items.iter().collect(), total)
    } else {
        (list.by_round(), list.left())
    };
    let names: Vec<_> = items[..alive].iter().map(|i| i.text.as_str()).collect();
    // Победитель выпал последним, поэтому уходит в конец.
    let winner = items.remove(random_index(alive));
    items.push(winner);
    let rows: Vec<_> = items
        .iter()
        .map(|item| (item.text.as_str(), item.out > 0 && !new_round))
        .collect();
    Choice {
        id: format!("k{}", winner.id),
        icon: "na-vylet",
        title: if new_round {
            format!("{} на вылет: новый круг", list.name)
        } else {
            format!("{} на вылет: осталось {} из {total}", list.name, alive)
        },
        description: names.join(", "),
        message: verdict(
            &rows,
            total - 1,
            match alive - 1 {
                0 => format!("{}: это был последний", list.name),
                left => format!("{} на вылет: осталось {left} из {total}", list.name),
            },
        ),
    }
}

fn reset(list: &List) -> Choice {
    Choice {
        id: format!("r{}", list.id),
        icon: "zanovo",
        title: format!("{}: начать заново", list.name),
        description: "Вернуть все выпавшие варианты".into(),
        message: html(format!(
            "<h2>🔄 {}</h2><footer>Все варианты снова в игре</footer>",
            escape(&list.name)
        )),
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
pub fn menu(query: &str, lists: &[List]) -> Vec<Choice> {
    let query = query.trim();
    let mut result = Vec::new();
    if query.is_empty() {
        result = choices(query);
        for list in lists {
            result.push(if list.knockout {
                knock_out(list)
            } else {
                pick_saved(list)
            });
        }
    } else {
        // Набирают название списка: он идёт первым, со всеми действиями.
        let query_key = query.to_lowercase();
        for list in lists {
            if !list.name.to_lowercase().starts_with(&query_key) {
                continue;
            }
            if list.knockout {
                result.push(knock_out(list));
                if list.items.iter().any(|item| item.out > 0) {
                    result.push(reset(list));
                }
            }
            result.push(pick_saved(list));
        }
        // Место для обычных вариантов оставляем всегда.
        result.truncate(MAX_CHOICES - 2);
        result.extend(choices(query));
    }
    result.truncate(MAX_CHOICES);
    result
}

fn choices(query: &str) -> Vec<Choice> {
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
    use crate::store::Item;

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
                assert_eq!(choice.title, format!("Число от {low} до {high}"));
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
    fn plain_menu() {
        let ids = |query: &str| {
            choices(query)
                .iter()
                .map(|c| c.id.clone())
                .collect::<Vec<_>>()
        };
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

    fn list(id: i64, name: &str, knockout: bool, out: &[bool]) -> List {
        let items = out.iter().enumerate().map(|(i, &out)| Item {
            id: id * 100 + i as i64,
            text: format!("в{i}"),
            out: u32::from(out),
        });
        List {
            id,
            name: name.into(),
            knockout,
            items: items.collect(),
        }
    }

    #[test]
    fn saved_lists_in_menu() {
        let lists = [
            list(1, "Обед", false, &[false; 3]),
            list(2, "Общий", true, &[true, false]),
            list(3, "Свежий", true, &[false; 2]),
        ];
        let ids = |query: &str| -> Vec<String> {
            menu(query, &lists).into_iter().map(|c| c.id).collect()
        };
        assert_eq!(ids("")[..4], ["number", "yesno", "s1", "k201"]);
        assert_eq!(ids("").len(), 5);
        assert_eq!(ids("обед"), ["s1", "yesno"]);
        assert_eq!(ids("ОБ"), ["s1", "k201", "r2", "s2", "yesno"]);
        assert_eq!(ids("све")[1..], ["s3", "yesno"]);
        assert_eq!(ids("а, б"), ["pick"]);
    }

    #[test]
    fn icons_exist() {
        let lists = [list(1, "Обед", true, &[true, false])];
        let icons: BTreeSet<_> = ["1, 2", "обед"]
            .iter()
            .flat_map(|query| menu(query, &lists))
            .map(|choice| choice.icon)
            .collect();
        assert_eq!(icons.len(), 6);
        for icon in icons {
            let path = format!("{}/assets/icons/{icon}.jpg", env!("CARGO_MANIFEST_DIR"));
            assert!(std::fs::exists(path).unwrap(), "{icon}");
        }
    }

    #[test]
    fn menu_fits_telegram_limit() {
        let lists: Vec<_> = (0..40)
            .map(|i| list(i, "Обед", true, &[true, false]))
            .collect();
        for query in ["", "о", "обед"] {
            let ids: Vec<_> = menu(query, &lists).into_iter().map(|c| c.id).collect();
            assert!(ids.len() <= MAX_CHOICES);
            assert!(ids.contains(&"yesno".to_owned()));
            assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len());
        }
    }

    #[test]
    fn knockout_picks_only_remaining() {
        let round = list(1, "Обед", true, &[true, false, true, false]);
        let seen: BTreeSet<_> = (0..200).map(|_| knock_out(&round).id).collect();
        assert_eq!(seen, ["k101".to_owned(), "k103".to_owned()].into());

        let choice = knock_out(&round);
        assert_eq!(choice.title, "Обед на вылет: осталось 2 из 4");
        let quote = &message(&choice)["blocks"][1];
        assert_eq!(quote["credit"], "Обед на вылет: осталось 1 из 4");
        let styles: Vec<_> = (0..4)
            .map(|i| quote["blocks"][0]["items"][i]["blocks"][0]["text"]["type"].clone())
            .collect();
        // Оставшийся, выпавшие раньше, победитель.
        assert_eq!(
            json!(styles),
            json!([null, "strikethrough", "strikethrough", "bold"])
        );

        let last = knock_out(&list(1, "Обед", true, &[true, false]));
        assert_eq!(
            message(&last)["blocks"][1]["credit"],
            "Обед: это был последний"
        );

        let finished = list(1, "Обед", true, &[true; 3]);
        let seen: BTreeSet<_> = (0..200).map(|_| knock_out(&finished).id).collect();
        assert_eq!(seen.len(), 3);
        assert_eq!(knock_out(&finished).title, "Обед на вылет: новый круг");
    }
}
