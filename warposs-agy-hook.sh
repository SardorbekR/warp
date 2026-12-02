#!/bin/bash
# WarpOss: tells WarpOss what the Antigravity CLI (agy) is doing, the way Warp's plugins do for
# Claude Code and Codex, so an agy tab moves up when you message it and shows working / done.
#
# agy runs this from ~/.gemini/config/hooks.json with the hook's event as the first argument:
#   SessionStart   -> session_start
#   PreInvocation  -> prompt_submit, only on the first model call of a message (invocationNum 0,
#                     which agy resets on every message you send), with your message as the query
#   Stop           -> stop (stop_failure when agy ended on an error)
# Every other event, and every later model call of a message, sends nothing.
#
# It writes Warp's agent message (OSC 777, warp://cli-agent) straight to the tab's terminal. It
# stays silent outside a Warp build, in `agy -p` (print mode, a command and not your session), and
# when there is no terminal. It always prints {} and exits 0, so it never changes what agy does.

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
    SessionStart | PreInvocation | Stop) ;;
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

case "$EVENT" in
    SessionStart)
        WARP_EVENT="session_start"
        ;;
    PreInvocation)
        [ "$(field '.invocationNum // empty')" = "0" ] || finish
        WARP_EVENT="prompt_submit"
        ;;
    Stop)
        WARP_EVENT="stop"
        REASON=$(field '.terminationReason // empty')
        case "$REASON" in
            *[Ee][Rr][Rr][Oo][Rr]*) WARP_EVENT="stop_failure" ;;
        esac
        ;;
esac

# `agy -p` (print mode) is a command run in a shell or by another agent, not your session: stay
# silent, like a command in a plain shell. agy may start hooks through a shell, so look a few
# processes up for agy itself.
is_print_mode() {
    local pid="$PPID" i comm args word
    set -f
    for i in 1 2 3 4 5; do
        case "$pid" in '' | *[!0-9]* | 0 | 1) break ;; esac
        comm=$(ps -o ucomm= -p "$pid" 2>/dev/null)
        comm="${comm// /}"
        case "$comm" in
            agy | agy-* | antigravity*)
                args=$(ps -o args= -p "$pid" 2>/dev/null)
                for word in $args; do
                    case "$word" in
                        -p | --print | --print=*)
                            set +f
                            return 0
                            ;;
                    esac
                done
                set +f
                return 1
                ;;
        esac
        pid=$(ps -o ppid= -p "$pid" 2>/dev/null)
        pid="${pid// /}"
    done
    set +f
    return 1
}
[ -n "${WARPOSS_AGY_HOOK_SKIP_PRINT_CHECK:-}" ] || ! is_print_mode || finish

CWD=$(field '.cwd // .workspacePaths[0]? // empty')
PROJECT=""
[ -n "$CWD" ] && PROJECT=$(basename "$CWD")
QUERY=""
ERROR_TYPE=""
case "$WARP_EVENT" in
    prompt_submit)
        # WarpOss shows one line of it; keep the message small. Control characters become spaces
        # below, so nothing in your message can end the terminal sequence early.
        QUERY=$(field '.lastUserInput // empty | .[0:300]')
        ;;
    stop | stop_failure)
        # agy's Stop may not carry your message; send it when it does.
        QUERY=$(field '.lastUserInput // empty | .[0:300]')
        [ "$WARP_EVENT" = "stop_failure" ] && ERROR_TYPE="$REASON"
        ;;
esac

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
    '{v: $v, agent: $agent, event: $event, cwd: $cwd, project: $project}
     + (if $query != "" then {query: $query} else {} end)
     + (if $error_type != "" then {error_type: $error_type} else {} end)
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
