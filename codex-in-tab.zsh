# WarpOss: run interactive Codex inside the tab instead of Codex's shared
# background helper (Codex 0.177+ "daemon"), so Warp's Codex plugin can find
# the tab: the sidebar then shows Codex's status and moves the tab up on each
# prompt. It only adds --no-daemon (at the end) when you type `codex`,
# `codex <prompt>`, `codex resume ...` or `codex fork ...` at a WarpOss prompt.
# Scripts, Claude's commands, `codex exec` and every other subcommand run
# unchanged. Undo: remove the line that sources this file from ~/.zshrc.
if [[ "${__CFBundleIdentifier:-}" == "dev.warp.WarpOss" ]]; then
  function codex {
    if [[ ! -o interactive || ! -t 0 || ! -t 1 ]]; then
      command codex "$@"
      return
    fi
    local arg
    for arg in "$@"; do
      case "$arg" in
        # Already chosen, or not meant for a local tab: leave as typed.
        --no-daemon|--remote|--remote=*|--)
          command codex "$@"
          return ;;
        # Subcommands that don't open a tab session.
        agents|tcp-tunnel|exec|e|review|login|git-credential|logout|mcp|\
        plugin|app-server|remote-control|app|completion|update|doctor|\
        sandbox|debug|execpolicy|queue|archive|delete|migrate-rollouts|\
        migrate-nfs-db|unarchive|responses-api-proxy|exec-server|features|\
        help|-h|--help|-V|--version)
          command codex "$@"
          return ;;
      esac
    done
    command codex "$@" --no-daemon
  }
fi
