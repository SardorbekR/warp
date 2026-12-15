#!/bin/bash
# WarpOss: make Codex typed in a WarpOss tab run inside that tab
# (`codex --no-daemon`), so Warp's Codex plugin can report to the sidebar again.
# Installs ~/.warp-oss/shell/codex-in-tab.zsh and adds one line to ~/.zshrc
# that loads it (after backing ~/.zshrc up). Undo: run uninstall.sh.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SRC="$HERE/codex-in-tab.zsh"
DEST_DIR="$HOME/.warp-oss/shell"
DEST="$DEST_DIR/codex-in-tab.zsh"
ZSHRC="$HOME/.zshrc"
BACKUPS="$HOME/SideProjects/warp-custom/backups"
MARK='.warp-oss/shell/codex-in-tab.zsh'
LINE='if [ -r "$HOME/.warp-oss/shell/codex-in-tab.zsh" ]; then source "$HOME/.warp-oss/shell/codex-in-tab.zsh"; fi  # WarpOss: Codex status in the sidebar'

[ -f "$SRC" ] || { echo "Missing $SRC" >&2; exit 1; }
zsh -n "$SRC" || { echo "codex-in-tab.zsh has a syntax error; nothing changed" >&2; exit 1; }
[ -f "$ZSHRC" ] || { echo "No ~/.zshrc; nothing changed" >&2; exit 1; }
[ ! -L "$ZSHRC" ] || { echo "~/.zshrc is a link; nothing changed" >&2; exit 1; }

mkdir -p "$DEST_DIR" "$BACKUPS"
cp "$SRC" "$DEST"
echo "Installed $DEST"

if grep -qF "$MARK" "$ZSHRC"; then
  echo "~/.zshrc already loads it"
else
  BACKUP="$BACKUPS/zshrc-before-codex-in-tab-$(date +%Y%m%d-%H%M%S)-$$"
  cp -p "$ZSHRC" "$BACKUP"
  echo "Backed up ~/.zshrc to $BACKUP"
  # Keep the last existing line intact if the file doesn't end with a newline.
  if [ -s "$ZSHRC" ] && [ "$(tail -c 1 "$ZSHRC" | od -An -c | tr -d ' ')" != '\n' ]; then
    printf '\n' >> "$ZSHRC"
  fi
  printf '%s\n' "$LINE" >> "$ZSHRC"
  echo "Added one line to the end of ~/.zshrc"
fi

# Check: a WarpOss-like interactive zsh defines the function, other terminals don't.
in_warposs="$( (env __CFBundleIdentifier=dev.warp.WarpOss zsh -ic 'whence -w codex' 2>/dev/null </dev/null || true) | tail -1)"
elsewhere="$( (env __CFBundleIdentifier=com.apple.Terminal zsh -ic 'whence -w codex' 2>/dev/null </dev/null || true) | tail -1)"
echo "WarpOss tabs: $in_warposs"
echo "Other terminals: $elsewhere"
if [ "$in_warposs" = "codex: function" ] && [ "$elsewhere" != "codex: function" ]; then
  echo "OK. Open a NEW WarpOss tab and run codex there. Tabs already running Codex are unchanged."
else
  echo "Check failed: tell Claude what the two lines above say." >&2
  exit 1
fi
