#!/usr/bin/env bash
# Ставит релиз na-avos-bot с GitHub и перезапускает сервис.
#
#   sudo /opt/na-avos-bot/update.sh            последний релиз
#   sudo /opt/na-avos-bot/update.sh v0.1.0     конкретный релиз
#
# С ключом --auto его раз в 10 минут запускает таймер na-avos-bot-update. Каждый новый релиз
# он пробует один раз: неудачный или отменённый вручную сам обратно не поставит.
#
# Если новая версия не запустилась, возвращает предыдущую.
set -euo pipefail

REPO="2hardume/na-avos-bot"
APP_DIR="/opt/na-avos-bot"
CONF_DIR="/etc/na-avos-bot"
SERVICE="na-avos-bot"
KEEP=3
SEEN="$APP_DIR/last-release" # последний релиз, который уже пробовали поставить

AUTO=""
if [ "${1:-}" = --auto ]; then AUTO=1; shift; fi

# При автообновлении итог приходит владельцу в Telegram.
tell() {
  [ -n "$AUTO" ] && [ -x "$APP_DIR/alert.sh" ] || return 0
  "$APP_DIR/alert.sh" send "$1" || true
}
die() { echo "Ошибка: $*" >&2; exit 1; }
fail() { tell "🔴 Обновление: $*"; die "$*"; }
[ "$(id -u)" -eq 0 ] || die "запусти через sudo"
[ -s "$CONF_DIR/env" ] || die "нет файла $CONF_DIR/env с BOT_TOKEN"

# Два обновления сразу не запускаем.
exec 9> "/run/$SERVICE.update.lock"
if ! flock -n 9; then
  [ -z "$AUTO" ] || exit 0
  die "обновление уже идёт, попробуй через минуту"
fi

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# Делает релиз текущим и проверяет, что процесс живёт, а не перезапускается по кругу.
activate() {
  ln -sfn "$1" "$APP_DIR/current"
  # Скрипты и файлы systemd приезжают вместе с релизом. В релизах до v0.3 был только сервис.
  install -m 644 "$1/$SERVICE"*.service "/etc/systemd/system/"
  if [ -f "$1/$SERVICE-update.timer" ]; then
    install -m 644 "$1/$SERVICE-update.timer" "/etc/systemd/system/"
    install -m 755 "$1/alert.sh" "$1/update.sh" "$APP_DIR/"
  fi
  systemctl daemon-reload
  systemctl enable --quiet "$SERVICE"
  systemctl restart "$SERVICE" || return 1
  local pid
  pid=$(systemctl show -p MainPID --value "$SERVICE")
  sleep 8
  systemctl is-active --quiet "$SERVICE" &&
    [ "$pid" = "$(systemctl show -p MainPID --value "$SERVICE")" ]
}

case "${1:-latest}" in
  latest) RELEASE="latest" ;;
  *) RELEASE="tags/$1" ;;
esac
curl -fsSL --retry 3 "https://api.github.com/repos/$REPO/releases/$RELEASE" > "$TMP/release.json" ||
  die "релиз не найден"
TAG=$(grep -o '"tag_name": *"[^"]*"' "$TMP/release.json" | head -n1 | cut -d'"' -f4 || true)
[ -n "$TAG" ] || die "GitHub не назвал версию релиза"

[ -z "$AUTO" ] || [ "$TAG" != "$(cat "$SEEN" 2>/dev/null)" ] || exit 0

TARGET="$APP_DIR/releases/$TAG"
PREVIOUS=$(readlink "$APP_DIR/current" || true)

if [ ! -d "$TARGET" ]; then
  echo "Скачиваю $TAG"
  curl -fsSL --retry 3 -o "$TMP/bot.tar.gz" \
    "https://github.com/$REPO/releases/download/$TAG/na-avos-bot-linux-x86_64.tar.gz"
  mkdir "$TMP/new"
  tar -xzf "$TMP/bot.tar.gz" -C "$TMP/new" --no-same-owner
  chmod 755 "$TMP/new"
  mkdir -p "$APP_DIR/releases"
  mv "$TMP/new" "$TARGET"
fi

# Без Telegram не запустится и исправный релиз. Таймер попробует позже.
[ -z "$AUTO" ] || curl -sS --max-time 20 -o /dev/null https://api.telegram.org ||
  die "Telegram недоступен, обновление отложено"

[ "$RELEASE" != latest ] || echo "$TAG" > "$SEEN"

if [ -n "$AUTO" ] && [ "$PREVIOUS" = "$TARGET" ]; then exit 0; fi

# Пока новая версия проверяется, о её падениях сообщаем сами, а alert.sh молчит.
exec 8> "/run/$SERVICE.activate.lock"
flock 8

if ! activate "$TARGET"; then
  journalctl -u "$SERVICE" -n 10 --no-pager -o cat >&2 || true
  if [ -d "$PREVIOUS" ] && [ "$PREVIOUS" != "$TARGET" ]; then
    activate "$PREVIOUS" || fail "$TAG не запустился, и ${PREVIOUS##*/} тоже. Бот не работает"
    fail "$TAG не запустился, вернул ${PREVIOUS##*/}"
  fi
  systemctl disable --now --quiet "$SERVICE"
  fail "$TAG не запустился, сервис остановлен"
fi
if [ -f "$TARGET/$SERVICE-update.timer" ]; then
  systemctl enable --now --quiet "$SERVICE-update.timer"
fi
echo "Готово: работает $TAG"
tell "✅ Бот обновлён до $TAG
https://github.com/$REPO/releases/tag/$TAG"

# Храним несколько последних релизов, текущий и предыдущий не трогаем.
find "$APP_DIR/releases" -mindepth 1 -maxdepth 1 -type d -printf '%T@ %p\n' |
  sort -rn | tail -n +$((KEEP + 1)) | cut -d' ' -f2- |
  while read -r old; do
    [ "$old" = "$TARGET" ] || [ "$old" = "$PREVIOUS" ] || rm -rf "$old"
  done
