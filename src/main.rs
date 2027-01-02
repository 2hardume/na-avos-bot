mod draft;
mod logic;
mod private;
mod store;

use std::path::PathBuf;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use frankenstein::client_ureq::Bot;
use frankenstein::inline_mode::{
    ChosenInlineResult, InlineQuery, InlineQueryResult, InlineQueryResultArticle,
    InlineQueryResultsButton, InputMessageContent, InputRichMessageContent,
};
use frankenstein::methods::{
    AnswerCallbackQueryParams, AnswerInlineQueryParams, DeleteMessageParams, EditMessageTextParams,
    GetUpdatesParams, SendMessageParams, SetMyCommandsParams, SetMySettingsParams,
};
use frankenstein::types::{
    AllowedUpdate, BotCommand, CallbackQuery, ChatType, MaybeInaccessibleMessage, Message,
    ReplyMarkup,
};
use frankenstein::updates::UpdateContent;
use frankenstein::{Error, TelegramApi};

use store::Store;

const POLL_SECONDS: u32 = 50;
/// Telegram сам скачивает картинки для меню, поэтому ссылка должна быть публичной.
const ICONS: &str = "https://raw.githubusercontent.com/2hardume/na-avos-bot/main/assets/icons";

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("{0}")]
    Telegram(#[from] Error),
    #[error("база: {0}")]
    Store(#[from] rusqlite::Error),
}

struct App {
    bot: Bot,
    name: String,
    store: Store,
}

impl App {
    fn on_inline(&self, query: &InlineQuery) -> Result<(), Failure> {
        let lists = self.store.lists(query.from.id as i64)?;
        let menu = logic::menu(&query.query, &lists);
        let results = menu
            .choices
            .into_iter()
            .map(|choice| {
                let content = InputRichMessageContent::builder()
                    .rich_message(choice.message)
                    .build();
                InlineQueryResult::Article(
                    InlineQueryResultArticle::builder()
                        .id(choice.id)
                        .title(choice.title)
                        .description(choice.description)
                        .thumbnail_url(format!("{ICONS}/{}.png", choice.icon))
                        .input_message_content(InputMessageContent::Rich(content))
                        .build(),
                )
            })
            .collect();
        // Кнопка над меню открывает личку с ботом.
        let button = if let Some(hint) = menu.hint {
            Some((hint, "help"))
        } else if !query.query.trim().is_empty() {
            None
        } else if lists.is_empty() {
            Some(("➕ Создать свой список".into(), "new"))
        } else {
            Some(("📋 Мои списки".into(), "lists"))
        };
        let button = button.map(|(text, parameter)| {
            InlineQueryResultsButton::builder()
                .text(text)
                .start_parameter(parameter)
                .build()
        });
        let params = AnswerInlineQueryParams::builder()
            .inline_query_id(&query.id)
            .results(results)
            .maybe_button(button)
            .cache_time(0) // иначе Telegram будет повторять один и тот же результат
            .is_personal(true)
            .build();
        self.bot.answer_inline_query(&params)?;
        Ok(())
    }

    /// Человек отправил результат. Только теперь вариант выбывает.
    fn on_chosen(&mut self, chosen: &ChosenInlineResult) -> Result<(), Failure> {
        let user = chosen.from.id as i64;
        let Some((kind, id)) = chosen.result_id.split_at_checked(1) else {
            return Ok(());
        };
        match (kind, id.parse()) {
            ("k", Ok(item)) => self.store.knock_out(user, item)?,
            ("r", Ok(list)) => self.store.reset(user, list)?,
            _ => {}
        }
        Ok(())
    }

    fn on_message(&mut self, message: &Message) -> Result<(), Failure> {
        let (Some(user), Some(text)) = (&message.from, &message.text) else {
            return Ok(());
        };
        // Сообщения, отправленные через самого бота, списками не считаем.
        if message.chat.type_field != ChatType::Private || message.via_bot.is_some() {
            return Ok(());
        }
        let reply = private::on_text(&mut self.store, &self.name, user.id as i64, text)?;
        let params = SendMessageParams::builder()
            .chat_id(message.chat.id)
            .text(reply.text)
            .parse_mode(private::PARSE_MODE)
            .reply_markup(ReplyMarkup::InlineKeyboardMarkup(reply.buttons))
            .build();
        self.bot.send_message(&params)?;
        // Команду отправил Telegram, а не человек, в чате она лишняя.
        if private::from_menu_button(text) {
            let command = DeleteMessageParams::builder()
                .chat_id(message.chat.id)
                .message_id(message.message_id)
                .build();
            self.bot.delete_message(&command)?;
        }
        Ok(())
    }

    fn on_button(&self, press: &CallbackQuery) -> Result<(), Failure> {
        // Без этого ответа кнопка у человека продолжит крутиться.
        let done = AnswerCallbackQueryParams::builder()
            .callback_query_id(&press.id)
            .build();
        let answered = self.bot.answer_callback_query(&done);
        if let (Some(MaybeInaccessibleMessage::Message(message)), Some(data)) =
            (&press.message, &press.data)
        {
            let user = press.from.id as i64;
            let reply = private::on_button(&self.store, &self.name, user, data)?;
            let params = EditMessageTextParams::builder()
                .chat_id(message.chat.id)
                .message_id(message.message_id)
                .text(reply.text)
                .parse_mode(private::PARSE_MODE)
                .reply_markup(reply.buttons)
                .build();
            match self.bot.edit_message_text(&params) {
                // Повторное нажатие: сообщение уже такое, менять нечего.
                Err(Error::Api(error)) if error.description.contains("not modified") => {}
                result => drop(result?),
            }
        }
        answered?;
        Ok(())
    }

    fn handle(&mut self, update: &UpdateContent) -> Result<(), Failure> {
        match update {
            UpdateContent::InlineQuery(query) => self.on_inline(query),
            UpdateContent::ChosenInlineResult(chosen) => self.on_chosen(chosen),
            UpdateContent::Message(message) => self.on_message(message),
            UpdateContent::CallbackQuery(press) => self.on_button(press),
            _ => Ok(()),
        }
    }

    /// Настройки бота в Telegram: меню команд и сообщения о том, что отправили.
    fn set_up(&self) -> Result<(), Error> {
        let command = |command: &str, description: &str| {
            BotCommand::builder()
                .command(command)
                .description(description)
                .build()
        };
        let commands = SetMyCommandsParams::builder()
            .commands(vec![
                command("lists", "Мои списки"),
                command("new", "Создать список"),
                command("start", "Как пользоваться"),
            ])
            .build();
        self.bot.set_my_commands(&commands)?;
        // Нужно для списков на вылет: 1 значит «сообщать о каждой отправке».
        let settings = SetMySettingsParams::builder()
            .inline_feedback_share_denominator(1)
            .build();
        self.bot.set_my_settings(&settings)?;
        Ok(())
    }

    fn run(&mut self, hide_token: impl Fn(String) -> String) -> ! {
        let mut params = GetUpdatesParams::builder()
            .timeout(POLL_SECONDS)
            .allowed_updates(vec![
                AllowedUpdate::InlineQuery,
                AllowedUpdate::ChosenInlineResult,
                AllowedUpdate::Message,
                AllowedUpdate::CallbackQuery,
            ])
            .build();
        loop {
            let updates = match self.bot.get_updates(&params) {
                Ok(response) => response.result,
                Err(error) => {
                    let error = hide_token(error.to_string());
                    eprintln!("Не удалось получить обновления: {error}");
                    sleep(Duration::from_secs(3));
                    continue;
                }
            };
            for update in updates {
                params.offset = Some(i64::from(update.update_id) + 1);
                if let Err(error) = self.handle(&update.content) {
                    eprintln!("Не удалось ответить: {}", hide_token(error.to_string()));
                }
            }
        }
    }
}

fn main() -> ExitCode {
    dotenvy::dotenv().ok();
    let token = std::env::var("BOT_TOKEN").unwrap_or_default();
    let token = token.trim();
    if token.is_empty() {
        eprintln!("Не задан BOT_TOKEN: впиши токен от @BotFather в файл .env");
        return ExitCode::FAILURE;
    }
    // На сервере папку для данных создаёт systemd (StateDirectory).
    let directory = std::env::var_os("STATE_DIRECTORY").unwrap_or_default();
    let path = PathBuf::from(directory).join("bot.db");
    let store = match Store::open(&path) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("Не удалось открыть базу {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let api = std::env::var("BOT_API_URL").unwrap_or("https://api.telegram.org".into());
    let agent = ureq::Agent::new_with_config(
        ureq::config::Config::builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(u64::from(POLL_SECONDS) + 15)))
            .build(),
    );
    let bot = Bot::builder()
        .api_url(format!("{api}/bot{token}"))
        .request_agent(agent)
        .build();
    // Токен входит в адрес запроса, в логи он попасть не должен.
    let hide_token = |error: String| error.replace(token, "<токен>");

    let me = match bot.get_me() {
        Ok(response) => response.result,
        Err(error) => {
            let error = hide_token(error.to_string());
            eprintln!("Telegram не принял запрос: {error}");
            return ExitCode::FAILURE;
        }
    };
    if !me.supports_inline_queries {
        eprintln!("Inline-режим выключен. Включи его: @BotFather → /setinline");
    }
    let mut app = App {
        bot,
        name: me.username.unwrap_or_default(),
        store,
    };
    if let Err(error) = app.set_up() {
        eprintln!(
            "Не удалось настроить бота, списки на вылет могут не вычёркиваться: {}",
            hide_token(error.to_string())
        );
    }
    println!("Бот @{} запущен", app.name);
    app.run(hide_token)
}
