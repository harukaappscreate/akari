#!/bin/bash
# Shared helper for the root setup scripts: updates /run/akari/setup.json, which
# akari-core reads and shows on the first-boot screen.
STATUS_FILE=/run/akari/setup.json

status_init() {
    mkdir -p /run/akari
    [ -s "$STATUS_FILE" ] || echo '{}' > "$STATUS_FILE"
    chmod 0644 "$STATUS_FILE"
}

# status_set key value [key value ...]
status_set() {
    status_init
    local tmp args=() k v
    tmp=$(mktemp /run/akari/.setup.XXXXXX)
    local filter='.'
    local i=0
    while [ $# -ge 2 ]; do
        k=$1 v=$2
        shift 2
        args+=(--arg "k$i" "$k" --arg "v$i" "$v")
        filter="$filter | .[\$k$i] = \$v$i"
        i=$((i + 1))
    done
    filter="$filter | .updated = now"
    if jq "${args[@]}" "$filter" "$STATUS_FILE" > "$tmp" 2>/dev/null; then
        chmod 0644 "$tmp"
        mv -f "$tmp" "$STATUS_FILE"
    else
        rm -f "$tmp"
    fi
}

status_get() {
    jq -r --arg k "$1" '.[$k] // empty' "$STATUS_FILE" 2>/dev/null
}
