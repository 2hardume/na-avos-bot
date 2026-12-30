# На авось

Telegram-бот [@na_avos_bot](https://t.me/na_avos_bot) для случайного выбора. Вызывается в любом чате:

| Запрос | Что делает |
|---|---|
| `@na_avos_bot` | число от 1 до 100 или да/нет |
| `@na_avos_bot 20` | число от 1 до 20 |
| `@na_avos_bot 5-15`, `5 15`, `от 5 до 15` | число из диапазона |
| `@na_avos_bot идём гулять?` | да или нет |
| `@na_avos_bot пицца, суши, бургер` | случайное из списка |
| `@na_avos_bot чай или кофе` | одно из двух |

Результат виден только после отправки, чтобы нельзя было выбрать удобный.
Случайность берётся из генератора операционной системы.

Разбор запроса и вид ответов лежат в `src/logic.rs`, общение с Telegram в `src/main.rs`.

## Запуск на своём компьютере

Нужен [Rust](https://rustup.rs).

```
cp .env.example .env      # впиши токен после BOT_TOKEN=
cargo run
cargo test
```

Одновременно с одним токеном может работать только одна копия бота.
Если бот уже запущен на сервере, для проверок заведи второго в @BotFather.

## Релиз

**Actions → Release → Run workflow.** GitHub прогонит тесты, соберёт бинарник для
Linux x86_64 и выложит его в Releases. Первая версия будет `v0.1.0`.

Потом на сервере:

```
sudo /opt/na-avos-bot/update.sh
```

Скрипт поставит последний релиз. Если он не запустится, вернёт предыдущий.
Поставить конкретную версию: `sudo /opt/na-avos-bot/update.sh v0.1.0`.

## Первая установка на сервер

Нужен Linux x86_64 с systemd. Порты и nginx боту не нужны.

1. Выпусти токен GitHub: Settings → Developer settings → Fine-grained tokens.
   Доступ только к `2hardume/na-avos-bot`, право **Contents: Read-only**.
2. Скопируй скрипт со своего компьютера, из папки репозитория:
   ```
   scp deploy/update.sh ПОЛЬЗОВАТЕЛЬ@СЕРВЕР:/tmp/
   ```
3. На сервере:
   ```
   sudo install -D -m 755 /tmp/update.sh /opt/na-avos-bot/update.sh
   sudo install -d -m 700 /etc/na-avos-bot
   sudo nano /etc/na-avos-bot/env           # BOT_TOKEN=токен от @BotFather
   sudo nano /etc/na-avos-bot/deploy.env    # GITHUB_TOKEN=токен из шага 1
   sudo /opt/na-avos-bot/update.sh
   ```

Логи: `journalctl -u na-avos-bot -f`.
