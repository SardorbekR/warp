#!/bin/bash
# WarpOss: tells WarpOss what the Antigravity CLI (agy) is doing, the way Warp's plugins do for
# Claude Code and Codex, so an agy tab moves up when you message it and shows working / done.
#
# agy runs this from ~/.gemini/config/hooks.json with the hook's event as the first argument:
#   PreInvocation -> prompt_submit, with your message as the query, on the first model call of a
#                    message you sent (invocationNum 0, which agy resets on every message)
#   Stop          -> stop (stop_failure when agy ended on an error)
# Everything else sends nothing, including agy's helper agents (subagents): their first model call
# has an empty lastUserInput, and their Stop belongs to another conversation. When agy ends its
# reply while a helper still works (fullyIdle false), that is a stop like any other (WarpOss shows
# Claude's replies with background work as done too); agy picking your message up again when the
# helper reports back is not a new prompt, so the tab doesn't move, and its next Stop is sent.
#
# Both messages carry agy's conversation id as the session id (and its transcript path), so a
# WarpOss that resumes agy can bring the tab's chat back after a restart with
# `agy --conversation=<id>`, the command agy itself prints on /quit. Builds that don't resume agy
# ignore it.
#
# It writes Warp's agent message (OSC 777, warp://cli-agent) straight to the tab's terminal. It
# stays silent outside a Warp build, in `agy -p` (print mode, a command and not your session), and
# when there is no terminal. It always prints {} and exits 0, so it never changes what agy does.
#
# Between runs it keeps one small file per running agy (the conversation you last messaged) in
# $TMPDIR/warposs-agy-hook; files of agy processes that have ended are removed.

EVENT="${1:-}"

finish() {
    printf '{}\n'
    exit 0
}

# Read all of stdin first, so agy never waits on us.
INPUT=$(cat 2>/dev/null)

# Only inside a Warp build that reads structured agent messages (WarpOss sets this in its shells).
[ -n "${WARP_CLI_AGENT_PROTOCOL_VERSION:-}" ] || finish
case "$EVENT" in
    PreInvocation | Stop) ;;
    *) finish ;;
esac
JQ=$(command -v jq 2>/dev/null)
[ -n "$JQ" ] || JQ=/usr/bin/jq
[ -x "$JQ" ] || finish
[ -n "$INPUT" ] || finish
printf '%s' "$INPUT" | "$JQ" -e 'type == "object"' >/dev/null 2>&1 || finish

field() {
    printf '%s' "$INPUT" | "$JQ" -r "$1" 2>/dev/null
}

# Cheap filters first: most PreInvocation calls are later model calls of the same message.
QUERY_FULL=""
case "$EVENT" in
    PreInvocation)
        [ "$(field '.invocationNum // empty')" = "0" ] || finish
        QUERY_FULL=$(field '.lastUserInput // empty')
        # A helper agent's first call has no message of yours.
        [ -n "$QUERY_FULL" ] || finish
        ;;
esac
CONV=$(field '.conversationId // empty')
CONV="${CONV:--}"

# Find the agy process this hook runs under (its parent, or a few levels up if agy starts hooks
# through a shell). AGY_PID stays empty when there is none.
AGY_PID=""
AGY_PRINT_MODE=""
find_agy() {
    local pid="$PPID" i comm args word first
    set -f
    for i in 1 2 3 4 5; do
        case "$pid" in '' | *[!0-9]* | 0 | 1) break ;; esac
        comm=$(ps -o ucomm= -p "$pid" 2>/dev/null)
        comm="${comm// /}"
        args=$(ps -o args= -p "$pid" 2>/dev/null)
        first="${args%% *}"
        first="${first##*/}"
        case "$comm|$first" in
            agy\|* | agy-*\|* | antigravity*\|* | *\|agy | *\|agy-* | *\|antigravity*)
                AGY_PID="$pid"
                for word in $args; do
                    case "$word" in -p | --print | --print=*) AGY_PRINT_MODE=1 ;; esac
                done
                set +f
                return 0
                ;;
        esac
        pid=$(ps -o ppid= -p "$pid" 2>/dev/null)
        pid="${pid// /}"
    done
    set +f
    return 1
}
find_agy
# `agy -p` (print mode) is a command run in a shell or by another agent, not your session: stay
# silent, like a command in a plain shell.
[ -z "$AGY_PRINT_MODE" ] || [ -n "${WARPOSS_AGY_HOOK_SKIP_PRINT_CHECK:-}" ] || finish

# What this agy last saw: the conversation you messaged, a checksum of that message, and whether
# agy stopped while a helper was still working (so the next first call is agy picking it up again).
STATE_DIR="${WARPOSS_AGY_HOOK_STATE_DIR:-${TMPDIR:-/tmp}/warposs-agy-hook}"
STATE_KEY="${WARPOSS_AGY_HOOK_STATE_KEY:-${AGY_PID:-$PPID}}"
case "$STATE_KEY" in '' | *[!A-Za-z0-9_.-]*) finish ;; esac
STATE_FILE="$STATE_DIR/$STATE_KEY"
S_CONV=""
S_SUM=""
S_WAKE=""
if [ -f "$STATE_FILE" ]; then
    IFS='	' read -r S_CONV S_SUM S_WAKE < "$STATE_FILE" 2>/dev/null
fi
save_state() {
    # $1 = conversation, $2 = message checksum, $3 = 1 when agy may wake by itself
    (umask 077 && mkdir -p "$STATE_DIR" 2>/dev/null) || return 0
    printf '%s\t%s\t%s\n' "$1" "$2" "$3" > "$STATE_FILE.$$" 2>/dev/null &&
        mv -f "$STATE_FILE.$$" "$STATE_FILE" 2>/dev/null
    return 0
}
forget_ended_agys() {
    local f name
    for f in "$STATE_DIR"/*; do
        [ -f "$f" ] || continue
        name="${f##*/}"
        case "$name" in '' | *[!0-9]*) continue ;; esac
        [ "$name" = "$STATE_KEY" ] && continue
        kill -0 "$name" 2>/dev/null || rm -f "$f" 2>/dev/null
    done
    return 0
}

case "$EVENT" in
    PreInvocation)
        SUM=$(printf '%s' "$QUERY_FULL" | cksum | awk '{print $1}')
        if [ "$S_WAKE" = "1" ] && [ "$S_CONV" = "$CONV" ] && [ "$S_SUM" = "$SUM" ]; then
            # agy picking your message up again after a helper reported back.
            save_state "$CONV" "$SUM" 0
            finish
        fi
        save_state "$CONV" "$SUM" 0
        forget_ended_agys
        WARP_EVENT="prompt_submit"
        ;;
    Stop)
        # Only the conversation you messaged; a helper's Stop has its own conversation.
        [ -n "$S_CONV" ] && [ "$S_CONV" = "$CONV" ] || finish
        BACKGROUND=""
        if [ "$(field '.fullyIdle')" = "false" ]; then
            # A helper still works and will wake agy again when it reports back.
            BACKGROUND=1
            save_state "$S_CONV" "$S_SUM" 1
        else
            save_state "$S_CONV" "$S_SUM" 0
        fi
        WARP_EVENT="stop"
        REASON=$(field '.terminationReason // empty')
        case "$REASON" in
            *[Ee][Rr][Rr][Oo][Rr]*) WARP_EVENT="stop_failure" ;;
        esac
        ;;
esac

# The conversation this message belongs to, which WarpOss resumes after a restart. Only a plain
# token is sent (agy uses UUIDs): one that could be read as a flag or isn't safe to type into a
# shell is left out, and so is a transcript path WarpOss couldn't use as it is.
SESSION_ID=""
case "$CONV" in
    '' | -* | *[!A-Za-z0-9._:-]*) ;;
    *) [ "${#CONV}" -le 128 ] && SESSION_ID="$CONV" ;;
esac
TRANSCRIPT=""
[ -n "$SESSION_ID" ] && TRANSCRIPT=$(field '.transcriptPath // empty | select(type == "string")
    | select(explode | all(. >= 32 and . != 59 and (. < 127 or . >= 160)))')

CWD=$(field '.cwd // .workspacePaths[0]? // empty')
PROJECT=""
[ -n "$CWD" ] && PROJECT=$(basename "$CWD")
# WarpOss shows one line of your message; keep it small. Control characters become spaces below,
# so nothing in it can end the terminal message early.
QUERY=$(field '.lastUserInput // empty | .[0:300]')
ERROR_TYPE=""
[ "$WARP_EVENT" = "stop_failure" ] && ERROR_TYPE="$REASON"

PROTOCOL_VERSION=1
if [ "${WARP_CLI_AGENT_PROTOCOL_VERSION:-1}" -lt 1 ] 2>/dev/null; then
    PROTOCOL_VERSION="$WARP_CLI_AGENT_PROTOCOL_VERSION"
fi

BODY=$("$JQ" -nc \
    --argjson v "$PROTOCOL_VERSION" \
    --arg agent "agy" \
    --arg event "$WARP_EVENT" \
    --arg cwd "$CWD" \
    --arg project "$PROJECT" \
    --arg query "$QUERY" \
    --arg error_type "$ERROR_TYPE" \
    --arg background "${BACKGROUND:-}" \
    --arg session_id "$SESSION_ID" \
    --arg transcript "$TRANSCRIPT" \
    '{v: $v, agent: $agent, event: $event, cwd: $cwd, project: $project}
     + (if $session_id != "" then {session_id: $session_id} else {} end)
     + (if $transcript != "" then {transcript_path: $transcript} else {} end)
     + (if $query != "" then {query: $query} else {} end)
     + (if $error_type != "" then {error_type: $error_type} else {} end)
     + (if $background != "" then {background_task_count: 1} else {} end)
     | map_values(if type == "string"
         then (explode | map(if . < 32 or (. >= 127 and . < 160) then 32 else . end) | implode)
         else . end)' 2>/dev/null) || finish
[ -n "$BODY" ] || finish
# WarpOss 9.3 and older cut a message with more than 12 semicolons. In JSON they can only be
# inside strings, so commas keep every message whole.
BODY="${BODY//;/,}"

TTY="${WARPOSS_AGY_HOOK_TTY:-/dev/tty}"
(printf '\033]777;notify;warp://cli-agent;%s\007' "$BODY" >"$TTY") 2>/dev/null
finish
