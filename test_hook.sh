#!/bin/bash
# Tests for warposs-agy-hook.sh. Runs on macOS bash 3.2 and Linux bash 5 with jq 1.6+.
#   bash test_hook.sh [path/to/warposs-agy-hook.sh]
# Prints one line per check and "ALL n CHECKS PASSED" at the end; exits 1 on any failure.

HOOK="${1:-$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/warposs-agy-hook.sh}"
[ -f "$HOOK" ] || { echo "missing $HOOK"; exit 1; }
command -v jq >/dev/null 2>&1 || { echo "jq is not installed"; exit 1; }

WORK=$(mktemp -d "${TMPDIR:-/tmp}/warposs-agy-test.XXXXXX") || exit 1
trap 'rm -rf "$WORK"' EXIT
OUT="$WORK/tty.out"
PASS=0
FAIL=0

ok() { PASS=$((PASS + 1)); echo "ok   $1"; }
bad() { FAIL=$((FAIL + 1)); echo "FAIL $1"; }

# run EVENT JSON [extra env...]: runs the hook with WarpOss's env, captures stdout, exit code and
# what it wrote to the terminal (a file stands in for /dev/tty).
run() {
    local event="$1" json="$2"
    shift 2
    rm -f "$OUT"
    STDOUT=$(printf '%s' "$json" | env WARP_CLI_AGENT_PROTOCOL_VERSION=1 WARPOSS_AGY_HOOK_TTY="$OUT" "$@" /bin/bash "$HOOK" "$event" 2>"$WORK/stderr")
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
    if printf '%s' "$body" | jq -e 'has("session_id")' >/dev/null; then bad "$1: must not send a session_id: $body"; return; fi
    if [ -n "${3:-}" ] && ! printf '%s' "$body" | jq -e "$3" >/dev/null 2>&1; then bad "$1: check $3 failed on $body"; return; fi
    ok "$1: sends $2"
}

expect_silent() {
    if [ -z "$WROTE" ]; then ok "$1: writes nothing"; else bad "$1: wrote [$WROTE]"; fi
}

CWD=/Users/me/WebstormProjects/lucid-notes-web
PRE0=$(jq -nc --arg cwd "$CWD" '{artifactDirectoryPath: "/x/brain/c1", conversationId: "c1", cwd: $cwd, hookEventName: "PreInvocation",
    initialNumSteps: 1, invocationNum: 0, lastUserInput: "Fix the login page", modelName: "m", transcriptPath: "/x/t.jsonl", workspacePaths: [$cwd]}')
PRE3=$(printf '%s' "$PRE0" | jq -c '.invocationNum = 3')
STOP=$(jq -nc --arg cwd "$CWD" '{conversationId: "c1", cwd: $cwd, hookEventName: "Stop", continuationActive: false, error: "",
    executionNum: 0, fullyIdle: true, terminationReason: "NO_TOOL_CALL", transcriptPath: "/x/t.jsonl", workspacePaths: [$cwd]}')
STOP_ERR=$(printf '%s' "$STOP" | jq -c '.terminationReason = "ERROR" | .error = "quota; exceeded"')
START=$(jq -nc --arg cwd "$CWD" '{conversationId: "c1", cwd: $cwd, hookEventName: "SessionStart", workspacePaths: [$cwd]}')

run PreInvocation "$PRE0"; check_contract "first model call"
expect_event "first model call" prompt_submit '.query == "Fix the login page" and .cwd == "'"$CWD"'" and .project == "lucid-notes-web"'

run PreInvocation "$PRE3"; check_contract "later model call"; expect_silent "later model call"

run PreInvocation "$(printf '%s' "$PRE0" | jq -c 'del(.invocationNum)')"; check_contract "no invocationNum"; expect_silent "no invocationNum"

run Stop "$STOP"; check_contract "stop"; expect_event "stop" stop '(has("error_type") | not)'
run Stop "$(printf '%s' "$STOP" | jq -c '.lastUserInput = "Fix it"')"; expect_event "stop with prompt" stop '.query == "Fix it"'
run Stop "$STOP_ERR"; check_contract "stop on error"; expect_event "stop on error" stop_failure '.error_type == "ERROR"'

run SessionStart "$START"; check_contract "session start"; expect_event "session start" session_start '(has("query") | not)'

for e in PostInvocation PreToolUse PostToolUse SomethingNew ""; do
    run "$e" "$PRE0"; check_contract "event [$e]"; expect_silent "event [$e]"
done

# Workspace path when cwd is missing.
run PreInvocation "$(printf '%s' "$PRE0" | jq -c 'del(.cwd)')"; expect_event "cwd from workspacePaths" prompt_submit '.cwd == "'"$CWD"'"'

# Nasty prompt: semicolons, newlines, tab, ESC, BEL, ST, C1 controls, quotes, unicode.
NASTY=$(printf 'a;b;c;d;e;f;g;h;i;j;k;l;m;n;o\nline2\t\033]0;evil\007 \033\\ \302\234 \302\233 "quoted" \\ back ✳ ok')
run PreInvocation "$(printf '%s' "$PRE0" | jq -c --arg q "$NASTY" '.lastUserInput = $q')"; check_contract "nasty prompt"
expect_event "nasty prompt" prompt_submit '(.query | test("line2")) and (.query | test("✳ ok")) and (.query | contains(";") | not)'

# Very long prompt is cut.
LONG=$(head -c 6000 /dev/zero | tr '\0' 'x')
run PreInvocation "$(printf '%s' "$PRE0" | jq -c --arg q "$LONG" '.lastUserInput = $q')"; expect_event "long prompt" prompt_submit '(.query | length) == 300'

# Outside Warp: silent.
rm -f "$OUT"
STDOUT=$(printf '%s' "$PRE0" | env -u WARP_CLI_AGENT_PROTOCOL_VERSION WARPOSS_AGY_HOOK_TTY="$OUT" /bin/bash "$HOOK" PreInvocation 2>/dev/null); CODE=$?
if [ "$STDOUT" = "{}" ] && [ "$CODE" = 0 ] && [ ! -e "$OUT" ]; then ok "outside Warp: silent"; else bad "outside Warp: stdout=[$STDOUT] wrote=$( [ -e "$OUT" ] && echo yes)"; fi

# Bad input: silent.
run PreInvocation "not json"; check_contract "bad input"; expect_silent "bad input"
run PreInvocation ""; check_contract "empty input"; expect_silent "empty input"
run PreInvocation "[1,2]"; check_contract "array input"; expect_silent "array input"

# No terminal to write to: still {} and exit 0, nothing on stderr.
rm -f "$OUT"
STDOUT=$(printf '%s' "$PRE0" | env WARP_CLI_AGENT_PROTOCOL_VERSION=1 WARPOSS_AGY_HOOK_TTY="$WORK/no/such/dir/tty" /bin/bash "$HOOK" PreInvocation 2>"$WORK/stderr"); CODE=$?
if [ "$STDOUT" = "{}" ] && [ "$CODE" = 0 ] && [ ! -s "$WORK/stderr" ]; then ok "no terminal: quiet"; else bad "no terminal: stdout=[$STDOUT] code=$CODE stderr=[$(cat "$WORK/stderr")]"; fi

# Print mode: a process named agy with -p above the hook means `agy -p`, so stay silent.
FAKE="$WORK/bin/agy"
mkdir -p "$WORK/bin" && cp "$(command -v bash)" "$FAKE" && chmod +x "$FAKE"
run_under_agy() {
    # $1 = agy flag (or ""), runs the hook below a process named agy
    rm -f "$OUT"
    local inner="printf '%s' \"\$PAYLOAD\" | /bin/bash \"\$HOOK_PATH\" PreInvocation; true"
    if [ -n "$1" ]; then
        STDOUT=$(env PAYLOAD="$PRE0" HOOK_PATH="$HOOK" WARP_CLI_AGENT_PROTOCOL_VERSION=1 WARPOSS_AGY_HOOK_TTY="$OUT" "$FAKE" "$1" -c "$inner" 2>/dev/null)
    else
        STDOUT=$(env PAYLOAD="$PRE0" HOOK_PATH="$HOOK" WARP_CLI_AGENT_PROTOCOL_VERSION=1 WARPOSS_AGY_HOOK_TTY="$OUT" "$FAKE" -c "$inner" 2>/dev/null)
    fi
    if [ -f "$OUT" ]; then WROTE=$(cat "$OUT"); else WROTE=""; fi
}
if [ "$(ps -o ucomm= -p $$ 2>/dev/null | tr -d ' ')" = "" ]; then
    bad "ps -o ucomm= does not work here"
else
    run_under_agy -p; if [ "$STDOUT" = "{}" ] && [ -z "$WROTE" ]; then ok "under agy -p: silent"; else bad "under agy -p: stdout=[$STDOUT] wrote=[$WROTE]"; fi
    run_under_agy ""; if [ "$STDOUT" = "{}" ] && [ -n "$WROTE" ]; then ok "under interactive agy: sends"; else bad "under interactive agy: stdout=[$STDOUT] wrote=[$WROTE]"; fi
fi

# Speed: a later model call (the common case) must be quick.
START_T=$(date +%s)
i=0
while [ $i -lt 20 ]; do
    printf '%s' "$PRE3" | env WARP_CLI_AGENT_PROTOCOL_VERSION=1 WARPOSS_AGY_HOOK_TTY="$OUT" /bin/bash "$HOOK" PreInvocation >/dev/null 2>&1
    i=$((i + 1))
done
ELAPSED=$(( $(date +%s) - START_T ))
if [ "$ELAPSED" -le 4 ]; then ok "20 later model calls took ${ELAPSED}s"; else bad "20 later model calls took ${ELAPSED}s"; fi

echo
if [ "$FAIL" = 0 ]; then echo "ALL $PASS CHECKS PASSED"; else echo "$FAIL FAILED, $PASS passed"; exit 1; fi
