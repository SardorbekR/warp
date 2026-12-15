#!/bin/bash
# Tests codex-in-tab.zsh against a fake `codex` that only records its arguments.
# Runs nothing real and changes nothing outside a temporary folder.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FN="$HERE/codex-in-tab.zsh"
T="$(mktemp -d "${TMPDIR:-/tmp}/codex-in-tab-test.XXXXXX")"
trap 'rm -rf "$T"' EXIT
LOG="$T/args.log"
mkdir -p "$T/bin"
cat > "$T/bin/codex" <<FAKE
#!/bin/sh
{ printf 'ARGS:'; for a in "\$@"; do printf ' [%s]' "\$a"; done; printf ' HOME=%s\n' "\${CODEX_HOME:-}"; } >> "$LOG"
FAKE
chmod +x "$T/bin/codex"

cat > "$T/cases.zsh" <<'CASES'
codex
codex 'fix the bug'
codex hello
codex resume abc-123
codex resume --last
codex fork abc
codex -m gpt-5 x
codex -c model=x
codex exec x
codex e x
codex -m gpt-5 exec x
codex login
codex mcp list
codex app-server daemon stop
codex agents
codex help
codex --help
codex --version
codex --no-daemon
codex resume --no-daemon x
codex --remote ws://h:1
codex -- -weird
codex 'say exec please'
codex-b resume zz
CASES

cat > "$T/expect.txt" <<'EXPECT'
ARGS: [--no-daemon] HOME=
ARGS: [fix the bug] [--no-daemon] HOME=
ARGS: [hello] [--no-daemon] HOME=
ARGS: [resume] [abc-123] [--no-daemon] HOME=
ARGS: [resume] [--last] [--no-daemon] HOME=
ARGS: [fork] [abc] [--no-daemon] HOME=
ARGS: [-m] [gpt-5] [x] [--no-daemon] HOME=
ARGS: [-c] [model=x] [--no-daemon] HOME=
ARGS: [exec] [x] HOME=
ARGS: [e] [x] HOME=
ARGS: [-m] [gpt-5] [exec] [x] HOME=
ARGS: [login] HOME=
ARGS: [mcp] [list] HOME=
ARGS: [app-server] [daemon] [stop] HOME=
ARGS: [agents] HOME=
ARGS: [help] HOME=
ARGS: [--help] HOME=
ARGS: [--version] HOME=
ARGS: [--no-daemon] HOME=
ARGS: [resume] [--no-daemon] [x] HOME=
ARGS: [--remote] [ws://h:1] HOME=
ARGS: [--] [-weird] HOME=
ARGS: [say exec please] [--no-daemon] HOME=
ARGS: [resume] [zz] [--no-daemon] HOME=/fake/.codex-b
EXPECT

INNER="alias codex-b='CODEX_HOME=/fake/.codex-b codex'; source '$FN'; source '$T/cases.zsh'"
with_tty() { # run zsh -f -i -c "$2" under a pseudo-terminal with __CFBundleIdentifier=$1
  if [ "$(uname)" = Darwin ]; then
    script -q /dev/null env __CFBundleIdentifier="$1" PATH="$T/bin:$PATH" zsh -f -i -c "$2" >/dev/null 2>&1 </dev/null
  else
    script -qec "env __CFBundleIdentifier='$1' PATH='$T/bin:$PATH' zsh -f -i -c \"$2\"" /dev/null >/dev/null 2>&1 </dev/null
  fi
}
fails=0
check() { if [ "$1" = "$2" ]; then echo "ok   $3"; else echo "FAIL $3"; echo "  got:  $1"; echo "  want: $2"; fails=$((fails + 1)); fi; }

rm -f "$LOG"; with_tty dev.warp.WarpOss "$INNER"
if diff "$LOG" "$T/expect.txt" >/dev/null; then echo "ok   WarpOss tab: all $(wc -l < "$T/expect.txt" | tr -d ' ') typed forms"; else echo "FAIL WarpOss tab:"; diff "$LOG" "$T/expect.txt" || true; fails=$((fails + 1)); fi

rm -f "$LOG"; with_tty com.apple.Terminal "source '$FN'; codex resume x"
check "$(cat "$LOG")" "ARGS: [resume] [x] HOME=" "other terminal: unchanged"

rm -f "$LOG"; env __CFBundleIdentifier=dev.warp.WarpOss PATH="$T/bin:$PATH" zsh -f -c "source '$FN'; codex resume x" </dev/null
check "$(cat "$LOG")" "ARGS: [resume] [x] HOME=" "script / Claude command in WarpOss: unchanged"

rm -f "$LOG"; env __CFBundleIdentifier=dev.warp.WarpOss PATH="$T/bin:$PATH" zsh -f -i -c "source '$FN'; codex hi" </dev/null >/dev/null 2>&1
check "$(cat "$LOG")" "ARGS: [hi] HOME=" "interactive shell without a terminal: unchanged"

[ "$fails" -eq 0 ] && echo "All passed." || { echo "$fails failed."; exit 1; }
