//! Разбор сообщения со списком: «Обед: пицца, суши» или название и варианты с новой строки.

const MAX_NAME: usize = 32;
const MAX_ITEMS: usize = 100;
const MAX_ITEM: usize = 100;
/// Запас до предела в 4096 символов, чтобы список помещался в одно сообщение.
const MAX_TOTAL: usize = 2500;

#[derive(Debug, PartialEq)]
pub struct Draft {
    pub name: String,
    pub items: Vec<String>,
}

fn clean(item: &str) -> &str {
    let item = item.trim();
    let item = ["- ", "• ", "* "]
        .iter()
        .find_map(|bullet| item.strip_prefix(bullet))
        .unwrap_or(item);
    item.trim_end_matches([',', ';']).trim()
}

/// Ошибка сразу написана для пользователя.
pub fn parse(text: &str) -> Result<Draft, String> {
    let text = text.trim();
    let first_line = text.lines().next().unwrap_or_default();
    let (name, body) = match first_line.split_once(':') {
        Some((name, _)) => (name, &text[name.len() + 1..]),
        None => (first_line, &text[first_line.len()..]),
    };
    let (name, body) = (name.trim(), body.trim());
    if name.is_empty() || body.is_empty() {
        return Err("Не понял, где название, а где варианты.".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!(
            "Название длиннее {MAX_NAME} символов, сократи его."
        ));
    }
    // С такими знаками название не вызвать в чате: бот примет его за перечисление.
    if name.contains([',', ';']) {
        return Err("В названии не должно быть запятых.".into());
    }
    let items: Vec<String> = if body.contains('\n') {
        body.lines().map(clean).collect::<Vec<_>>()
    } else {
        body.split([',', ';']).map(clean).collect()
    }
    .into_iter()
    .filter(|item| !item.is_empty())
    .map(str::to_owned)
    .collect();
    if items.len() < 2 {
        return Err("Нужно хотя бы два варианта.".into());
    }
    if items.len() > MAX_ITEMS {
        return Err(format!("Вариантов больше {MAX_ITEMS}, сократи список."));
    }
    if items.iter().any(|item| item.chars().count() > MAX_ITEM) {
        return Err(format!("Один из вариантов длиннее {MAX_ITEM} символов."));
    }
    if items.iter().map(|item| item.chars().count()).sum::<usize>() > MAX_TOTAL {
        return Err(format!(
            "Весь список длиннее {MAX_TOTAL} символов, сократи его."
        ));
    }
    Ok(Draft {
        name: name.into(),
        items,
    })
}

/// Текст, который можно поправить и отправить обратно.
pub fn unparse<'a>(name: &str, items: impl Iterator<Item = &'a str>) -> String {
    let items: Vec<_> = items.collect();
    format!("{name}:\n{}", items.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        for text in [
            "Обед: пицца, суши, том ям",
            "Обед:пицца;суши;том ям,",
            "Обед\nпицца\nсуши\n\nтом ям",
            " Обед:\n- пицца,\n- суши\n• том ям\n",
            "Обед\nпицца, суши, том ям",
        ] {
            let draft = parse(text).unwrap();
            assert_eq!(draft.name, "Обед", "{text}");
            assert_eq!(draft.items, ["пицца", "суши", "том ям"], "{text}");
        }
    }

    #[test]
    fn round_trip() {
        let draft = parse("Обед\nпицца, с сыром\nсуши").unwrap();
        assert_eq!(draft.items[0], "пицца, с сыром");
        let text = unparse(&draft.name, draft.items.iter().map(String::as_str));
        assert_eq!(parse(&text).unwrap(), draft);
    }

    #[test]
    fn mistakes() {
        let long = "я".repeat(200);
        let many = "а,".repeat(101);
        let big = format!("{},", "я".repeat(99)).repeat(30);
        for text in [
            "",
            "привет",
            "Обед:",
            ": а, б",
            "Обед: пицца",
            "Обед, ужин: а, б",
            &format!("{long}: а, б"),
            &format!("Обед: а, {long}"),
            &format!("Обед: {many}"),
            &format!("Обед: {big}"),
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
    }
}
