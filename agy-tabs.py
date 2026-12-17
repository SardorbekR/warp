"""WarpOss 10.0 install helper: brings the agy (Antigravity CLI) chats open in WarpOss back after
the restart, without /quit in each agy tab.

  capture PLAN DB  While WarpOss runs: find each agy chat open in a WarpOss tab and the tab it runs
                   in, keep checking until WarpOss has quit, then write PLAN (JSON).
  apply PLAN DB    After WarpOss quit: save each chat in its tab's record in WarpOss's database,
                   so WarpOss 10.0 resumes it with `agy --conversation=<id>` like a Claude tab.
  summary PLAN     Lists the Codex tabs that were open, which need `codex resume` by hand.
  manual PLAN      When the install stopped after WarpOss quit: the command for each agy chat.
  check DB         Read-only: prints what capture would find now, without waiting.

A chat is only tied to a tab when every link is exact, else it is listed with the command that
resumes it by hand:
  - chat: the agy process holds its chat's presence lock open
    (~/.gemini/antigravity-cli/presence/<id>.lock); exactly one.
  - process -> shell session: WarpOss's command history (commands table) has exactly one
    unfinished `agy` command started from 3 s before the second the process started (ps shows
    whole seconds) to 2 s after it, and it is the only unfinished command of its shell session.
  - shell session -> tab: that session's finished commands join WarpOss's saved blocks on the
    exact start and end time (both copied from the same block), all in one pane.
  - the pane's saved folder is the agy process's folder, and the pane has no agent record.
A chat closed before WarpOss quit stays closed: its agy process went away while its shell kept
running (seen twice, 2 s apart), or WarpOss's history shows its command finished.
Reads WarpOss's database read-only while WarpOss runs; writes only in `apply`, after it quit.
"""
import datetime
import json
import os
import re
import sqlite3
import subprocess
import sys
import time
import urllib.parse

HOME = os.path.expanduser("~")
AGY_HOME = os.path.join(HOME, ".gemini", "antigravity-cli")
WARPOSS_EXE = "/Applications/WarpOss.app/Contents/MacOS/warp-oss"
LOCK_RE = re.compile(r"/\.gemini/antigravity-cli/presence/([^/]+)\.lock$")
TOKEN_RE = re.compile(r"^[A-Za-z0-9._:][A-Za-z0-9._:-]{0,127}$")
SHELLS = {"zsh", "bash", "fish", "sh", "-zsh", "-bash", "-fish", "-sh"}
POLL_SECONDS = 2.0
# An agy not tied to its tab that was last seen this long before WarpOss went away was quit on
# purpose, so it isn't listed. (One tied to its tab is checked in WarpOss's history instead: its
# command is finished when it ended before WarpOss quit.)
KEEP_IF_SEEN_WITHIN = 5.0
WAIT_LIMIT_SECONDS = 30 * 60


def run(args):
    try:
        out = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                             env=dict(os.environ, LC_ALL="C"), timeout=30)
    except (OSError, subprocess.SubprocessError):
        return ""
    return out.stdout.decode("utf-8", "replace")


def processes():
    """pid -> (ppid, ucomm, comm path)."""
    table = {}
    for line in run(["ps", "-axo", "pid=,ppid=,ucomm="]).splitlines():
        parts = line.split(None, 2)
        if len(parts) == 3 and parts[0].isdigit() and parts[1].isdigit():
            table[int(parts[0])] = [int(parts[1]), parts[2].strip(), ""]
    for line in run(["ps", "-axo", "pid=,comm="]).splitlines():
        parts = line.strip().split(None, 1)
        if len(parts) == 2 and parts[0].isdigit() and int(parts[0]) in table:
            table[int(parts[0])][2] = parts[1].strip()
    return table


def warposs_pids(table):
    return {pid for pid, (_, _, comm) in table.items() if comm.endswith(WARPOSS_EXE)}


def start_epoch(pid):
    text = run(["ps", "-o", "lstart=", "-p", str(pid)]).strip()
    try:
        return time.mktime(time.strptime(text, "%a %b %d %H:%M:%S %Y"))
    except ValueError:
        return None


def open_files(pid):
    return [line[1:] for line in run(["lsof", "-p", str(pid), "-Fn"]).splitlines()
            if line.startswith("n")]


def cwd_of(pid):
    for line in run(["lsof", "-a", "-p", str(pid), "-d", "cwd", "-Fn"]).splitlines():
        if line.startswith("n"):
            return line[1:]
    return None


def same_dir(a, b):
    if not a or not b:
        return False
    try:
        return os.path.realpath(a) == os.path.realpath(b)
    except OSError:
        return False


def db_text(epoch):
    return datetime.datetime.fromtimestamp(epoch, datetime.timezone.utc).strftime(
        "%Y-%m-%d %H:%M:%S")


def first_word(command):
    words = (command or "").strip().split()
    return os.path.basename(words[0]) if words else ""


def find_pane(db, started, cwd):
    """(pane uuid in hex, WarpOss command row id) of the agy started at `started`, or a reason
    it can't be told."""
    lo, hi = db_text(started - 3), db_text(started + 2)
    rows = db.execute(
        "select id, command, session_id from commands where completed_ts is null"
        " and start_ts >= ? and start_ts < ?", (lo, hi)).fetchall()
    rows = [r for r in rows if first_word(r[1]) in ("agy", "antigravity")]
    if len(rows) != 1:
        return None, None, "its start isn't in WarpOss's command history exactly once"
    command_id, _, session = rows[0]
    if session is None:
        return None, None, "WarpOss didn't record its shell session"
    unfinished = db.execute(
        "select count(*) from commands where session_id = ? and completed_ts is null",
        (session,)).fetchone()[0]
    if unfinished != 1:
        return None, None, "its shell session has other unfinished commands"
    panes = db.execute(
        "select hex(b.pane_leaf_uuid), count(*) from commands c join blocks b"
        " on b.start_ts = c.start_ts and b.completed_ts = c.completed_ts"
        " where c.session_id = ? and c.completed_ts is not null group by 1",
        (session,)).fetchall()
    if len(panes) != 1:
        return None, None, "its tab can't be told from WarpOss's saved commands"
    uuid = panes[0][0]
    row = db.execute("select cwd, cli_agent_session from terminal_panes where hex(uuid) = ?",
                     (uuid,)).fetchall()
    if len(row) != 1:
        return None, None, "its tab isn't in WarpOss's saved tabs"
    pane_cwd, record = row[0]
    if not same_dir(pane_cwd, cwd):
        return None, None, "its tab's saved folder differs from agy's folder"
    if record:
        return None, None, "its tab already has an agent saved"
    return uuid, command_id, None


def capture_once(db_path):
    table = processes()
    warposs = warposs_pids(table)
    found = {}
    codex_tabs = []
    if not warposs:
        return False, found, codex_tabs, set(table)
    db = sqlite3.connect("file:%s?mode=ro" % urllib.parse.quote(db_path), uri=True, timeout=5)
    try:
        for pid, (ppid, ucomm, _) in table.items():
            if ucomm not in ("agy", "codex"):
                continue
            shell = table.get(ppid)
            in_tab = shell is not None and os.path.basename(shell[1]) in SHELLS \
                and shell[0] in warposs
            if not in_tab:
                continue
            cwd = cwd_of(pid)
            if ucomm == "codex":
                codex_tabs.append(os.path.basename(cwd or "?"))
                continue
            entry = {"pid": pid, "shell": ppid, "cwd": cwd, "chat": None, "pane": None,
                     "command": None, "why": None, "closed": False}
            chats = {m.group(1) for m in (LOCK_RE.search(n) for n in open_files(pid)) if m}
            if len(chats) == 1 and TOKEN_RE.match(next(iter(chats))):
                entry["chat"] = next(iter(chats))
            else:
                entry["why"] = "agy doesn't show which chat it has open"
            started = start_epoch(pid)
            if entry["chat"] and started is not None and cwd:
                entry["pane"], entry["command"], entry["why"] = find_pane(db, started, cwd)
            elif entry["chat"]:
                entry["why"] = "its start time or folder can't be read"
            found[pid] = entry
    finally:
        db.close()
    return True, found, codex_tabs, set(table)


def merge(found, seen, reading, now):
    for pid, entry in reading.items():
        old = found.get(pid)
        # A reading taken while WarpOss quits may miss parts: keep the fuller one.
        if old is None or entry["pane"] or not old["pane"]:
            entry["closed"] = bool(old and old["closed"])
            found[pid] = entry
        seen[pid] = now


def capture(plan_path, db_path):
    try:
        running, found, codex_tabs, _ = capture_once(db_path)
    except sqlite3.Error as err:
        print("WarpOss's database couldn't be read (%s), so nothing was changed." % err)
        return 1
    if not running:
        json.dump({"captured": False}, open(plan_path, "w"))
        return 0
    seen = {pid: time.time() for pid in found}
    print("agy chats open in WarpOss: %d" % len(found))
    for entry in found.values():
        print("  %s: %s" % (os.path.basename(entry["cwd"] or "?"),
                            "comes back by itself in its tab" if entry["pane"]
                            else "can't be tied to its tab (%s)" % entry["why"]))
    print("Now quit WarpOss with Cmd-Q. This waits until it has quit "
          "(Ctrl-C stops it here with nothing changed).")
    sys.stdout.flush()
    waited = 0.0
    gone_at = None
    # Readings in a row in which an agy had gone while its shell still ran: it was closed in its
    # tab (/quit, Ctrl-C), not by the WarpOss quit, which ends the shell with it.
    gone_shell_alive = {}
    try:
        while waited < WAIT_LIMIT_SECONDS:
            time.sleep(POLL_SECONDS)
            waited += POLL_SECONDS
            try:
                running, reading, now_codex, live = capture_once(db_path)
            except sqlite3.Error:
                continue
            if not running:
                gone_at = time.time()
                break
            merge(found, seen, reading, time.time())
            codex_tabs = now_codex or codex_tabs
            for pid, entry in found.items():
                if pid in live or entry["shell"] not in live:
                    gone_shell_alive[pid] = 0
                else:
                    gone_shell_alive[pid] = gone_shell_alive.get(pid, 0) + 1
                    if gone_shell_alive[pid] >= 2:
                        entry["closed"] = True
    except KeyboardInterrupt:
        print("\nStopped. Nothing was changed.")
        return 130
    if gone_at is None:
        print("WarpOss didn't quit within 30 minutes, so nothing was changed.")
        return 1
    # A chat tied to its tab is checked against WarpOss's history after the quit (see `apply`);
    # others are only listed when they were still open when WarpOss quit.
    kept = [e for pid, e in found.items()
            if e["pane"] or gone_at - seen.get(pid, 0) <= KEEP_IF_SEEN_WITHIN]
    json.dump({"captured": True, "agy": kept, "codex_tabs": codex_tabs},
              open(plan_path, "w"))
    return 0


def alive(pid):
    return run(["ps", "-o", "pid=", "-p", str(pid)]).strip() == str(pid)


def record_for(entry):
    chat = entry["chat"]
    record = {
        "v": 1,
        "agent": "Antigravity",
        "session_id": chat,
        "launch_cwd": entry["cwd"],
        "launched_locally": True,
        "evidently_interactive": True,
        "updated_at_unix_ms": int(time.time() * 1000),
    }
    transcript = os.path.join(AGY_HOME, "brain", chat, ".system_generated", "logs",
                              "transcript_full.jsonl")
    if os.path.isfile(transcript):
        record["transcript_path"] = transcript
        record["last_activity_at_unix_ms"] = int(os.path.getmtime(transcript) * 1000)
    return record


def save(db, entry):
    """Saves `entry`'s chat in its tab. Returns None when saved, else why not."""
    db.execute("begin immediate")
    try:
        command = db.execute("select completed_ts from commands where id = ?",
                             (entry["command"],)).fetchall()
        if len(command) != 1:
            return "WarpOss's history no longer has its start"
        if command[0][0] is not None:
            return "closed"
        rows = db.execute(
            "select id, cwd, cli_agent_session from terminal_panes where hex(uuid) = ?",
            (entry["pane"],)).fetchall()
        taken = db.execute(
            "select count(*) from terminal_panes where instr(cli_agent_session, ?) > 0",
            (entry["chat"],)).fetchone()[0]
        if len(rows) != 1 or rows[0][2] or taken or not same_dir(rows[0][1], entry["cwd"]):
            return "its tab was closed or changed before WarpOss quit"
        changed = db.execute(
            "update terminal_panes set cli_agent_session = ? where id = ?"
            " and cli_agent_session is null",
            (json.dumps(record_for(entry)), rows[0][0])).rowcount
        if changed != 1:
            return "its tab couldn't be updated"
        db.execute("commit")
        return None
    finally:
        if db.in_transaction:
            db.execute("rollback")


def apply(plan_path, db_path):
    plan = json.load(open(plan_path))
    if not plan.get("captured"):
        print("WarpOss wasn't running when this started, so its open agy chats couldn't be "
              "read. In an agy tab, `agy --conversation=<id>` brings a chat back (agy prints "
              "it when you quit it).")
        return 0
    entries = plan.get("agy", [])
    closed = [e for e in entries if e.get("closed")]
    reopened = {e.get("chat") for e in entries if not e.get("closed")}
    for e in closed:
        if e.get("chat") and e["chat"] not in reopened:
            print("The agy chat in %s was closed before WarpOss quit, so it stays closed. To open "
                  "it again, run this in its tab: agy --conversation=%s"
                  % (os.path.basename(e.get("cwd") or "?"), e["chat"]))
    entries = [e for e in entries if not e.get("closed")]
    linked = [e for e in entries if e.get("chat") and e.get("pane") and e.get("command")]
    for _ in range(10):
        if not any(alive(e["pid"]) for e in linked):
            break
        time.sleep(1)
    by_hand = []
    db = sqlite3.connect(db_path, timeout=10, isolation_level=None)
    try:
        for e in entries:
            chat, folder = e.get("chat"), os.path.basename(e.get("cwd") or "?")
            if e not in linked:
                by_hand.append((folder, chat, e.get("why")))
                continue
            if alive(e["pid"]):
                by_hand.append((folder, chat, "agy was still running after WarpOss quit"))
                continue
            try:
                why = save(db, e)
            except sqlite3.Error as err:
                why = "WarpOss's database couldn't be written (%s)" % err
            if why is None:
                print("Saved the agy chat in %s: WarpOss 10.0 brings it back in its tab."
                      % folder)
            elif why == "closed":
                print("The agy chat in %s ended before WarpOss quit, so it stays closed. To "
                      "open it again, run this in its tab: agy --conversation=%s"
                      % (folder, chat))
            else:
                by_hand.append((folder, chat, why))
    finally:
        db.close()
    for folder, chat, why in by_hand:
        if chat:
            print("The agy chat in %s wasn't saved (%s). To bring it back, run this in its "
                  "tab: agy --conversation=%s" % (folder, why, chat))
        else:
            print("The agy chat in %s wasn't saved (%s)." % (folder, why))
    return 0


def check(db_path):
    """Read-only: what `capture` would find right now, without waiting for WarpOss to quit."""
    running, found, codex_tabs, _ = capture_once(db_path)
    print("WarpOss running: %s" % running)
    for e in found.values():
        print("agy pid %s in %s: chat %s, tab %s, history row %s%s" % (
            e["pid"], e["cwd"], e["chat"], e["pane"], e["command"],
            "" if e["pane"] else " (not tied: %s)" % e["why"]))
    print("Codex tabs: %s" % ", ".join(sorted(codex_tabs)))
    return 0


def manual(plan_path):
    """The install stopped after WarpOss quit: how to bring each agy chat back by hand."""
    plan = json.load(open(plan_path))
    for e in plan.get("agy", []):
        if e.get("chat"):
            print("The agy chat that was open in %s comes back when you run this in a tab "
                  "there: agy --conversation=%s" % (os.path.basename(e.get("cwd") or "?"),
                                                     e["chat"]))
    return 0


def summary(plan_path):
    plan = json.load(open(plan_path))
    codex = plan.get("codex_tabs") or []
    if codex:
        print("Codex tabs don't come back by themselves (Codex's shared helper kept their chats "
              "from WarpOss). In each, run `codex resume` and pick the chat: %s."
              % ", ".join(sorted(codex)))
    return 0


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "capture":
        try:
            sys.exit(capture(sys.argv[2], sys.argv[3]))
        except KeyboardInterrupt:
            print("\nStopped. Nothing was changed.")
            sys.exit(130)
        except Exception as err:  # pylint: disable=broad-except
            print("The open agy chats couldn't be read (%r), so nothing was changed." % err)
            sys.exit(1)
    if len(sys.argv) == 4 and sys.argv[1] == "apply":
        sys.exit(apply(sys.argv[2], sys.argv[3]))
    if len(sys.argv) == 3 and sys.argv[1] == "check":
        sys.exit(check(sys.argv[2]))
    if len(sys.argv) == 3 and sys.argv[1] == "summary":
        sys.exit(summary(sys.argv[2]))
    if len(sys.argv) == 3 and sys.argv[1] == "manual":
        try:
            sys.exit(manual(sys.argv[2]))
        except (OSError, ValueError):
            sys.exit(0)
    sys.exit("usage: capture PLAN DB | apply PLAN DB | summary PLAN | manual PLAN | check DB")
