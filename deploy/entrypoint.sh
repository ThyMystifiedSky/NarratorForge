#!/bin/sh
# Container start: run as PUID:PGID (Unraid's nobody:users by default) with /data owned by
# them, and make an API token on first start if none was given.
set -eu

PUID="${PUID:-99}"
PGID="${PGID:-100}"
TOKEN_FILE=/data/api-token

if [ "$(id -u)" = "0" ]; then
    if [ "$(stat -c %u:%g /data)" != "$PUID:$PGID" ]; then
        echo "Giving /data to user $PUID, group $PGID."
        chown -R "$PUID:$PGID" /data
    fi
fi

if [ -z "${NARRATORFORGE_API_TOKEN:-}" ]; then
    if [ ! -s "$TOKEN_FILE" ]; then
        (umask 077 && tr -dc 'A-Za-z0-9' </dev/urandom | head -c 40 >"$TOKEN_FILE")
        if [ "$(id -u)" = "0" ]; then
            chown "$PUID:$PGID" "$TOKEN_FILE"
        fi
        echo "No NARRATORFORGE_API_TOKEN was set, so one was made. Sign in to the web UI with:"
        echo "    $(cat "$TOKEN_FILE")"
        echo "It is kept in api-token in the app data folder."
    else
        echo "Sign in with the token in api-token in the app data folder."
    fi
    NARRATORFORGE_API_TOKEN="$(cat "$TOKEN_FILE")"
    export NARRATORFORGE_API_TOKEN
fi

if [ "$(id -u)" = "0" ]; then
    exec setpriv --reuid="$PUID" --regid="$PGID" --clear-groups -- "$@"
fi
exec "$@"
