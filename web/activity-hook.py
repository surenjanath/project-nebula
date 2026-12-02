#!/usr/bin/env python3
"""Claude Code hook: records what Claude is touching so Project Nebula can light it up live.
Writes the last 80 events to ~/.graphify/galaxy/activity.json. Never fails, never blocks."""
import sys, json, os, time
try: import fcntl
except ImportError: fcntl = None   # Windows
try:
    d = json.load(sys.stdin)
    ev = d.get("hook_event_name", "")
    ti = d.get("tool_input") or {}
    path = (ti.get("file_path") or ti.get("notebook_path") or ti.get("path") or "").replace("\\", "/")
    what = ti.get("description") or ti.get("pattern") or ti.get("query") or ti.get("url") or ""
    if not what and d.get("tool_name") == "Bash": what = (ti.get("command") or "").split("\n")[0].split(" ")[0]
    e = {"t": round(time.time(), 2), "src": "claude", "sid": (d.get("session_id") or "")[:8], "ev": ev,
         "tool": d.get("tool_name", ""), "path": path, "cwd": (d.get("cwd") or "").replace("\\", "/"), "what": str(what)[:90]}
    f = os.path.expanduser("~/.graphify/galaxy/activity.json")
    def write():
        try: log = json.load(open(f))
        except Exception: log = []
        log = (log + [e])[-80:]
        tmp = f + ".tmp" + str(os.getpid())
        with open(tmp, "w") as t: json.dump(log, t)
        os.replace(tmp, f)
    if fcntl:
        with open(f + ".lock", "w") as lk:
            fcntl.flock(lk, fcntl.LOCK_EX); write()
    else:   # same lock-file protocol as the app on Windows
        lock = f + ".lock"
        for _ in range(50):
            try: fd = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
            except FileExistsError:
                try:
                    if time.time() - os.path.getmtime(lock) > 5: os.remove(lock)
                except OSError: pass
                time.sleep(.02); continue
            try: write()
            finally: os.close(fd); os.remove(lock)
            break
        else: write()
    # permanent monthly history for the Insights panel
    h = os.path.expanduser(time.strftime("~/.graphify/galaxy/history/%Y-%m.jsonl", time.gmtime(e["t"])))
    os.makedirs(os.path.dirname(h), exist_ok=True)
    with open(h, "a") as hf: hf.write(json.dumps(e) + "\n")
except Exception:
    pass
