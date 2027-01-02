//! Разбор запроса и случайный выбор. Без сети, чтобы легко тестировать.

use std::collections::BTreeSet;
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
/// Сколько чисел или кубиков можно получить за раз.
const MAX_AT_ONCE: usize = 100;
const MAX_SIDES: u32 = 1000;

static RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:от\s+)?(-?[0-9]+)(?:\s*(?:\.{2,3}|…|[-–—:])\s*|\s+до\s+|\s+)(-?[0-9]+)$")
        .unwrap()
});
static COMMA_PAIR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(-?[0-9]+)\s*,\s*(-?[0-9]+)$").unwrap());
static SEVERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)^([0-9]+)\s*из(?:\s*:\s*|\s+)(.*)$").unwrap());
static SHUFFLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)^перемеша(?:й|ть)(?:\s*:\s*|\s+)(.*)$").unwrap());
static DICE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^([0-9]*)[dдк]([0-9]+)$").unwrap());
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

/// Меню под строкой ввода.
#[derive(Default)]
pub struct Menu {
    pub choices: Vec<Choice>,
    /// Что исправить в запросе, если показать по нему нечего.
    pub hint: Option<String>,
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

/// Номера от 0 до `len` в случайном порядке.
fn random_order(len: usize) -> Vec<usize> {
    let mut order: Vec<_> = (0..len).collect();
    for i in (1..len).rev() {
        order.swap(i, random_index(i + 1));
    }
    order
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn html(html: String) -> InputRichMessage {
    InputRichMessage::builder().html(html).build()
}

fn random_between(low: i128, high: i128) -> i128 {
    low.wrapping_add_unsigned(random_up_to(high.abs_diff(low)))
}

fn number(a: i128, b: i128) -> Choice {
    let (low, high) = (a.min(b), a.max(b));
    let value = random_between(low, high);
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

/// Несколько разных чисел по возрастанию.
fn numbers(count: usize, a: i128, b: i128) -> Result<Choice, String> {
    let (low, high) = (a.min(b), a.max(b));
    if count == 1 {
        return Ok(number(low, high));
    }
    if count > MAX_AT_ONCE {
        return Err(format!("Можно не больше {MAX_AT_ONCE} чисел"));
    }
    if high.abs_diff(low) < count as u128 - 1 {
        return Err(format!("От {low} до {high} столько чисел нет"));
    }
    let mut values = BTreeSet::new();
    while values.len() < count {
        values.insert(random_between(low, high));
    }
    let values: Vec<_> = values.iter().map(i128::to_string).collect();
    let what = format!("{count} {}", plural(count, ["число", "числа", "чисел"]));
    // Длинный ряд крупным шрифтом занял бы весь экран.
    let tag = if count > 10 { "p" } else { "h2" };
    Ok(Choice {
        id: "numbers".into(),
        icon: "chisla",
        title: format!("{what} от {low} до {high}"),
        description: "Все разные".into(),
        message: html(format!(
            "<{tag}>🎲 {}</{tag}><footer>{what} от {low} до {high}</footer>",
            values.join(", ")
        )),
    })
}

fn dice(count: usize, sides: u32) -> Result<Choice, String> {
    if !(1..=MAX_AT_ONCE).contains(&count) || !(2..=MAX_SIDES).contains(&sides) {
        return Err(format!(
            "До {MAX_AT_ONCE} кубиков, от 2 до {MAX_SIDES} граней"
        ));
    }
    let rolls: Vec<_> = (0..count)
        .map(|_| random_index(sides as usize) + 1)
        .collect();
    let sum: usize = rolls.iter().sum();
    let parts: Vec<_> = rolls.iter().map(usize::to_string).collect();
    let parts = parts.join(" + ");
    let result = match count {
        1 => format!("<h2>🎲 {sum}</h2>"),
        2..=10 => format!("<h2>🎲 {parts} = {sum}</h2>"),
        _ => format!("<h2>🎲 {sum}</h2><p>{parts}</p>"),
    };
    let what = plural(count, ["кубик", "кубика", "кубиков"]);
    Ok(Choice {
        id: "dice".into(),
        icon: "kubiki",
        title: format!("Бросить {count}d{sides}"),
        description: format!("{count} {what}, граней: {sides}"),
        message: html(format!("{result}<footer>{count}d{sides}</footer>")),
    })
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

/// Форма слова для 1, 2 и 5.
fn plural(count: usize, [one, few, many]: [&str; 3]) -> &str {
    match (count % 10, count % 100) {
        (_, 11..=14) => many,
        (1, _) => one,
        (2..=4, _) => few,
        _ => many,
    }
}

/// Склонение после «из»: из 21 варианта, из 5 вариантов.
fn of_items(count: usize) -> String {
    let noun = plural(count, ["варианта", "вариантов", "вариантов"]);
    format!("{count} {noun}")
}

fn heading(text: String, size: u8) -> InputRichBlock {
    InputRichBlock::Heading(
        InputRichBlockSectionHeading::builder()
            .text(text.into())
            .size(size)
            .build(),
    )
}

fn numbered(rows: impl Iterator<Item = RichText>) -> InputRichBlock {
    let items = rows
        .enumerate()
        .map(|(i, text)| {
            InputRichBlockListItem::builder()
                .blocks(vec![InputRichBlock::Paragraph(
                    InputRichBlockParagraph::builder().text(text).build(),
                )])
                .value(i as i32 + 1)
                .type_field("1")
                .build()
        })
        .collect();
    InputRichBlock::List(InputRichBlockList::builder().items(items).build())
}

/// Победители заголовками, под ними все варианты в цитате. Выпавшие раньше зачёркнуты.
fn verdict(items: &[(&str, bool)], winners: &[usize], credit: String) -> InputRichMessage {
    let rows = items.iter().enumerate().map(|(i, &(item, out))| {
        let text = RichText::from(item);
        if winners.contains(&i) {
            RichTextBold::builder().text(text).build().into()
        } else if out {
            RichTextStrikethrough::builder().text(text).build().into()
        } else {
            text
        }
    });
    // Длинную цитату Telegram сворачивает сам.
    let quote = InputRichBlockExpandableBlockQuotation::builder()
        .blocks(vec![numbered(rows)])
        .credit(credit.into())
        .build();
    let size = if winners.len() > 5 { 4 } else { 2 };
    let mut blocks: Vec<_> = winners
        .iter()
        .map(|&winner| heading(format!("🎯 {}", items[winner].0), size))
        .collect();
    blocks.push(InputRichBlock::ExpandableBlockquote(quote));
    InputRichMessage::builder().blocks(blocks).build()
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
            &[random_index(count)],
            format!("Выбрано из {}", of_items(count)),
        ),
    }
}

/// Несколько разных победителей. `list` — сохранённый список, если выбираем из него.
fn winners(count: usize, items: &[&str], list: Option<&List>) -> Result<Choice, String> {
    let total = items.len();
    if count >= total {
        return Err(format!("Нужно больше вариантов, чем {count}"));
    }
    let mut chosen = random_order(total);
    chosen.truncate(count);
    // Порядок как в списке: места между победителями не распределяем.
    chosen.sort_unstable();
    let rows: Vec<_> = items.iter().map(|&item| (item, false)).collect();
    let (id, title, credit) = match list {
        Some(list) => (
            format!("w{}", list.id),
            format!("{}: выбрать {count} из {total}", list.name),
            format!("{}: выбрано {count} из {}", list.name, of_items(total)),
        ),
        None => (
            "winners".into(),
            format!("Выбрать {count} из {total}"),
            format!("Выбрано {count} из {}", of_items(total)),
        ),
    };
    Ok(Choice {
        id,
        icon: "pobediteli",
        title,
        description: items.join(", "),
        message: verdict(&rows, &chosen, credit),
    })
}

/// Все варианты в случайном порядке.
fn shuffle(items: &[&str], list: Option<&List>) -> Choice {
    let order = random_order(items.len());
    let (id, title, head) = match list {
        Some(list) => (
            format!("m{}", list.id),
            format!("{}: перемешать", list.name),
            format!("🔀 {}", list.name),
        ),
        None => (
            "shuffle".into(),
            format!("Перемешать список ({})", items.len()),
            "🔀 Случайный порядок".into(),
        ),
    };
    let rows = order.into_iter().map(|i| RichText::from(items[i]));
    Choice {
        id,
        icon: "peremeshat",
        title,
        description: items.join(", "),
        message: InputRichMessage::builder()
            .blocks(vec![heading(head, 2), numbered(rows)])
            .build(),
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
            &[random_index(rows.len())],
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
            &[total - 1],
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

const SEPARATORS: [char; 3] = [',', ';', '\n'];

fn split_items(query: &str) -> Vec<&str> {
    let parts: Vec<&str> = if query.contains(SEPARATORS) {
        query.split(SEPARATORS).collect()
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
pub fn menu(query: &str, lists: &[List]) -> Menu {
    let query = query.trim();
    let request = request(query, lists);
    if request.hint.is_some() && request.choices.is_empty() {
        return request;
    }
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
        for list in named(query, lists) {
            if list.knockout {
                result.push(knock_out(list));
                if list.items.iter().any(|item| item.out > 0) {
                    result.push(reset(list));
                }
            }
            result.push(pick_saved(list));
        }
        // После самих списков: если места не хватит, пропадут эти строки.
        result.extend(named(query, lists).map(|list| shuffle(&list.texts(), Some(list))));
        // Место для обычных вариантов оставляем всегда.
        result.truncate(MAX_CHOICES - 2);
        result.extend(if request.choices.is_empty() {
            choices(query)
        } else {
            request.choices
        });
    }
    result.truncate(MAX_CHOICES);
    Menu {
        choices: result,
        hint: None,
    }
}

/// Списки, название которых начинается так.
fn named<'a>(start: &str, lists: &'a [List]) -> impl Iterator<Item = &'a List> {
    let start = start.to_lowercase();
    lists
        .iter()
        .filter(move |list| list.name.to_lowercase().starts_with(&start))
}

/// Кубики, «2 из …» и «перемешай …». Пустой ответ: это обычный запрос.
fn request(query: &str, lists: &[List]) -> Menu {
    if let Some(found) = DICE.captures(query) {
        // Слишком большое число отсеет проверка в dice.
        let count = match &found[1] {
            "" => 1,
            count => count.parse().unwrap_or(usize::MAX),
        };
        return collect([dice(count, found[2].parse().unwrap_or(u32::MAX))]);
    }
    let (count, rest) = if let Some(found) = SEVERAL.captures(query) {
        let count = found[1].parse().unwrap_or(usize::MAX);
        (Some(count), found.get(2).unwrap().as_str())
    } else if let Some(found) = SHUFFLE.captures(query) {
        (None, found.get(1).unwrap().as_str())
    } else {
        return Menu::default();
    };
    if count == Some(0) || rest.is_empty() {
        return Menu::default();
    }
    let act = |items: &[&str], list: Option<&List>| match count {
        Some(count) => winners(count, items, list),
        None if items.len() < 2 => Err("Нужно хотя бы два варианта".into()),
        None => Ok(shuffle(items, list)),
    };

    let mut results: Vec<_> = named(rest, lists)
        .map(|list| act(&list.texts(), Some(list)))
        .collect();
    if let Some(count) = count {
        let range = match rest.parse() {
            Ok(high) => Some((1, high)),
            Err(_) => parse_pair(&RANGE, rest).or_else(|| parse_pair(&COMMA_PAIR, rest)),
        };
        results.extend(range.map(|(a, b)| numbers(count, a, b)));
    }
    let items = split_items(rest);
    if items.len() > 1 || rest.contains(SEPARATORS) {
        results.push(act(&items, None));
    } else if results.is_empty() && !rest.ends_with('?') {
        // Может быть и перечислением через пробел, и обычной фразой.
        let words: Vec<_> = rest.split_whitespace().collect();
        if let Ok(choice) = act(&words, None) {
            results.extend([Ok(choice), Ok(yes_no(query))]);
        }
    }
    let mut menu = collect(results);
    menu.choices.truncate(MAX_CHOICES);
    menu
}

/// Подсказка остаётся от первой неудачи.
fn collect(results: impl IntoIterator<Item = Result<Choice, String>>) -> Menu {
    let mut menu = Menu::default();
    for result in results {
        match result {
            Ok(choice) => menu.choices.push(choice),
            Err(problem) => drop(menu.hint.get_or_insert(problem)),
        }
    }
    menu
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
            menu(query, &lists)
                .choices
                .into_iter()
                .map(|c| c.id)
                .collect()
        };
        assert_eq!(ids("")[..4], ["number", "yesno", "s1", "k201"]);
        assert_eq!(ids("").len(), 5);
        assert_eq!(ids("обед"), ["s1", "m1", "yesno"]);
        assert_eq!(ids("ОБ"), ["s1", "k201", "r2", "s2", "m1", "m2", "yesno"]);
        assert_eq!(ids("све")[1..], ["s3", "m3", "yesno"]);
        assert_eq!(ids("а, б"), ["pick"]);
    }

    #[test]
    fn icons_exist() {
        let lists = [list(1, "Обед", true, &[true, false])];
        let icons: BTreeSet<_> = ["1, 2", "обед", "2 из 5", "2d6", "2 из: а, б, в"]
            .iter()
            .flat_map(|query| menu(query, &lists).choices)
            .map(|choice| choice.icon)
            .collect();
        assert_eq!(icons.len(), 10);
        for icon in icons {
            let path = format!("{}/assets/icons/{icon}.png", env!("CARGO_MANIFEST_DIR"));
            assert!(std::fs::exists(path).unwrap(), "{icon}");
        }
    }

    /// Заголовки победителей и выделенные варианты.
    fn parse_winners(choice: &Choice) -> (Vec<String>, Vec<String>) {
        let message = message(choice);
        let blocks = message["blocks"].as_array().unwrap();
        let (quote, heads) = blocks.split_last().unwrap();
        let heads = heads
            .iter()
            .map(|head| head["text"].as_str().unwrap().replace("🎯 ", ""));
        let rows = quote["blocks"][0]["items"].as_array().unwrap();
        let bold = rows
            .iter()
            .filter_map(|row| row["blocks"][0]["text"]["text"].as_str());
        (heads.collect(), bold.map(str::to_owned).collect())
    }

    fn rows(choice: &Choice) -> Vec<String> {
        let rows = &message(choice)["blocks"][1]["items"];
        rows.as_array()
            .unwrap()
            .iter()
            .map(|row| row["blocks"][0]["text"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn several_winners() {
        for query in ["2 из: а, б, в, г", "2 ИЗ а;б;в;г", "2из а б в г"] {
            let mut seen = BTreeSet::new();
            for _ in 0..300 {
                let choice = &menu(query, &[]).choices[0];
                assert_eq!(choice.title, "Выбрать 2 из 4");
                let (heads, bold) = parse_winners(choice);
                assert_eq!(heads, bold);
                assert_eq!(heads.len(), 2);
                seen.insert(heads);
            }
            assert_eq!(seen.len(), 6, "{query}"); // все пары, и порядок всегда как в списке
        }
        // Одинаковые варианты считаются отдельно.
        let (heads, _) = parse_winners(&menu("2 из: а, а, а", &[]).choices[0]);
        assert_eq!(heads, ["а", "а"]);
    }

    #[test]
    fn shuffles_evenly() {
        let mut counts = std::collections::BTreeMap::new();
        for _ in 0..6000 {
            let choice = &menu("перемешай: а, б, в", &[]).choices[0];
            *counts.entry(rows(choice)).or_insert(0_i32) += 1;
        }
        assert_eq!(counts.len(), 6);
        // 1000 ± 6 стандартных отклонений
        assert!(
            counts.values().all(|c| (c - 1000).abs() < 174),
            "{counts:?}"
        );
    }

    #[test]
    fn several_numbers() {
        for (query, count, low, high) in [
            ("6 из 1-45", 6, 1, 45),
            ("6 из 45", 6, 1, 45),
            ("3 из: от 5 до 3", 3, 3, 5),
            ("5 из 1, 45", 5, 1, 45),
            ("2 из -1 0", 2, -1, 0),
            ("100 из 100", 100, 1, 100),
        ] {
            let choice = &menu(query, &[]).choices[0];
            let html = html_of(choice);
            let (_, values) = html.split_once("🎲 ").unwrap();
            let values: Vec<i32> = values
                .split('<')
                .next()
                .unwrap()
                .split(", ")
                .map(|value| value.parse().unwrap())
                .collect();
            assert_eq!(values.len(), count, "{query}");
            assert!(values.is_sorted_by(|a, b| a < b), "{query}");
            assert!(low <= values[0] && *values.last().unwrap() <= high);
        }
        assert_eq!(menu("1 из 9", &[]).choices[0].title, "Число от 1 до 9");
        assert_eq!(menu("2 из 9", &[]).choices[0].title, "2 числа от 1 до 9");
        menu(&format!("9 из {} {}", i128::MIN, i128::MAX), &[]);
    }

    #[test]
    fn dice_rolls() {
        for query in ["2d6", "2D6", "2д6", "2к6"] {
            let mut seen = BTreeSet::new();
            for _ in 0..1000 {
                let html = html_of(&menu(query, &[]).choices[0]);
                let html = html.strip_prefix("<h2>🎲 ").unwrap();
                let (roll, footer) = html.split_once("</h2>").unwrap();
                assert_eq!(footer, "<footer>2d6</footer>");
                let (parts, sum) = roll.split_once(" = ").unwrap();
                let (a, b) = parts.split_once(" + ").unwrap();
                let (a, b): (u32, u32) = (a.parse().unwrap(), b.parse().unwrap());
                assert_eq!(a + b, sum.parse::<u32>().unwrap());
                seen.insert((a, b));
            }
            assert_eq!(seen.len(), 36, "{query}");
            assert_eq!(seen.last(), Some(&(6, 6)));
        }
        assert!(!html_of(&menu("d20", &[]).choices[0]).contains('='));
        assert!(html_of(&menu("100d1000", &[]).choices[0]).contains("</h2><p>"));
    }

    #[test]
    fn impossible_requests_get_hint() {
        let huge = "9".repeat(50);
        for query in [
            "2 из: а, б",
            "5 из а, б",
            "перемешай: а,",
            "9 из 1-5",
            "101 из 1-500",
            "0d6",
            "2d1",
            "101d6",
            "1d1001",
            &format!("{huge}d{huge}"),
            &format!("{huge} из 1-5"),
            "4 из обед",
        ] {
            let menu = menu(query, &[list(1, "Обед", false, &[false; 3])]);
            assert!(menu.choices.is_empty() && menu.hint.is_some(), "{query}");
        }
    }

    #[test]
    fn requests_for_saved_lists() {
        let lists = [
            list(1, "Обед", false, &[false; 3]),
            list(2, "Общий", true, &[true, false]),
        ];
        let ids = |query: &str| -> Vec<String> {
            let menu = menu(query, &lists);
            menu.choices.into_iter().map(|c| c.id).collect()
        };
        assert_eq!(ids("2 из обед"), ["w1"]);
        assert_eq!(ids("2 из: ОБ"), ["w1"]); // в «Общем» всего два варианта
        assert_eq!(ids("перемешай об"), ["m1", "m2"]);
        assert_eq!(ids("перемешать: обед"), ["m1"]);
        let choice = &menu("2 из обед", &lists).choices[0];
        let quote = &message(choice)["blocks"][2];
        assert_eq!(quote["credit"], "Обед: выбрано 2 из 3 вариантов");
    }

    #[test]
    fn similar_phrases_stay_ordinary() {
        let ids = |query: &str| -> Vec<String> {
            let menu = menu(query, &[]);
            menu.choices.into_iter().map(|c| c.id).collect()
        };
        assert_eq!(ids("2 из"), ["yesno", "pick"]);
        assert_eq!(ids("перемешай"), ["yesno"]);
        assert_eq!(ids("2 из нас пойдут?"), ["yesno"]);
        assert_eq!(ids("перемешать карты?"), ["yesno"]);
        assert_eq!(ids("2 из нас идут домой"), ["winners", "yesno"]);
        assert_eq!(ids("перемешай Аня Петя"), ["shuffle", "yesno"]);
    }

    #[test]
    fn menu_fits_telegram_limit() {
        let lists: Vec<_> = (0..40)
            .map(|i| list(i, "Обед", true, &[true, false]))
            .collect();
        for query in ["", "о", "обед", "перемешай о"] {
            let ids: Vec<_> = menu(query, &lists)
                .choices
                .into_iter()
                .map(|c| c.id)
                .collect();
            assert!(ids.len() <= MAX_CHOICES);
            assert!(ids.contains(&"yesno".to_owned()) || query.contains(' '));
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
