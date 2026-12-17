# WarpOss 10.0 install. Run it in official Warp or Terminal while WarpOss is still open: it reads
# which agy chat each WarpOss tab has open, asks you to quit WarpOss, then installs 10.0, saves
# those agy chats so 10.0 brings them back, stops Codex's shared helper and reopens WarpOss.
cd ~/SideProjects/warp-custom || exit 1
APP=/Applications/WarpOss.app
DB="$HOME/Library/Application Support/dev.warp.WarpOss/warp.sqlite"
v=$(/usr/libexec/PlistBuddy -c 'Print CFBundleVersion' "$APP/Contents/Info.plist" 2>/dev/null)
n=$(/usr/libexec/PlistBuddy -c 'Print CFBundleVersion' builds/WarpOss-v10.0.app/Contents/Info.plist 2>/dev/null)
case "$v" in
  20261206.060449) old=9.6 ;;
  20261208.140834) old=9.7 ;;
  20261210.110017) old=9.8 ;;
  20261215.201829) old=9.9 ;;
  *) old= ;;
esac
running() { ps -axo command= | grep -q '[W]arpOss.app/Contents/MacOS/warp-oss'; }
problem=
if [ "${__CFBundleIdentifier:-}" = dev.warp.WarpOss ]; then problem="This runs in WarpOss, which it asks you to quit. Run it in official Warp or Terminal instead"
elif [ -z "$old" ]; then problem="Expected version 9.6, 9.7, 9.8 or 9.9 but found '$v' installed"
elif [ "$n" != 20261217.125542 ]; then problem="builds/WarpOss-v10.0.app is missing or isn't the tested build (found '$n')"
elif [ "$(git -C agy-hooks rev-parse HEAD 2>/dev/null)" != 838aaf29afb183baab6ee31908279f4cbb083e54 ]; then problem="The agy-hooks folder isn't on the tested hook version"
elif [ "$(shasum -a 256 agy-tabs.py 2>/dev/null | cut -d' ' -f1)" != 30fe30c18215c489776f086fc7ab0163a1809bea8cbc3c2502af17fe96aa3885 ]; then problem="agy-tabs.py is missing or isn't the tested version"
elif [ -e "backups/WarpOss-v$old.app" ] || [ -e backups/warp-before-v10.0.sqlite ]; then problem="A backup from an earlier try exists in backups/"
elif [ ! -f "$DB" ]; then problem="The WarpOss database is missing"
fi

installed=no
PLAN=
if [ -n "$problem" ]; then echo "$problem, so nothing was changed."
elif ! PLAN=$(mktemp "${TMPDIR:-/tmp}/warposs-v10-plan.XXXXXX"); then echo "A temporary file couldn't be made, so nothing was changed."
elif ! python3 -I agy-tabs.py capture "$PLAN" "$DB"; then :
elif running; then echo "WarpOss is running again, so nothing was changed. Quit it and run this again."
elif ! sqlite3 "$DB" ".backup 'backups/warp-before-v10.0.sqlite'"; then
  rm -f backups/warp-before-v10.0.sqlite
  echo "WarpOss's database couldn't be backed up, so nothing was changed. Open WarpOss again."
elif ! mv "$APP" "backups/WarpOss-v$old.app"; then
  rm -f backups/warp-before-v10.0.sqlite
  echo "WarpOss $old couldn't be moved to backups/, so nothing was changed. Open WarpOss again."
elif ! ditto builds/WarpOss-v10.0.app "$APP"; then
  rm -rf "$APP" && mv "backups/WarpOss-v$old.app" "$APP" && rm -f backups/warp-before-v10.0.sqlite &&
    echo "10.0 couldn't be copied, so WarpOss $old was put back and nothing else was changed. Open WarpOss again."
else installed=yes; echo "Installed WarpOss 10.0. Version $old is in backups/WarpOss-v$old.app."
fi
# Stopped after WarpOss quit: its agy chats aren't saved, so say how to bring each one back.
if [ "$installed" != yes ] && [ -s "$PLAN" ]; then python3 -I agy-tabs.py manual "$PLAN"; fi

if [ "$installed" = yes ]; then
  # The agy chats that were open in WarpOss tabs, saved so 10.0 resumes them in their tabs.
  python3 -I agy-tabs.py apply "$PLAN" "$DB" || echo "The open agy chats couldn't be saved (see above)."

  # The agy hook now also sends the chat id, which 10.0 needs to bring agy chats back next time.
  bash agy-hooks/install.sh | grep -v '^New agy sessions use it'
  if [ "${PIPESTATUS[0]}" = 0 ]; then echo "Updated the agy hook."
  else echo "The agy hook was not updated (see above). WarpOss 10.0 works, but it can't bring agy chats back until the hook is updated."
  fi

  # Codex's shared helper still holds the chats of the Codex tabs that just closed; stopping it
  # lets `codex resume` open them at once. Left running if a Codex chat is open elsewhere.
  CODEX=/opt/homebrew/bin/codex
  [ -x "$CODEX" ] || CODEX=$(command -v codex 2>/dev/null)
  if [ -n "$CODEX" ] && ps -axo command= | grep -q '[a]pp-server .*--managed-daemon'; then
    for i in 1 2 3 4 5 6 7 8 9 10; do
      ps -axo tty=,ucomm= | awk '$1 != "??" && $2 == "codex"' | grep -q . || break
      sleep 1
    done
    if ps -axo tty=,ucomm= | awk '$1 != "??" && $2 == "codex"' | grep -q .; then echo "A Codex chat is still open in another terminal, so Codex's helper was left running."
    elif env -u CODEX_HOME "$CODEX" app-server daemon stop; then echo "Stopped Codex's shared helper; it starts again by itself when you run codex."
    else echo "Codex's helper couldn't be stopped (see above). If codex resume says a chat is in use, wait a minute and try again."
    fi
  fi

  # The Claude image previews add-on (peek) from 9.9, added next to jump, paths and queue without touching them.
  M=claude-mods
  if [ -d "$M/peek" ]; then echo "The peek add-on is already there."
  elif [ -e backups/claude-mods-before-peek ]; then echo "backups/claude-mods-before-peek already exists, so the peek add-on was not added."
  else
    cp -Rp "$M" backups/claude-mods-before-peek &&
    git -C warp archive 68c237f297a98e4e9b8dbe52ee26f937ccac8d82 peek | tar -x -C "$M" &&
    python3 -I -c '
import json, sys
path = sys.argv[1]
data = json.load(open(path))
if not any(p.get("name") == "peek" for p in data["plugins"]):
    data["plugins"].append({"name": "peek", "source": "./peek", "description": "Small pictures of the images Claude reads, under \"Read N files\", and of the image files a reply names."})
    json.dump(data, open(path, "w"), indent=2)
    open(path, "a").write("\n")
' "$M/.claude-plugin/marketplace.json" &&
    claude plugin marketplace update sardor-mods &&
    claude plugin install peek@sardor-mods &&
    echo "Added the peek add-on. Claude sessions you start from now on show image previews."
  fi
  python3 -I agy-tabs.py summary "$PLAN"
  open "$APP"
fi
[ -n "$PLAN" ] && rm -f "$PLAN"
