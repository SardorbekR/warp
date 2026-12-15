# codex-in-tab

Since Codex 0.177 (on this Mac since 2026-12-14), a Codex tab hands its
conversation to Codex's shared background helper (the app-server daemon), which
is attached to no terminal. Warp's Codex plugin (warp@codex-warp 0.4.3) runs its
hooks there, finds no tab to write to, and skips every event. So WarpOss never
learns a tab runs Codex: no status glyph, no move to the top on a prompt, and
the row title falls back to the terminal font.

`codex --no-daemon` ("Run without the shared background server, even if it is
already running") keeps the conversation inside the tab, as before 0.177, so
the plugin's events reach the tab again.

`codex-in-tab.zsh` defines a `codex` function, only in WarpOss shells
(`__CFBundleIdentifier=dev.warp.WarpOss`). It appends `--no-daemon` only when
Codex is typed at an interactive WarpOss prompt with a terminal and opens a tab
session: `codex`, `codex <prompt>`, `codex resume ...`, `codex fork ...`
(also through the `codex-b` alias, `warposs-tab -- codex ...` and WarpOss's own
`codex resume <id>` on restore). Everything else passes through unchanged:
`codex exec`/`e`/`review` and every other subcommand, any command line that
already has `--no-daemon`, `--remote` or `--`, scripts, and commands that Claude
runs (no terminal). Appending keeps the account-failover wrapper's behaviour
(it only switches accounts for exec/e/review).

Trade-offs: closing a Codex tab (or quitting WarpOss) ends that Codex session,
as before 0.177; each Codex tab starts its own MCP servers instead of sharing
the helper's.

- `install.sh`: copies the function to `~/.warp-oss/shell/`, backs up
  `~/.zshrc` to `~/SideProjects/warp-custom/backups/`, appends one `source`
  line, and checks that a WarpOss shell gets the function and others don't.
- `uninstall.sh`: removes that line (after another backup) and the file.
- `test_function.sh`: runs the function against a fake `codex` (24 typed
  forms plus the pass-through cases). Runs nothing real.
