# Запуск, сервер и код

[← О боте](../README.md)

## Запуск у себя

1. Создай бота в [@BotFather](https://t.me/BotFather) и включи inline-режим: `/setinline`.
2. Установи [Rust](https://rustup.rs) и компилятор C, он нужен для SQLite.
3. В папке репозитория:
   ```
   cp .env.example .env      # впиши токен после BOT_TOKEN=
   cargo run
   ```

Списки появятся в файле `bot.db` рядом. Тесты: `cargo test`.
С одним токеном может работать только одна копия бота.

## Установка на сервер

Нужен Linux x86_64 с systemd. Порты и веб-сервер боту не нужны.

```
curl -fsSL https://raw.githubusercontent.com/2hardume/na-avos-bot/main/deploy/update.sh -o update.sh
sudo install -D -m 755 update.sh /opt/na-avos-bot/update.sh
sudo install -d -m 700 /etc/na-avos-bot
sudo nano /etc/na-avos-bot/env           # BOT_TOKEN=токен от @BotFather
sudo /opt/na-avos-bot/update.sh
```

Скрипт ставит последний [релиз](https://github.com/2hardume/na-avos-bot/releases) и запускает
сервис. Если новая версия не запустится, вернётся предыдущая.
Конкретная версия: `sudo /opt/na-avos-bot/update.sh v0.1.0`.

Логи: `journalctl -u na-avos-bot -f`.
Списки лежат в `/var/lib/na-avos-bot/bot.db`, обновления их не трогают.

### Обновления

Новый релиз сервер находит и ставит сам, проверяя их раз в 10 минут. Неудачный он пробует
один раз. Обновить сразу: `sudo /opt/na-avos-bot/update.sh`. Отключить автообновление до
следующей ручной установки: `sudo systemctl disable --now na-avos-bot-update.timer`.

### Сообщения о падении

Бот напишет тебе, если упал, поднялся после сбоя или обновился сам. Отправь ему `/id`
и добавь ответ в `/etc/na-avos-bot/env` строкой `ADMIN_ID=...`. Проверка:
`sudo /opt/na-avos-bot/alert.sh send "Проверка"`.

Если выключится весь сервер или у него пропадёт интернет, сообщения не будет.

### Свой форк

Чтобы ставить релизы своего форка, поменяй `REPO` в `deploy/update.sh`.

## Релиз

**Actions → Release → Run workflow.** GitHub прогонит тесты, соберёт статический
бинарник и выложит его в Releases. Номер версии увеличится сам.

## Код

- `src/logic.rs`: разбор запроса и вид ответов
- `src/private.rs`: личный чат и кнопки
- `src/draft.rs`: разбор сообщения со списком
- `src/store.rs`: списки в SQLite
- `src/main.rs`: общение с Telegram
- `assets/icons`: картинки для меню
- `assets/readme`: картинки для README

Вариант вычёркивается «на вылет», когда сообщение отправлено: Telegram присылает об этом
`chosen_inline_result`. Нужную настройку бот включает сам при запуске.
Запросы `2 из обед` и `перемешай обед` берут весь список и никого не вычёркивают.
