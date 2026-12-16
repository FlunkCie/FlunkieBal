#!/bin/sh
# Send news to every FlunkieBal account as a notification (or to one: a friend code or username).
#   tools/news.sh "Title" "The message" [to]
# Needs FLUNKI_NEWS_KEY, read from .env in the repository root (the key the server was started with).
# FLUNKI_HTTP picks the server (default the one on this machine).
set -e
cd "$(dirname "$0")/.."
[ -n "$2" ] || { echo "usage: $0 \"Title\" \"The message\" [friend code or username]" >&2; exit 1; }
[ -f .env ] && . ./.env
[ -n "$FLUNKI_NEWS_KEY" ] || { echo "no FLUNKI_NEWS_KEY (in .env)" >&2; exit 1; }
BODY=$(python3 -c 'import json,sys; print(json.dumps({"key": sys.argv[1], "title": sys.argv[2], "text": sys.argv[3], "to": sys.argv[4]}))' "$FLUNKI_NEWS_KEY" "$1" "$2" "${3:-}")
curl -sS -X POST -H "Content-Type: application/json" --data "$BODY" "${FLUNKI_HTTP:-http://127.0.0.1:8787}/api/news"
echo
