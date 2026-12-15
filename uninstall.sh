#!/bin/bash
# Undo install.sh: remove the ~/.zshrc line (after a backup) and the function file.
set -euo pipefail
ZSHRC="$HOME/.zshrc"
DEST="$HOME/.warp-oss/shell/codex-in-tab.zsh"
BACKUPS="$HOME/SideProjects/warp-custom/backups"
MARK='.warp-oss/shell/codex-in-tab.zsh'
if [ -f "$ZSHRC" ] && grep -qF "$MARK" "$ZSHRC"; then
  mkdir -p "$BACKUPS"
  BACKUP="$BACKUPS/zshrc-before-codex-in-tab-removal-$(date +%Y%m%d-%H%M%S)-$$"
  cp -p "$ZSHRC" "$BACKUP"
  # grep exits 1 when no other line is left (fine); any other failure stops here.
  grep -vF "$MARK" "$BACKUP" > "$ZSHRC" || [ $? -eq 1 ]
  echo "Removed the line from ~/.zshrc (backup: $BACKUP)"
else
  echo "~/.zshrc doesn't load it"
fi
rm -f "$DEST"
echo "Removed $DEST. New WarpOss tabs run plain codex again."
