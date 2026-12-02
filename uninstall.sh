#!/bin/bash
# Turns off the WarpOss hook for the Antigravity CLI (agy): removes the "warposs" entry from
# ~/.gemini/config/hooks.json (after a backup) and the hook script. Other hooks stay as they are.
set -euo pipefail

AGY_HOOKS="${WARPOSS_AGY_HOOKS_FILE:-$HOME/.gemini/config/hooks.json}"
DEST_DIR="${WARPOSS_AGY_HOOK_DIR:-$HOME/.warp-oss/agy-hooks}"
BACKUP_DIR="${WARPOSS_BACKUP_DIR:-$HOME/SideProjects/warp-custom/backups}"
HOOK_DST="$DEST_DIR/warposs-agy-hook.sh"
ENTRY="warposs"

fail() { echo "Stopped. agy's hooks were not changed: $*" >&2; exit 1; }
command -v jq >/dev/null 2>&1 || fail "jq is not installed."

if [ -e "$AGY_HOOKS" ] && jq -e --arg entry "$ENTRY" 'type == "object" and has($entry)' "$AGY_HOOKS" >/dev/null 2>&1; then
    mkdir -p "$BACKUP_DIR"
    BACKUP="$BACKUP_DIR/agy-hooks-before-warposs-uninstall-$(date -u +%Y%m%d-%H%M%S).json"
    cp -p "$AGY_HOOKS" "$BACKUP"
    echo "Backup: $BACKUP"
    TMP="$AGY_HOOKS.warposs-tmp"
    jq --arg entry "$ENTRY" 'del(.[$entry])' "$AGY_HOOKS" > "$TMP" || { rm -f "$TMP"; fail "could not build the new hooks file."; }
    if [ "$(jq -S --arg entry "$ENTRY" 'del(.[$entry])' "$AGY_HOOKS")" != "$(jq -S . "$TMP")" ]; then
        rm -f "$TMP"
        fail "removing the entry would change other hooks."
    fi
    if [ -L "$AGY_HOOKS" ]; then
        cat "$TMP" > "$AGY_HOOKS" && rm -f "$TMP"
    else
        MODE=$(stat -c %a "$AGY_HOOKS" 2>/dev/null || stat -f %Lp "$AGY_HOOKS")
        chmod "$MODE" "$TMP"
        mv "$TMP" "$AGY_HOOKS"
    fi
    echo "Removed the warposs entry. Entries now: $(jq -r 'keys | join(", ")' "$AGY_HOOKS")"
else
    echo "agy's hooks file has no warposs entry; nothing to remove there."
fi
if [ -e "$HOOK_DST" ]; then
    rm -f "$HOOK_DST"
    rmdir "$DEST_DIR" 2>/dev/null || true
    echo "Removed $HOOK_DST"
fi
# The hook's notes on running agy processes (one tiny file each).
STATE_DIR="${TMPDIR:-/tmp}/warposs-agy-hook"
if [ -d "$STATE_DIR" ]; then
    rm -f "$STATE_DIR"/* 2>/dev/null || true
    rmdir "$STATE_DIR" 2>/dev/null || true
fi
echo "Done. Restart an agy that is already running to drop the hook."
