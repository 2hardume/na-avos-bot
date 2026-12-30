#!/usr/bin/env bash
# Ставит релиз na-avos-bot с GitHub и перезапускает сервис.
#
#   sudo /opt/na-avos-bot/update.sh            последний релиз
#   sudo /opt/na-avos-bot/update.sh v0.1.0     конкретный релиз
#
# Если новая версия не запустилась, возвращает предыдущую.
set -euo pipefail

REPO="2hardume/na-avos-bot"
APP_DIR="/opt/na-avos-bot"
CONF_DIR="/etc/na-avos-bot"
SERVICE="na-avos-bot"
KEEP=3

die() { echo "Ошибка: $*" >&2; exit 1; }
[ "$(id -u)" -eq 0 ] || die "запусти через sudo"
[ -s "$CONF_DIR/env" ] || die "нет файла $CONF_DIR/env с BOT_TOKEN"

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# Делает релиз текущим и проверяет, что процесс живёт, а не перезапускается по кругу.
activate() {
  ln -sfn "$1" "$APP_DIR/current"
  install -m 644 "$1/$SERVICE.service" "/etc/systemd/system/$SERVICE.service"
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

if ! activate "$TARGET"; then
  journalctl -u "$SERVICE" -n 10 --no-pager -o cat >&2 || true
  if [ -d "$PREVIOUS" ] && [ "$PREVIOUS" != "$TARGET" ]; then
    activate "$PREVIOUS" || die "$TAG не запустился, и ${PREVIOUS##*/} тоже"
    die "$TAG не запустился, вернул ${PREVIOUS##*/}"
  fi
  systemctl disable --now --quiet "$SERVICE"
  die "$TAG не запустился, сервис остановлен"
fi
echo "Готово: работает $TAG"

# Храним несколько последних релизов, текущий и предыдущий не трогаем.
find "$APP_DIR/releases" -mindepth 1 -maxdepth 1 -type d -printf '%T@ %p\n' |
  sort -rn | tail -n +$((KEEP + 1)) | cut -d' ' -f2- |
  while read -r old; do
    [ "$old" = "$TARGET" ] || [ "$old" = "$PREVIOUS" ] || rm -rf "$old"
  done
