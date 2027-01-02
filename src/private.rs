//! Личный чат с ботом: инструкция и управление списками.

use frankenstein::ParseMode;
use frankenstein::types::{InlineKeyboardButton, InlineKeyboardMarkup};

use crate::draft;
use crate::logic::escape;
use crate::store::{List, MAX_LISTS, Saved, Store};

type Result<T> = rusqlite::Result<T>;

/// Текст в HTML и кнопки под ним.
pub struct Reply {
    pub text: String,
    pub buttons: InlineKeyboardMarkup,
}

pub const PARSE_MODE: ParseMode = ParseMode::Html;

const FORMAT: &str = "Отправь одним сообщением название и варианты:

<code>Обед: пицца, суши, бургер</code>

Или каждый вариант с новой строки:

<code>Обед
пицца
суши
бургер</code>";

enum Action {
    Data(String),
    /// Открыть выбор чата и подставить туда запрос к боту.
    Share(String),
}

fn reply(text: String, rows: Vec<Vec<(String, Action)>>) -> Reply {
    let rows = rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|(text, action)| match action {
                    Action::Data(data) => InlineKeyboardButton::builder()
                        .text(text)
                        .callback_data(data)
                        .build(),
                    Action::Share(query) => InlineKeyboardButton::builder()
                        .text(text)
                        .switch_inline_query(query)
                        .build(),
                })
                .collect()
        })
        .collect();
    Reply {
        text,
        buttons: InlineKeyboardMarkup::builder()
            .inline_keyboard(rows)
            .build(),
    }
}

fn button(text: &str, data: impl Into<String>) -> (String, Action) {
    (text.into(), Action::Data(data.into()))
}

fn start(name: &str) -> Reply {
    reply(
        format!(
            "Привет! Я помогаю решить на авось. Работаю прямо в любом чате, набери там:

<code>@{name}</code> — число от 1 до 100 или да/нет
<code>@{name} 5-15</code> — число от 5 до 15
<code>@{name} идём гулять?</code> — да или нет
<code>@{name} пицца, суши, бургер</code> — случайное из списка
<code>@{name} 2 из: Аня, Петя, Оля</code> — несколько победителей
<code>@{name} перемешай: Аня, Петя, Оля</code> — случайный порядок
<code>@{name} 6 из 1-45</code> — несколько разных чисел
<code>@{name} 2d6</code> — кубики, здесь два по 6 граней

Результат появится после отправки.

Списки, которые нужны часто, сохрани здесь. Потом хватит названия: <code>@{name} обед</code>, <code>@{name} 2 из обед</code> или <code>@{name} перемешай обед</code>"
        ),
        vec![
            vec![
                button("➕ Создать список", "new"),
                button("📋 Мои списки", "lists"),
            ],
            vec![("🎲 Попробовать в чате".into(), Action::Share(String::new()))],
        ],
    )
}

fn new_list() -> Reply {
    reply(FORMAT.into(), vec![vec![button("📋 Мои списки", "lists")]])
}

fn all_lists(store: &Store, user: i64) -> Result<Reply> {
    let lists = store.lists(user)?;
    let text = if lists.is_empty() {
        "Списков пока нет."
    } else {
        "Твои списки:"
    };
    let mut rows: Vec<_> = lists
        .iter()
        .map(|list| {
            let icon = if list.knockout { "🪓" } else { "📋" };
            let title = format!("{icon} {} ({})", list.name, list.items.len());
            vec![(title, Action::Data(format!("open:{}", list.id)))]
        })
        .collect();
    rows.push(vec![button("➕ Создать список", "new")]);
    Ok(reply(text.into(), rows))
}

fn one_list(list: &List, name: &str, note: &str) -> Reply {
    let (id, total) = (list.id, list.items.len());
    let items = if list.knockout {
        list.by_round()
    } else {
        list.items.iter().collect()
    };
    let rows: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let text = escape(&item.text);
            if list.knockout && item.out > 0 {
                format!("{}. <s>{text}</s>", i + 1)
            } else {
                format!("{}. {text}", i + 1)
            }
        })
        .collect();
    let mode = match (list.knockout, list.left()) {
        (false, _) => String::new(),
        (true, 0) => "\n\n🪓 На вылет: список закончился, дальше пойдёт новый круг.".into(),
        (true, left) => {
            format!("\n\n🪓 На вылет: выпавшие больше не участвуют. Осталось {left} из {total}.")
        }
    };
    let text = format!(
        "{note}📋 <b>{title}</b>\n\n{items}{mode}\n\nВ любом чате: <code>@{name} {title}</code>",
        title = escape(&list.name),
        items = rows.join("\n"),
    );
    let mut buttons = vec![
        vec![
            ("🎲 Выбрать".into(), Action::Share(list.name.clone())),
            (
                "🔀 Перемешать".into(),
                Action::Share(format!("перемешай {}", list.name)),
            ),
        ],
        vec![
            button("✏️ Изменить", format!("edit:{id}")),
            button("🗑 Удалить", format!("delete:{id}")),
        ],
    ];
    if list.knockout {
        buttons.push(vec![
            button("🔄 Начать заново", format!("reset:{id}")),
            button("Обычный режим", format!("usual:{id}")),
        ]);
    } else {
        buttons.push(vec![button("🪓 Режим на вылет", format!("knockout:{id}"))]);
    }
    buttons.push(vec![button("← Мои списки", "lists")]);
    reply(text, buttons)
}

/// Пришли по кнопке над меню: `/start` с меткой Telegram отправляет сам.
pub fn from_menu_button(text: &str) -> bool {
    matches!(text, "/start new" | "/start lists" | "/start help")
}

/// Ответ на сообщение в личке. `name` — имя бота.
pub fn on_text(store: &mut Store, name: &str, user: i64, text: &str) -> Result<Reply> {
    if text.starts_with('/') {
        store.stop_editing(user)?;
        let mut words = text.split_whitespace();
        let command = words.next().unwrap_or_default();
        let command = command.split('@').next().unwrap_or_default();
        return match (command, words.next()) {
            ("/new", _) | ("/start", Some("new")) => Ok(new_list()),
            ("/lists", _) | ("/start", Some("lists")) => all_lists(store, user),
            // Нужен владельцу бота для ADMIN_ID, поэтому в меню команд его нет.
            ("/id", _) => Ok(reply(format!("Твой id: <code>{user}</code>"), vec![])),
            _ => Ok(start(name)),
        };
    }
    let draft = match draft::parse(text) {
        Ok(draft) => draft,
        Err(problem) => {
            let mut reply = new_list();
            reply.text = format!("{problem}\n\n{FORMAT}");
            return Ok(reply);
        }
    };
    let (id, note) = match store.save(user, &draft)? {
        Saved::Created(id) => (id, "✅ Сохранено\n\n".to_owned()),
        Saved::Replaced(id, old) => {
            let old = draft::unparse(&old.name, old.items.iter().map(|i| i.text.as_str()));
            // Замена могла быть случайной, поэтому прежний список показываем целиком.
            // Два длинных списка в одно сообщение не влезут: тогда обходимся без него.
            let note = if old.chars().count() < 1000 {
                format!(
                    "✅ Такой список уже был, заменил варианты. Раньше было:\n<code>{}</code>\n\n",
                    escape(&old)
                )
            } else {
                "✅ Такой список уже был, заменил варианты.\n\n".to_owned()
            };
            (id, note)
        }
        Saved::TooMany => {
            let text = format!("Больше {MAX_LISTS} списков хранить нельзя. Удали ненужный.");
            return Ok(reply(text, vec![vec![button("📋 Мои списки", "lists")]]));
        }
        Saved::NameTaken => {
            let text = "Список с таким названием уже есть. Отправь ещё раз с другим.";
            return Ok(reply(text.into(), vec![]));
        }
    };
    match store.list(user, id)? {
        Some(list) => Ok(one_list(&list, name, &note)),
        None => all_lists(store, user),
    }
}

/// Нажатие кнопки: сообщение с ней заменяется на ответ.
pub fn on_button(store: &Store, name: &str, user: i64, data: &str) -> Result<Reply> {
    store.stop_editing(user)?;
    if data == "new" {
        return Ok(new_list());
    }
    let (action, id) = data.split_once(':').unwrap_or((data, ""));
    let id = id.parse().unwrap_or(0);
    let Some(list) = store.list(user, id)? else {
        return all_lists(store, user);
    };
    match action {
        "edit" => {
            store.start_editing(user, id)?;
            let old = draft::unparse(&list.name, list.items.iter().map(|i| i.text.as_str()));
            return Ok(reply(
                format!(
                    "Нажми на список, чтобы скопировать, исправь и отправь мне:\n\n<code>{}</code>",
                    escape(&old)
                ),
                vec![vec![button("Отмена", format!("open:{id}"))]],
            ));
        }
        "delete" => {
            return Ok(reply(
                format!("Удалить список <b>{}</b>?", escape(&list.name)),
                vec![vec![
                    button("🗑 Удалить", format!("delete-yes:{id}")),
                    button("Отмена", format!("open:{id}")),
                ]],
            ));
        }
        "delete-yes" => {
            store.delete(user, id)?;
            return all_lists(store, user);
        }
        "knockout" => store.set_knockout(user, id, true)?,
        "usual" => store.set_knockout(user, id, false)?,
        "reset" => store.reset(user, id)?,
        _ => {}
    }
    match store.list(user, id)? {
        Some(list) => Ok(one_list(&list, name, "")),
        None => all_lists(store, user),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(reply: &Reply) -> Vec<String> {
        let rows = reply.buttons.inline_keyboard.iter().flatten();
        rows.filter_map(|button| button.callback_data.clone())
            .collect()
    }

    #[test]
    fn full_story() {
        let mut store = Store::in_memory();
        let say = |store: &mut Store, text: &str| on_text(store, "bot", 1, text).unwrap();
        assert!(say(&mut store, "/start").text.contains("@bot обед"));
        assert!(say(&mut store, "/start new").text.contains("Отправь одним"));
        assert!(say(&mut store, "/lists").text.contains("пока нет"));
        assert_eq!(say(&mut store, "/id").text, "Твой id: <code>1</code>");
        assert!(say(&mut store, "привет").text.starts_with("Не понял"));

        let saved = say(&mut store, "Обед: <b>, суши, рамен");
        assert!(saved.text.contains("1. &lt;b&gt;\n2. суши"));
        assert_eq!(data(&saved), ["edit:1", "delete:1", "knockout:1", "lists"]);
        let share = &saved.buttons.inline_keyboard[0][0].switch_inline_query;
        assert_eq!(share.as_deref(), Some("Обед"));
        let share = &saved.buttons.inline_keyboard[0][1].switch_inline_query;
        assert_eq!(share.as_deref(), Some("перемешай Обед"));

        let press = |store: &Store, data: &str| on_button(store, "bot", 1, data).unwrap();
        assert!(press(&store, "knockout:1").text.contains("Осталось 3 из 3"));
        store.knock_out(1, 2).unwrap();
        assert!(press(&store, "open:1").text.contains("3. <s>суши</s>"));
        assert!(press(&store, "reset:1").text.contains("Осталось 3 из 3"));
        assert!(!press(&store, "usual:1").text.contains("вылет"));

        assert!(
            press(&store, "edit:1")
                .text
                .contains("Обед:\n&lt;b&gt;\nсуши")
        );
        assert!(say(&mut store, "Кафе: а, б").text.contains("<b>Кафе</b>"));
        assert_eq!(store.lists(1).unwrap().len(), 1);

        // Отмена правки: следующее сообщение создаёт новый список.
        press(&store, "edit:1");
        press(&store, "open:1");
        say(&mut store, "Ужин: а, б");
        assert_eq!(store.lists(1).unwrap().len(), 2);
        let replaced = say(&mut store, "ужин: в, г").text;
        assert!(replaced.contains("Раньше было:\n<code>Ужин:\nа\nб</code>"));

        assert!(press(&store, "delete:1").text.contains("Удалить список"));
        assert_eq!(store.lists(1).unwrap().len(), 2);
        press(&store, "delete-yes:1");
        assert_eq!(store.lists(1).unwrap().len(), 1);
        // Кнопка от удалённого списка и мусор показывают все списки.
        for old in ["open:1", "lists", "чушь", "open:x"] {
            assert!(press(&store, old).text.contains("Твои списки"), "{old}");
        }
    }

    #[test]
    fn longest_list_fits_message() {
        let mut store = Store::in_memory();
        let items = vec!["я".repeat(25); 100].join("\n");
        for text in [format!("Обед\n{items}"), format!("Обед\n{items}")] {
            let shown = on_text(&mut store, "na_avos_bot", 1, &text).unwrap().text;
            assert!(shown.chars().count() < 4096);
        }
        let knockout = on_button(&store, "na_avos_bot", 1, "knockout:1").unwrap();
        assert!(knockout.text.chars().count() < 4096);
    }
}
