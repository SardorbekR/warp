# WarpOss hook for the Antigravity CLI (agy)

WarpOss moves a tab to the top of the sidebar, and shows working / done, when the agent in it
reports what it is doing through Warp's agent messages (OSC 777, `warp://cli-agent`). Claude Code
and Codex send them through Warp's plugins. agy has no such plugin, so an agy tab never moved and
its age only counted from when agy started.

`warposs-agy-hook.sh` is an agy hook that sends those messages (agy 1.5.21, checked 2026-12-02):

| agy hook | WarpOss message |
| --- | --- |
| `SessionStart` | `session_start` |
| `PreInvocation` with `invocationNum` 0 (the first model call of each message you send; agy resets it per message) | `prompt_submit`, with `lastUserInput` as the query |
| `Stop` | `stop` (`stop_failure` when `terminationReason` says error) |

It writes the message to the tab's terminal (`/dev/tty`). It stays silent outside Warp (no
`WARP_CLI_AGENT_PROTOCOL_VERSION`), under `agy -p` (print mode), and when there is no terminal.
It always prints `{}` and exits 0, so it never changes what agy does. No session id is sent, and
semicolons and control characters are replaced, so WarpOss 9.3 reads every message whole.

Not covered: agy has no hook for "waiting for your approval", so an approval prompt doesn't show
as needs-you. (agy reports that state over OSC 7501, which WarpOss doesn't read yet.)

- `bash install.sh` runs the tests, backs up `~/.gemini/config/hooks.json` to
  `~/SideProjects/warp-custom/backups`, copies the hook to `~/.warp-oss/agy-hooks/` and adds one
  entry named `warposs`. agy reads hooks when it starts, so restart an agy that is running.
- `bash uninstall.sh` removes the entry and the script (with a backup first).
- `bash test_hook.sh` runs the hook's tests (macOS bash 3.2 or newer, jq).
