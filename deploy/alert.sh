#!/usr/bin/env bash
# Пишет владельцу бота в Telegram, если бот упал. Запускает systemd, вручную нужна только проверка:
#
#   sudo /opt/na-avos-bot/alert.sh send "Проверка"
#
# Кому писать, задаёт ADMIN_ID в /etc/na-avos-bot/env. Без него сообщений не будет.
set -euo pipefail

CONF="/etc/na-avos-bot/env"
SERVICE="na-avos-bot"
REASON="/run/$SERVICE.crash"
LOCK="/run/$SERVICE.activate.lock"
STABLE=60 # сколько секунд бот должен проработать, чтобы считать его живым

setting() { sed -n "s/^$1=//p" "$CONF" | tail -n1 | tr -d "\"' \r"; }

send() {
  local token admin api
  token=$(setting BOT_TOKEN)
  admin=$(setting ADMIN_ID)
  api=$(setting BOT_API_URL)
  if [ -z "$admin" ]; then
    echo "ADMIN_ID не задан, не отправлено: $1"
    return 0
  fi
  # Адрес с токеном передаём через stdin, чтобы его не было видно в списке процессов.
  for _ in 1 2 3 4 5; do
    curl -fsS --max-time 20 -o /dev/null -K - \
      --data-urlencode "chat_id=$admin" --data-urlencode "text=${1//"$token"/<токен>}" \
      <<< "url = \"${api:-https://api.telegram.org}/bot$token/sendMessage\"" && return 0
    sleep 3
  done
  return 1
}

# Причина первого падения и последние строки журнала, повторы свёрнуты.
details() {
  echo "Причина: $1"
  echo
  journalctl _SYSTEMD_UNIT="$SERVICE.service" -n 20 --no-pager -o cat | uniq | tail -c 2500
}

state() { systemctl show -p "$1" --value "$SERVICE"; }

# Ждёт, пока бот проработает STABLE секунд подряд. Коды: 1 не дождались, 2 бота остановили вручную.
wait_stable() {
  local limit=$1 waited=0 alive=0 pid previous=""
  while [ "$waited" -lt "$limit" ]; do
    sleep 5
    waited=$((waited + 5))
    [ "$(state ActiveState)" != inactive ] || return 2
    pid=$(state MainPID)
    if [ "$pid" != 0 ] && [ "$pid" = "$previous" ]; then alive=$((alive + 5)); else alive=0; fi
    previous=$pid
    [ "$alive" -lt "$STABLE" ] || return 0
  done
  return 1
}

case "${1:-}" in
  send)
    send "${2:?нет текста}"
    ;;

  # ExecStopPost бота: выполняется после каждой остановки, в том числе обычной.
  stopped)
    [ "${SERVICE_RESULT:-success}" != success ] || exit 0
    # Пока ставится новая версия, за ботом следит update.sh.
    flock -n "$LOCK" true || exit 0
    echo "${SERVICE_RESULT}, код ${EXIT_STATUS:-неизвестен}" > "$REASON"
    # Если наблюдение уже идёт, эта команда ничего не делает: одно падение, одно сообщение.
    systemctl start --no-block "$SERVICE-alert"
    ;;

  # Сервис na-avos-bot-alert: одно сообщение о падении и ещё одно, если бот поднялся не сразу.
  watch)
    reason=$(cat "$REASON")
    code=0
    wait_stable 90 || code=$?
    case $code in
      0) send "⚠️ Бот упал, но сам перезапустился и работает.

$(details "$reason")" ;;
      2) exit 0 ;;
      *)
        # Не дошло сообщение: всё равно ждём, когда бот поднимется.
        send "🔴 Бот упал и не поднимается. Systemd продолжает его перезапускать.

$(details "$reason")" || echo "Не удалось отправить сообщение о падении" >&2
        code=0
        wait_stable 999999999 || code=$?
        [ "$code" -ne 0 ] || send "✅ Бот снова работает."
        ;;
    esac
    ;;

  *)
    echo "Использование: alert.sh send ТЕКСТ" >&2
    exit 1
    ;;
esac
