# Project Nebula local server: no-cache static files + live activity.
#  * watches every mapped project folder (FSEvents via watchdog) -> any edit by you, Claude, Codex, Cursor... lights up
#  * scans running coding agents every 4 s and which project folder each one is in -> agents.json
#  * Claude Code hooks add richer events (reads, searches, what it is doing) via activity-hook.py
import http.server, os, json, re, time, threading, subprocess, fcntl
HERE = os.path.dirname(os.path.abspath(__file__)); os.chdir(HERE)
ACT, AG = os.path.join(HERE, "activity.json"), os.path.join(HERE, "agents.json")
SKIP = re.compile(r"/(\.git|node_modules|build|dist|\.gradle|\.next|out|Pods|\.dart_tool|__pycache__|\.venv|venv|target|graphify-out|\.idea|\.kotlin|coverage|\.cache)(/|$)|\.(swp|tmp|lock|log|pyc|DS_Store)$|~$|/\.#")

def roots():
    try:
        m = json.load(open(os.path.expanduser("~/.graphify/global-manifest.json")))["repos"]
        return {t: os.path.dirname(os.path.dirname(v["source_path"])) for t, v in m.items()}
    except Exception: return {}

def append(e):
    with open(ACT + ".lock", "w") as lk:
        fcntl.flock(lk, fcntl.LOCK_EX)
        try: log = json.load(open(ACT))
        except Exception: log = []
        log = (log + [e])[-80:]; tmp = ACT + ".tmp2"; json.dump(log, open(tmp, "w")); os.replace(tmp, ACT)

last = {}
def file_event(kind, path):
    if SKIP.search(path) or os.path.isdir(path): return
    now = time.time()
    if now - last.get(path, 0) < 1.5: return
    last[path] = now; append({"t": round(now, 2), "src": "fs", "ev": kind, "path": path})

def watch():
    try:
        from watchdog.observers import Observer
        from watchdog.events import FileSystemEventHandler
    except ImportError:
        print("watchdog missing: run with  uv run --with watchdog python serve.py"); return
    class Hd(FileSystemEventHandler):
        def on_modified(s, e): file_event("modified", e.src_path)
        def on_created(s, e): file_event("created", e.src_path)
        def on_deleted(s, e): file_event("deleted", e.src_path)
        def on_moved(s, e): file_event("created", e.dest_path)
    ob = Observer(); seen = set()
    for r in sorted(set(roots().values())):
        if os.path.isdir(r) and not any(r.startswith(p + "/") for p in seen):
            seen.add(r); ob.schedule(Hd(), r, recursive=True)
    ob.start()

AGENTS = [("Claude Code", r"(^|/)claude( |$)"), ("Codex", r"(^|/)codex( |$)"), ("Gemini CLI", r"(^|/)gemini( |$)"),
          ("Aider", r"(^|/)aider( |$)"), ("OpenCode", r"(^|/)opencode( |$)"), ("Cursor Agent", r"(^|/)cursor-agent( |$)"),
          ("Goose", r"(^|/)goose( |$)"), ("Amp", r"(^|/)amp( |$)"), ("Qwen Code", r"(^|/)qwen( |$)"), ("Crush", r"(^|/)crush( |$)")]
def cwd_of(pid):
    try:
        o = subprocess.run(["lsof", "-a", "-d", "cwd", "-p", str(pid), "-Fn"], capture_output=True, text=True, timeout=3).stdout
        return next((l[1:] for l in o.splitlines() if l.startswith("n")), "")
    except Exception: return ""
def scan():
    cache = {}
    while True:
        out = []
        try:
            ps = subprocess.run(["ps", "-axo", "pid=,args="], capture_output=True, text=True, timeout=3).stdout
            for line in ps.splitlines():
                pid, _, args = line.strip().partition(" ")
                for name, rx in AGENTS:
                    if re.search(rx, args.strip().split("  ")[0][:200]) and "serve.py" not in args:
                        if pid not in cache: cache[pid] = cwd_of(pid)
                        if cache[pid]: out.append({"agent": name, "pid": int(pid), "cwd": cache[pid]})
                        break
        except Exception: pass
        tmp = AG + ".tmp"; json.dump({"t": time.time(), "agents": out}, open(tmp, "w")); os.replace(tmp, AG)
        time.sleep(4)

class H(http.server.SimpleHTTPRequestHandler):
    def end_headers(self):
        self.send_header("Cache-Control", "no-store, max-age=0"); self.send_header("X-Nebula", "live"); super().end_headers()
    def log_message(self, *a): pass
threading.Thread(target=watch, daemon=True).start(); threading.Thread(target=scan, daemon=True).start()
http.server.ThreadingHTTPServer(("127.0.0.1", 8765), H).serve_forever()
