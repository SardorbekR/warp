# jump

A Claude Code plugin that marks Claude's replies and your prompts with a colored
bar, and lets you jump between them with the arrow keys, skipping tool calls,
their output and diffs.

## How it works

- **Bars**: each part of Claude's reply (the text it writes between tool calls)
  gets a blue bar on its left; each of your prompts gets an orange one. Tool
  calls, their output, diffs, notices and messages from other agents get none.
  Prompts sent for you by the queue plugin count as yours.
- **Option+↑** at the prompt box moves the transcript so the stop before the
  one at the top of the view starts at the top. **Option+↓** goes to the next
  one. A stop is a bar: a part of Claude's reply, or one of your prompts.
- After an Option jump, plain **↑** and **↓** keep jumping, and the row above
  the prompt box says `↑ ↓ jump · Esc to type`. **Esc** ends it (and does not
  stop Claude, even while it works); typing anything else ends it and the key
  goes into the prompt box as usual. **↓** past the last stop goes back to the
  bottom and ends it, and so does scrolling back to the bottom yourself.
- While the transcript is scrolled up, a row at the right above the prompt box
  shows `↑ ↓ n / N`: clicking an arrow jumps, and `n / N` is which stop is at
  the top of the view, out of how many, or `–` while no stop starts at or
  above the top of the view.
- It works while Claude is working, and in conversations that were compacted
  and then resumed: the older part keeps its order.

## Setup

1. Claude's fullscreen view: type `/tui fullscreen` once. The classic view has
   no transcript a plugin can move, so there the keys do what they did before
   and only the bars show. Clicks on the row also need the fullscreen view.
2. WarpOss sends Option+↑ and Option+↓ to its own shortcuts "Select the closest
   bookmark up" and "Select the closest bookmark down", so they never reach
   Claude. Clear both in Settings → Keyboard shortcuts (or give them other
   keys). Until then, clicking the arrows on the row still works.

In another terminal, Option+↑ must reach Claude as Alt+↑ (Meta+↑).

## Limits

- `N` can grow while you go up: rows from before a compaction, after a resume,
  and rows past the newest 4096 of a very long conversation are counted as
  Claude draws them.
- Slash commands you typed are not stops: Claude draws them as rows of their
  own, without a bar.
- Rarely, right after the view is resized or paged, one press lines up the stop
  already at the top instead of moving on; press again.
- The arrows on the row stop at the last stop: Claude's own jump to the bottom
  (Ctrl+End) takes you the rest of the way.
- It covers Claude Code's main conversation, not an agent's transcript opened
  from the tasks list.

## Debug log

Start Claude with `CLAUDE_JUMP_DEBUG_LOG=/path/to/file` set, and the plugin
writes the last 400 lines of what it saw and did to that file. Without it, the
plugin writes no file.

## Install from a local folder

```sh
claude plugin marketplace add /path/to/claude-mods
claude plugin install jump@sardor-mods
```

New sessions load it on start. A session that was already running loads it after
you type `/reload-plugins` in it, best while Claude is idle.

Remove it with `claude plugin uninstall jump@sardor-mods`.
