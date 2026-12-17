# WarpOss hook for the Antigravity CLI (agy)

WarpOss moves a tab to the top of the sidebar, and shows working / done, when the agent in it
reports what it is doing through Warp's agent messages (OSC 777, `warp://cli-agent`). Claude Code
and Codex send them through Warp's plugins. agy has no such plugin, so an agy tab never moved and
its age only counted from when agy started.

`warposs-agy-hook.sh` is an agy hook that sends those messages (agy 1.5.21, checked 2026-12-02):

| agy hook | WarpOss message |
| --- | --- |
| `PreInvocation` with `invocationNum` 0 (agy's first model call for a message you sent; agy resets it per message) | `prompt_submit`, with `lastUserInput` as the query |
| `Stop` of the conversation you messaged | `stop` (`stop_failure` when `terminationReason` says error; `background_task_count` 1 when `fullyIdle` is false) |

agy's helper agents (subagents) send nothing: their first model call has an empty
`lastUserInput`, and their `Stop` belongs to another conversation. When agy ends its reply while a
helper still works, WarpOss shows it done (as it does for Claude with background work); agy
picking your message up again when the helper reports back is not a new prompt, so the tab
doesn't move, and its next `Stop` is sent. To tell these apart the hook keeps one tiny file per
running agy in `$TMPDIR/warposs-agy-hook` and removes those of agy processes that ended.

It writes to the tab's terminal (`/dev/tty`). It stays silent outside Warp (no
`WARP_CLI_AGENT_PROTOCOL_VERSION`), under `agy -p` (print mode), and when there is no terminal.
It always prints `{}` and exits 0, so it never changes what agy does. Semicolons and control
characters are replaced, so WarpOss 9.3 reads every message whole.

Both messages carry agy's `conversationId` as `session_id` and its `transcriptPath` as
`transcript_path` (only when the id is a plain token and the path has no semicolon or control
character). A WarpOss that resumes agy saves them with the tab and, after a restart, runs
`agy --conversation=<id>` in the tab's folder: the command agy itself prints on `/quit`. Builds
that don't resume agy ignore them. Helper agents' conversations are never sent.

Not covered: agy has no hook for "waiting for your approval", so an approval prompt doesn't show
as needs-you. (agy reports that state over OSC 7501, which WarpOss doesn't read yet.)

- `bash install.sh` runs the tests, backs up `~/.gemini/config/hooks.json` to
  `~/SideProjects/warp-custom/backups`, copies the hook to `~/.warp-oss/agy-hooks/` and adds one
  entry named `warposs` (PreInvocation and Stop). agy reads hooks when it starts, so restart an
  agy that is running.
- `bash uninstall.sh` removes the entry and the script (with a backup first).
- `bash test_hook.sh` runs the hook's tests (macOS bash 3.2 or newer, jq).
