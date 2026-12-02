#!/bin/bash
# Turns on the WarpOss hook for the Antigravity CLI (agy), see warposs-agy-hook.sh.
#
#   bash install.sh      install, or update an earlier install (safe to run again)
#
# What it does:
#   1. Runs the hook's tests. If one fails, it stops and changes nothing.
#   2. Saves a copy of agy's hooks file (~/.gemini/config/hooks.json) in
#      ~/SideProjects/warp-custom/backups.
#   3. Copies the hook to ~/.warp-oss/agy-hooks/ and adds one entry named "warposs" to agy's
#      hooks file, after checking that every other hook in it stays exactly as it is.
# agy reads its hooks when it starts, so an agy that is already running needs a restart.
# Undo: bash uninstall.sh
set -euo pipefail

SRC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
AGY_HOOKS="${WARPOSS_AGY_HOOKS_FILE:-$HOME/.gemini/config/hooks.json}"
DEST_DIR="${WARPOSS_AGY_HOOK_DIR:-$HOME/.warp-oss/agy-hooks}"
BACKUP_DIR="${WARPOSS_BACKUP_DIR:-$HOME/SideProjects/warp-custom/backups}"
HOOK_NAME="warposs-agy-hook.sh"
HOOK_SRC="$SRC_DIR/$HOOK_NAME"
HOOK_DST="$DEST_DIR/$HOOK_NAME"
ENTRY="warposs"

fail() { echo "Stopped. agy's hooks were not changed: $*" >&2; exit 1; }

command -v jq >/dev/null 2>&1 || fail "jq is not installed."
[ -f "$HOOK_SRC" ] || fail "$HOOK_SRC is missing."
case "$HOOK_DST" in *[[:space:]]*) fail "the path $HOOK_DST has a space in it." ;; esac
if [ -e "$AGY_HOOKS" ]; then
    jq -e 'type == "object"' "$AGY_HOOKS" >/dev/null 2>&1 || fail "$AGY_HOOKS is not a JSON object."
fi

# ---- 1. Tests ------------------------------------------------------------------------------
if ! TEST_OUT=$(/bin/bash "$SRC_DIR/test_hook.sh" "$HOOK_SRC" 2>&1); then
    printf '%s\n' "$TEST_OUT" | grep -v '^ok ' >&2
    fail "the hook's tests failed."
fi
printf '%s\n' "$TEST_OUT" | tail -1

# ---- 2. Backup -----------------------------------------------------------------------------
mkdir -p "$BACKUP_DIR" "$DEST_DIR" "$(dirname "$AGY_HOOKS")"
STAMP=$(date -u +%Y%m%d-%H%M%S)
if [ -e "$AGY_HOOKS" ]; then
    BACKUP="$BACKUP_DIR/agy-hooks-before-warposs-$STAMP.json"
    [ -e "$BACKUP" ] && BACKUP="${BACKUP%.json}-$$.json"
    cp -p "$AGY_HOOKS" "$BACKUP"
    echo "Backup: $BACKUP"
    OLD=$(cat "$AGY_HOOKS")
else
    BACKUP=""
    echo "agy had no hooks file yet; making one."
    OLD='{}'
fi

# ---- 3. Install ----------------------------------------------------------------------------
TMP="$AGY_HOOKS.warposs-tmp"
printf '%s' "$OLD" | jq --arg hook "$HOOK_DST" --arg entry "$ENTRY" '
    .[$entry] = {
        SessionStart:  [ { type: "command", command: ($hook + " SessionStart"),  timeout: 5 } ],
        PreInvocation: [ { type: "command", command: ($hook + " PreInvocation"), timeout: 5 } ],
        Stop:          [ { type: "command", command: ($hook + " Stop"),          timeout: 5 } ]
    }' > "$TMP" || { rm -f "$TMP"; fail "could not build the new hooks file."; }

# The new file must equal the old one apart from the "warposs" entry.
OLD_REST=$(printf '%s' "$OLD" | jq -S --arg entry "$ENTRY" 'del(.[$entry])')
NEW_REST=$(jq -S --arg entry "$ENTRY" 'del(.[$entry])' "$TMP")
OURS=$(jq --arg entry "$ENTRY" '.[$entry] | keys | length' "$TMP")
if [ "$OLD_REST" != "$NEW_REST" ] || [ "$OURS" != "3" ]; then
    rm -f "$TMP"
    fail "the new hooks file would change more than the warposs entry."
fi

cp "$HOOK_SRC" "$HOOK_DST.tmp" && chmod 755 "$HOOK_DST.tmp" && mv "$HOOK_DST.tmp" "$HOOK_DST"
if [ -L "$AGY_HOOKS" ]; then
    cat "$TMP" > "$AGY_HOOKS" && rm -f "$TMP"      # write through the link, keep it a link
else
    if [ -e "$AGY_HOOKS" ]; then
        MODE=$(stat -c %a "$AGY_HOOKS" 2>/dev/null || stat -f %Lp "$AGY_HOOKS")
        chmod "$MODE" "$TMP"
    fi
    mv "$TMP" "$AGY_HOOKS"
fi
if ! jq -e --arg entry "$ENTRY" '.[$entry].PreInvocation | length == 1' "$AGY_HOOKS" >/dev/null 2>&1; then
    echo "Warning: the hooks file did not read back as expected." >&2
    [ -n "$BACKUP" ] && echo "Restore it with: cp \"$BACKUP\" \"$AGY_HOOKS\"" >&2
    exit 1
fi

echo "Installed. Hook: $HOOK_DST"
echo "Entries in $AGY_HOOKS now: $(jq -r 'keys | join(", ")' "$AGY_HOOKS")"
echo "New agy sessions use it. Restart an agy that is already running. To undo: bash $SRC_DIR/uninstall.sh"
