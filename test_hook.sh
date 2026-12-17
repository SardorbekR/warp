#!/bin/bash
# Tests for warposs-agy-hook.sh. Runs on macOS bash 3.2 and Linux bash 5 with jq 1.6+.
#   bash test_hook.sh [path/to/warposs-agy-hook.sh]
# Prints one line per check and "ALL n CHECKS PASSED" at the end; exits 1 on any failure.
# Event sequences below are the ones agy 1.5.21 sent on Sardor's Mac (2026-12-02), including
# runs with a helper agent (subagent). Payload fields as agy sent them on 2026-12-17 too.

HOOK="${1:-$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/warposs-agy-hook.sh}"
[ -f "$HOOK" ] || { echo "missing $HOOK"; exit 1; }
command -v jq >/dev/null 2>&1 || { echo "jq is not installed"; exit 1; }

WORK=$(mktemp -d "${TMPDIR:-/tmp}/warposs-agy-test.XXXXXX") || exit 1
trap 'rm -rf "$WORK"' EXIT
OUT="$WORK/tty.out"
STATE="$WORK/state"
KEY=k1
PASS=0
FAIL=0

ok() { PASS=$((PASS + 1)); echo "ok   $1"; }
bad() { FAIL=$((FAIL + 1)); echo "FAIL $1"; }

# hook EVENT JSON [extra env...]: runs the hook like agy would inside WarpOss. Sets STDOUT, CODE,
# STDERR and WROTE (what it wrote to the terminal; a file stands in for /dev/tty).
hook() {
    local event="$1" json="$2"
    shift 2
    rm -f "$OUT"
    STDOUT=$(printf '%s' "$json" | env WARP_CLI_AGENT_PROTOCOL_VERSION=1 WARPOSS_AGY_HOOK_TTY="$OUT" \
        WARPOSS_AGY_HOOK_STATE_DIR="$STATE" WARPOSS_AGY_HOOK_STATE_KEY="$KEY" "$@" /bin/bash "$HOOK" "$event" 2>"$WORK/stderr")
    CODE=$?
    STDERR=$(cat "$WORK/stderr")
    if [ -f "$OUT" ]; then WROTE=$(cat "$OUT"; printf x); WROTE="${WROTE%x}"; else WROTE=""; fi
}

# The hook's contract: always {} on stdout, exit 0, nothing on stderr.
check_contract() {
    if [ "$STDOUT" = "{}" ] && [ "$CODE" = "0" ] && [ -z "$STDERR" ]; then ok "$1: prints {} and exits 0"; else bad "$1: stdout=[$STDOUT] code=$CODE stderr=[$STDERR]"; fi
}

# Parses what was written the way WarpOss does (OSC 777;notify;warp://cli-agent;<json> BEL) and
# prints the JSON body, or fails.
body_of_write() {
    local esc bel prefix rest
    esc=$(printf '\033')
    bel=$(printf '\007')
    prefix="${esc}]777;notify;warp://cli-agent;"
    case "$WROTE" in
        "$prefix"*"$bel") ;;
        *) return 1 ;;
    esac
    rest="${WROTE#"$prefix"}"
    rest="${rest%"$bel"}"
    # Exactly one sequence, and no byte that could end it early.
    case "$rest" in *"$esc"* | *"$bel"* | *";"*) return 1 ;; esac
    if printf '%s' "$rest" | LC_ALL=C grep -q "$(printf '[\001-\037\177]')"; then return 1; fi
    # No C1 controls (UTF-8 C2 80..9F) either.
    if printf '%s' "$rest" | LC_ALL=C grep -q "$(printf '\302[\200-\237]')"; then return 1; fi
    printf '%s' "$rest" | jq -e 'type == "object"' >/dev/null 2>&1 || return 1
    printf '%s' "$rest"
}

expect_event() {
    # $1 = label, $2 = expected event, $3 = jq check on the body (optional)
    local body
    if ! body=$(body_of_write); then bad "$1: no valid message written (wrote [$WROTE])"; return; fi
    if [ "$(printf '%s' "$body" | jq -r '.event')" != "$2" ]; then bad "$1: event is $(printf '%s' "$body" | jq -r '.event'), want $2"; return; fi
    if [ "$(printf '%s' "$body" | jq -r '.agent')" != "agy" ] || [ "$(printf '%s' "$body" | jq -r '.v')" != "1" ]; then bad "$1: agent/v wrong: $body"; return; fi
    # A session id, when sent, is a plain token WarpOss can type into `agy --conversation=<id>`.
    if printf '%s' "$body" | jq -e 'has("session_id") and (.session_id | test("^[A-Za-z0-9._:][A-Za-z0-9._:-]{0,127}$") | not)' >/dev/null; then bad "$1: unsafe session_id: $body"; return; fi
    if [ -n "${3:-}" ] && ! printf '%s' "$body" | jq -e "$3" >/dev/null 2>&1; then bad "$1: check $3 failed on $body"; return; fi
    ok "$1: sends $2"
}

expect_silent() {
    if [ -z "$WROTE" ]; then ok "$1: writes nothing"; else bad "$1: wrote [$WROTE]"; fi
}

fresh_state() { rm -rf "$STATE"; KEY="${1:-k1}"; }

CWD=/Users/me/WebstormProjects/lucid-notes-web
PROMPT="Fix the login page"
# pre CONV INVOCATION LAST_USER_INPUT / stop CONV FULLY_IDLE [REASON [LAST_USER_INPUT]]: agy's
# payloads (a Stop carries lastUserInput too)
pre() {
    jq -nc --arg cwd "$CWD" --arg conv "$1" --argjson n "$2" --arg q "$3" '{artifactDirectoryPath: ("/x/brain/" + $conv),
        conversationId: $conv, cwd: $cwd, hookEventName: "PreInvocation", initialNumSteps: 1, invocationNum: $n,
        lastUserInput: $q, modelName: "m", transcriptPath: "/x/t.jsonl", workspacePaths: [$cwd]}'
}
stop() {
    jq -nc --arg cwd "$CWD" --arg conv "$1" --argjson idle "$2" --arg r "${3:-NO_TOOL_CALL}" --arg q "${4-$PROMPT}" '{conversationId: $conv,
        cwd: $cwd, hookEventName: "Stop", continuationActive: false, error: "", executionNum: 0, fullyIdle: $idle,
        lastUserInput: $q, terminationReason: $r, transcriptPath: "/x/t.jsonl", workspacePaths: [$cwd]}'
}

# ---- One message, one reply ----------------------------------------------------------------
fresh_state
hook PreInvocation "$(pre P 0 "$PROMPT")"; check_contract "first model call"
expect_event "first model call" prompt_submit '.query == "'"$PROMPT"'" and .cwd == "'"$CWD"'" and .project == "lucid-notes-web"'
hook PostInvocation "$(pre P 0 "$PROMPT")"; check_contract "PostInvocation"; expect_silent "PostInvocation"
hook PreInvocation "$(pre P 3 "$PROMPT")"; check_contract "later model call"; expect_silent "later model call"
hook Stop "$(stop P true NO_TOOL_CALL "")"; expect_event "stop without lastUserInput" stop '(has("query") | not)'
hook PreInvocation "$(pre P 0 "$PROMPT")"
hook Stop "$(stop P true)"; check_contract "stop"; expect_event "stop" stop '.query == "'"$PROMPT"'" and (has("error_type") | not) and (has("background_task_count") | not)'
hook PreInvocation "$(pre P 0 "$PROMPT")"; expect_event "same message sent again" prompt_submit
hook Stop "$(stop P true ERROR)"; check_contract "stop on error"; expect_event "stop on error" stop_failure '.error_type == "ERROR"'

for e in SessionStart PostInvocation PreToolUse PostToolUse SomethingNew ""; do
    hook "$e" "$(pre P 0 "$PROMPT")"; check_contract "event [$e]"; expect_silent "event [$e]"
done

fresh_state
hook Stop "$(stop P true)"; check_contract "stop before any message"; expect_silent "stop before any message"
hook PreInvocation "$(pre P 0 "$PROMPT" | jq -c 'del(.invocationNum)')"; expect_silent "no invocationNum"
hook PreInvocation "$(pre P 0 "$PROMPT" | jq -c 'del(.cwd)')"; expect_event "cwd from workspacePaths" prompt_submit '.cwd == "'"$CWD"'"'

# ---- Helper agent, run A: agy ends its reply after the helper (fully idle) -----------------
fresh_state
A=""
step() { hook "$1" "$2"; [ -z "$WROTE" ] || A="$A$(body_of_write | jq -r .event)/"; }
step PreInvocation "$(pre P 0 "$PROMPT")"
step PreInvocation "$(pre P 1 "$PROMPT")"
step PreInvocation "$(pre S 0 "")"
step PreInvocation "$(pre S 1 "")"
step PreInvocation "$(pre S 2 "")"
step PreInvocation "$(pre S 3 "")"
step PreInvocation "$(pre P 2 "$PROMPT")"
step Stop "$(stop S true NO_TOOL_CALL "")"
step Stop "$(stop P true)"
if [ "$A" = "prompt_submit/stop/" ]; then ok "helper agent (run A): only your prompt and agy's stop"; else bad "helper agent (run A): sent $A"; fi

# ---- Helper agent, run B: agy ends its reply while the helper works, then wakes -------------
fresh_state
B=""
stepb() { hook "$1" "$2"; [ -z "$WROTE" ] || B="$B$(body_of_write | jq -r '.event + (if .background_task_count then "+bg" else "" end)')/"; }
stepb PreInvocation "$(pre P 0 "$PROMPT")"
stepb PreInvocation "$(pre S 0 "")"
stepb PreInvocation "$(pre P 1 "$PROMPT")"
stepb PreInvocation "$(pre S 1 "")"
stepb Stop "$(stop P false)"
stepb PreInvocation "$(pre S 2 "")"
stepb PreInvocation "$(pre P 0 "$PROMPT")"
stepb PreInvocation "$(pre S 3 "")"
stepb Stop "$(stop S true NO_TOOL_CALL "")"
stepb Stop "$(stop P true)"
if [ "$B" = "prompt_submit/stop+bg/stop/" ]; then ok "helper agent (run B): prompt, stop with background work, final stop; the wake is no prompt"; else bad "helper agent (run B): sent $B"; fi

# While a helper works, a NEW message of yours is a prompt.
fresh_state
hook PreInvocation "$(pre P 0 "$PROMPT")"
hook Stop "$(stop P false)"
hook PreInvocation "$(pre P 0 "Also update the README")"; expect_event "new message while a helper works" prompt_submit '.query == "Also update the README"'

# A new conversation in the same agy (/clear, /resume): its prompt counts, the old one's Stop doesn't.
fresh_state
hook PreInvocation "$(pre P 0 "$PROMPT")"
hook PreInvocation "$(pre Q 0 "Start over")"; expect_event "new conversation" prompt_submit '.query == "Start over"'
hook Stop "$(stop P true)"; expect_silent "old conversation's stop"
hook Stop "$(stop Q true)"; expect_event "new conversation's stop" stop

# Two agy processes keep their own state.
fresh_state k1
hook PreInvocation "$(pre P 0 "$PROMPT")"
KEY=k2
hook PreInvocation "$(pre R 0 "Other tab")"
KEY=k1
hook Stop "$(stop P true)"; expect_event "first agy's stop" stop
KEY=k2
hook Stop "$(stop R true)"; expect_event "second agy's stop" stop

# State files of agy processes that ended are removed; others stay.
fresh_state k1
mkdir -p "$STATE"
printf 'X\t1\t0\n' > "$STATE/999999"
printf 'X\t1\t0\n' > "$STATE/$$"
hook PreInvocation "$(pre P 0 "$PROMPT")"
if [ ! -e "$STATE/999999" ] && [ -e "$STATE/$$" ] && [ -e "$STATE/k1" ]; then ok "ended agy's state removed, live ones kept"; else bad "state cleanup: $(ls "$STATE" | tr '\n' ' ')"; fi

# ---- The conversation id, for resuming the chat after a restart ---------------------------
UUID=19c6e01d-76b4-488b-ac27-c2dbdf7fbcae
TPATH="/Users/me/.gemini/antigravity-cli/brain/$UUID/.system_generated/logs/transcript_full.jsonl"
fresh_state
hook PreInvocation "$(pre "$UUID" 0 "$PROMPT" | jq -c --arg t "$TPATH" '.transcriptPath = $t')"
expect_event "prompt carries the conversation" prompt_submit '.session_id == "'"$UUID"'" and .transcript_path == "'"$TPATH"'"'
hook Stop "$(stop "$UUID" true | jq -c --arg t "$TPATH" '.transcriptPath = $t')"
expect_event "stop carries the conversation" stop '.session_id == "'"$UUID"'" and .transcript_path == "'"$TPATH"'"'
hook Stop "$(stop "$UUID" false)"
expect_event "stop with a helper still working carries the conversation" stop '.session_id == "'"$UUID"'" and .background_task_count == 1'
# A helper agent's own conversation is never reported (its first call has no message of yours).
fresh_state
hook PreInvocation "$(pre P 0 "$PROMPT")"; expect_event "your conversation" prompt_submit '.session_id == "P"'
hook PreInvocation "$(pre S 0 "")"; expect_silent "helper's first call"
hook Stop "$(stop S true NO_TOOL_CALL "")"; expect_silent "helper's stop"
hook Stop "$(stop P true)"; expect_event "your conversation's stop" stop '.session_id == "P"'
# Switching conversations (/resume, /clear) reports the new one.
hook PreInvocation "$(pre Q 0 "Start over")"; expect_event "switched conversation" prompt_submit '.session_id == "Q"'
# No usable id: the message is still sent, without a session id or transcript.
fresh_state
hook PreInvocation "$(pre P 0 "$PROMPT" | jq -c 'del(.conversationId)')"
expect_event "no conversationId" prompt_submit '(has("session_id") | not) and (has("transcript_path") | not)'
for bad_id in "-r" "--dangerously" "a b" 'a;b' '$(whoami)' "x/../y" "$(head -c 129 /dev/zero | tr '\0' 'a')" "" ; do
    fresh_state
    hook PreInvocation "$(pre "$bad_id" 0 "$PROMPT")"
    expect_event "unsafe conversation id [$(printf '%s' "$bad_id" | cut -c1-20)]" prompt_submit '(has("session_id") | not) and (has("transcript_path") | not)'
done
fresh_state
hook PreInvocation "$(pre "$(head -c 128 /dev/zero | tr '\0' 'a')" 0 "$PROMPT")"
expect_event "128-character id" prompt_submit '(.session_id | length) == 128'
# A transcript path WarpOss couldn't use as it is is left out; the id is still sent.
for bad_path in "/x/a;b.jsonl" "$(printf '/x/a\nb.jsonl')" "$(printf '/x/a\033b.jsonl')"; do
    fresh_state
    hook PreInvocation "$(pre "$UUID" 0 "$PROMPT" | jq -c --arg t "$bad_path" '.transcriptPath = $t')"
    expect_event "odd transcript path" prompt_submit '.session_id == "'"$UUID"'" and (has("transcript_path") | not)'
done
fresh_state
hook PreInvocation "$(pre "$UUID" 0 "$PROMPT" | jq -c '.transcriptPath = 5')"
expect_event "transcript path that isn't text" prompt_submit '.session_id == "'"$UUID"'" and (has("transcript_path") | not)'

# ---- Message content ----------------------------------------------------------------------
fresh_state
NASTY=$(printf 'a;b;c;d;e;f;g;h;i;j;k;l;m;n;o\nline2\t\033]0;evil\007 \033\\ \302\234 \302\233 "quoted" \\ back ✳ ok')
hook PreInvocation "$(pre P 0 "$NASTY")"; check_contract "nasty prompt"
expect_event "nasty prompt" prompt_submit '(.query | test("line2")) and (.query | test("✳ ok")) and (.query | contains(";") | not)'
hook Stop "$(stop P true NO_TOOL_CALL "$NASTY")"; expect_event "stop after nasty prompt" stop '(.query | test("line2")) and (.query | contains(";") | not)'
LONG=$(head -c 6000 /dev/zero | tr '\0' 'x')
hook PreInvocation "$(pre P 0 "$LONG")"; expect_event "long prompt" prompt_submit '(.query | length) == 300'

# ---- Where it stays silent -----------------------------------------------------------------
fresh_state
rm -f "$OUT"
STDOUT=$(pre P 0 "$PROMPT" | env -u WARP_CLI_AGENT_PROTOCOL_VERSION WARPOSS_AGY_HOOK_TTY="$OUT" WARPOSS_AGY_HOOK_STATE_DIR="$STATE" WARPOSS_AGY_HOOK_STATE_KEY="$KEY" /bin/bash "$HOOK" PreInvocation 2>/dev/null); CODE=$?
if [ "$STDOUT" = "{}" ] && [ "$CODE" = 0 ] && [ ! -e "$OUT" ] && [ ! -e "$STATE" ]; then ok "outside Warp: silent, no state"; else bad "outside Warp: stdout=[$STDOUT] wrote=$( [ -e "$OUT" ] && echo yes)"; fi

hook PreInvocation "not json"; check_contract "bad input"; expect_silent "bad input"
hook PreInvocation ""; check_contract "empty input"; expect_silent "empty input"
hook PreInvocation "[1,2]"; check_contract "array input"; expect_silent "array input"

# No terminal to write to: still {} and exit 0, nothing on stderr.
rm -f "$OUT"
STDOUT=$(pre P 0 "$PROMPT" | env WARP_CLI_AGENT_PROTOCOL_VERSION=1 WARPOSS_AGY_HOOK_TTY="$WORK/no/such/dir/tty" WARPOSS_AGY_HOOK_STATE_DIR="$STATE" WARPOSS_AGY_HOOK_STATE_KEY="$KEY" /bin/bash "$HOOK" PreInvocation 2>"$WORK/stderr"); CODE=$?
if [ "$STDOUT" = "{}" ] && [ "$CODE" = 0 ] && [ ! -s "$WORK/stderr" ]; then ok "no terminal: quiet"; else bad "no terminal: stdout=[$STDOUT] code=$CODE stderr=[$(cat "$WORK/stderr")]"; fi

# Print mode: a parent process named agy (argv[0], as `exec -a` sets it) with -p means `agy -p`.
# (A copy of /bin/bash can't stand in for agy: macOS kills copies of its own binaries.)
under_agy() {
    # $1 = agy flag or "", runs the hook below a process whose argv[0] is agy. No state key, so
    # the hook keys its state by that process, as it does under the real agy.
    rm -f "$OUT"
    local inner="printf '%s' \"\$PAYLOAD\" | /bin/bash \"\$HOOK_PATH\" PreInvocation; true"
    STDOUT=$(env PAYLOAD="$(pre P 0 "$PROMPT")" HOOK_PATH="$HOOK" WARP_CLI_AGENT_PROTOCOL_VERSION=1 WARPOSS_AGY_HOOK_TTY="$OUT" \
        WARPOSS_AGY_HOOK_STATE_DIR="$STATE" /bin/bash -c "exec -a agy /bin/bash $1 -c '$inner'" 2>/dev/null)
    if [ -f "$OUT" ]; then WROTE=$(cat "$OUT"); else WROTE=""; fi
}
fresh_state
under_agy -p; if [ "$STDOUT" = "{}" ] && [ -z "$WROTE" ] && [ ! -e "$STATE" ]; then ok "under agy -p: silent, no state"; else bad "under agy -p: stdout=[$STDOUT] wrote=[$WROTE]"; fi
under_agy ""
NAMED=$(ls "$STATE" 2>/dev/null | head -1)
if [ "$STDOUT" = "{}" ] && [ -n "$WROTE" ] && [ -n "$NAMED" ] && [ "$(ps -o args= -p "$NAMED" 2>/dev/null)" = "" ]; then
    ok "under interactive agy: sends, state keyed by that agy ($NAMED, now ended)"
else
    bad "under interactive agy: stdout=[$STDOUT] wrote=[$WROTE] state=[$NAMED]"
fi

# Speed: a later model call (the common case) must be quick.
START_T=$(date +%s)
i=0
while [ $i -lt 20 ]; do
    pre P 3 "$PROMPT" | env WARP_CLI_AGENT_PROTOCOL_VERSION=1 WARPOSS_AGY_HOOK_TTY="$OUT" /bin/bash "$HOOK" PreInvocation >/dev/null 2>&1
    i=$((i + 1))
done
ELAPSED=$(( $(date +%s) - START_T ))
if [ "$ELAPSED" -le 6 ]; then ok "20 later model calls took ${ELAPSED}s"; else bad "20 later model calls took ${ELAPSED}s"; fi

echo
if [ "$FAIL" = 0 ]; then echo "ALL $PASS CHECKS PASSED"; else echo "$FAIL FAILED, $PASS passed"; exit 1; fi
