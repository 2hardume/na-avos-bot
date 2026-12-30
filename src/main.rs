mod logic;

use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use frankenstein::client_ureq::Bot;
use frankenstein::inline_mode::{
    InlineQuery, InlineQueryResult, InlineQueryResultArticle, InputMessageContent,
    InputRichMessageContent,
};
use frankenstein::methods::{AnswerInlineQueryParams, GetUpdatesParams, SendMessageParams};
use frankenstein::types::{AllowedUpdate, Message};
use frankenstein::updates::UpdateContent;
use frankenstein::{Error, ParseMode, TelegramApi};

const POLL_SECONDS: u32 = 50;

fn help(name: &str) -> String {
    format!(
        "Я работаю прямо в любом чате. Набери там:

<code>@{name}</code> — число от 1 до 100 или да/нет
<code>@{name} 20</code> — число от 1 до 20
<code>@{name} 5-15</code> — число от 5 до 15
<code>@{name} идём гулять?</code> — да или нет
<code>@{name} пицца, суши, бургер</code> — случайное из списка

Результат появится после отправки."
    )
}

fn answer_inline(bot: &Bot, query: &InlineQuery) -> Result<(), Error> {
    let results = logic::choices(&query.query)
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
                    .input_message_content(InputMessageContent::Rich(content))
                    .build(),
            )
        })
        .collect();
    let params = AnswerInlineQueryParams::builder()
        .inline_query_id(&query.id)
        .results(results)
        .cache_time(0) // иначе Telegram будет повторять один и тот же результат
        .is_personal(true)
        .build();
    bot.answer_inline_query(&params).map(drop)
}

fn answer_message(bot: &Bot, name: &str, message: &Message) -> Result<(), Error> {
    let command = message.text.as_deref().unwrap_or_default();
    if command.split_whitespace().next() != Some("/start") {
        return Ok(());
    }
    let params = SendMessageParams::builder()
        .chat_id(message.chat.id)
        .text(help(name))
        .parse_mode(ParseMode::Html)
        .build();
    bot.send_message(&params).map(drop)
}

fn run(bot: &Bot, name: &str, hide_token: impl Fn(&Error) -> String) -> ! {
    let mut params = GetUpdatesParams::builder()
        .timeout(POLL_SECONDS)
        .allowed_updates(vec![AllowedUpdate::InlineQuery, AllowedUpdate::Message])
        .build();
    loop {
        let updates = match bot.get_updates(&params) {
            Ok(response) => response.result,
            Err(error) => {
                eprintln!("Не удалось получить обновления: {}", hide_token(&error));
                sleep(Duration::from_secs(3));
                continue;
            }
        };
        for update in updates {
            params.offset = Some(i64::from(update.update_id) + 1);
            let result = match &update.content {
                UpdateContent::InlineQuery(query) => answer_inline(bot, query),
                UpdateContent::Message(message) => answer_message(bot, name, message),
                _ => Ok(()),
            };
            if let Err(error) = result {
                eprintln!("Не удалось ответить: {}", hide_token(&error));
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
    let hide_token = |error: &Error| error.to_string().replace(token, "<токен>");

    let me = match bot.get_me() {
        Ok(response) => response.result,
        Err(error) => {
            eprintln!("Telegram не принял запрос: {}", hide_token(&error));
            return ExitCode::FAILURE;
        }
    };
    let name = me.username.unwrap_or_default();
    if !me.supports_inline_queries {
        eprintln!("Inline-режим выключен. Включи его: @BotFather → /setinline");
    }
    println!("Бот @{name} запущен");
    run(&bot, &name, hide_token)
}
