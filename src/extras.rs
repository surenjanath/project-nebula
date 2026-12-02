//! Background extras: running jobs (builds, tests, dev servers), site watch, commitments,
//! "what Claude changed", stuck detector, and the replay / Claude-session endpoints.
use super::{append_activity, append_history, galaxy, hist_file, local_now, notify, now, prefs, set_pref};
use super::platform::cmd;
use serde_json::{json, Value};
use std::{collections::HashMap, fs, path::Path, thread, time::{Duration, Instant}};

/// (root, tag) for every mapped project, longest root first.
pub fn roots_tags() -> Vec<(String, String)> {
    let mut v = super::manifest_roots(); v.sort_by_key(|(r, _)| std::cmp::Reverse(r.len())); v
}
pub fn project_of(roots: &[(String, String)], p: &str) -> Option<String> {
    roots.iter().find(|(r, _)| p == r || p.starts_with(&format!("{r}/"))).map(|(_, n)| n.clone())
}
fn read_json(name: &str) -> Value { fs::read_to_string(galaxy().join(name)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default() }
fn write_json(name: &str, v: &Value) { let tmp = galaxy().join(format!("{name}.tmp")); if fs::write(&tmp, v.to_string()).is_ok() { let _ = fs::rename(tmp, galaxy().join(name)); } }

// ---------------------------------------------------------------- running jobs
/// Recognises builds, tests and dev servers from a process's command line. Returns a short label.
pub fn job_label(args: &str) -> Option<String> {
    let a: Vec<&str> = args.split_whitespace().collect();
    let prog = |i: usize| a.get(i).map(|x| x.rsplit('/').next().unwrap_or(x)).unwrap_or("");
    let after = |key: &str| a.iter().position(|x| x.ends_with(key)).and_then(|i| a.get(i + 1)).map(|s| s.to_string()).unwrap_or_default();
    let p0 = prog(0);
    if args.contains("org.gradle.wrapper.GradleWrapperMain") || p0 == "gradle" {
        let tasks: Vec<&str> = a.iter().rev().take_while(|x| !x.contains("GradleWrapperMain") && !x.starts_with('-')).copied().collect();
        return Some(format!("gradle {}", tasks.into_iter().rev().collect::<Vec<_>>().join(" ")).trim().to_string()); }
    if p0 == "cargo" && matches!(prog(1), "build" | "run" | "test" | "check" | "clippy" | "bench") { return Some(format!("cargo {}", prog(1))) }
    if matches!(p0, "npm" | "pnpm" | "yarn" | "bun") && matches!(prog(1), "run" | "test" | "dev" | "build" | "start") {
        return Some(format!("{p0} {}", if prog(1) == "run" { prog(2) } else { prog(1) }).trim().to_string()); }
    if p0 == "node" || p0 == "bun" { for (k, l) in [("next", "next"), ("vite", "vite"), ("webpack", "webpack"), ("astro", "astro"), ("nuxt", "nuxt"), ("jest", "jest"), ("vitest", "vitest"), ("tsc", "tsc")] {
        if a.iter().skip(1).take(2).any(|x| x.ends_with(&format!("/{k}")) || x.ends_with(&format!("/{k}.js")) || x.ends_with(&format!("{k}/bin/{k}.js"))) { return Some(format!("{l} {}", after(k)).trim().to_string()) } } }
    if p0.starts_with("python") || p0 == "uv" {
        if a.iter().any(|x| x.ends_with("pytest")) { return Some("pytest".into()) }
        if a.iter().any(|x| x.ends_with("uvicorn")) { return Some("uvicorn server".into()) }
        if a.iter().any(|x| *x == "runserver") { return Some("django server".into()) }
        if a.iter().any(|x| x.ends_with("streamlit")) { return Some("streamlit".into()) } }
    if p0 == "pytest" { return Some("pytest".into()) }
    if p0 == "uvicorn" || p0 == "gunicorn" { return Some(format!("{p0} server")) }
    if p0 == "docker" && matches!(prog(1), "build" | "compose") { return Some(format!("docker {}", prog(1))) }
    if p0 == "go" && matches!(prog(1), "build" | "run" | "test") { return Some(format!("go {}", prog(1))) }
    if p0 == "swift" && matches!(prog(1), "build" | "test" | "run") { return Some(format!("swift {}", prog(1))) }
    if p0 == "xcodebuild" { return Some("xcodebuild".into()) }
    if p0 == "flutter" && matches!(prog(1), "run" | "build" | "test") { return Some(format!("flutter {}", prog(1))) }
    if p0.starts_with("qemu-system") && args.contains("-avd") { return Some(format!("emulator {}", after("-avd"))) }
    if p0 == "emulator" { return Some(format!("emulator {}", after("-avd")).trim().to_string()) }
    None
}
/// Tracks jobs across scans; logs a finished job (with its duration) to the activity feed and history.
pub struct Jobs { seen: HashMap<String, (f64, String, String)> }   // pid -> (start, label, cwd)
impl Jobs {
    pub fn new() -> Self { Jobs { seen: HashMap::new() } }
    pub fn update(&mut self, found: Vec<(String, String, String)>) -> Vec<Value> {   // (pid, label, cwd)
        let t = now(); let mut out = vec![];
        let live: std::collections::HashSet<String> = found.iter().map(|f| f.0.clone()).collect();
        for (pid, label, cwd) in found {
            let e = self.seen.entry(pid.clone()).or_insert((t, label.clone(), cwd.clone()));
            out.push(json!({"pid": pid, "label": e.1, "cwd": e.2, "since": e.0}));
        }
        let gone: Vec<String> = self.seen.keys().filter(|k| !live.contains(*k)).cloned().collect();
        for pid in gone { if let Some((st, label, cwd)) = self.seen.remove(&pid) {
            let dur = t - st; if dur < 3.0 { continue }
            let e = json!({"t": (t * 100.0).round() / 100.0, "src": "job", "ev": "finished", "what": label, "cwd": cwd, "dur": dur.round(), "path": ""});
            append_activity(e);   // append_activity also writes history
        } }
        out
    }
}

// ---------------------------------------------------------------- site watch
/// Every 5 minutes, checks the sites in watch.json; writes sites.json and notifies when one goes down or comes back.
pub fn watch_sites() {
    let mut was_up: HashMap<String, bool> = HashMap::new();
    loop {
        let cfg = read_json("watch.json"); let mut out = serde_json::Map::new(); let prev = read_json("sites.json");
        for s in cfg["sites"].as_array().cloned().unwrap_or_default() {
            let (Some(name), Some(url)) = (s["name"].as_str(), s["url"].as_str()) else { continue };
            let r = cmd("curl").args(["-s", "-o", if cfg!(windows) { "NUL" } else { "/dev/null" }, "-L", "--max-time", "12", "-w", "%{http_code} %{time_total}", url]).output().ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
            let mut it = r.split_whitespace(); let code: u32 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0); let secs: f64 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
            let up = (200..400).contains(&code);
            let since = if prev[name]["up"].as_bool() == Some(up) { prev[name]["since"].as_f64().unwrap_or(now()) } else { now() };
            if let Some(&w) = was_up.get(name) { if w != up { if up { notify(&format!("{name} is back up"), &format!("{url} answered {code} in {:.1}s", secs)) }
                else { notify(&format!("{name} is down"), &format!("{url} answered {}", if code == 0 { "nothing (timeout or no connection)".to_string() } else { code.to_string() })) } } }
            was_up.insert(name.to_string(), up);
            out.insert(name.into(), json!({"url": url, "project": s["project"], "code": code, "ms": (secs * 1000.0).round(), "up": up, "t": now(), "since": since}));
        }
        write_json("sites.json", &Value::Object(out));
        thread::sleep(Duration::from_secs(300));
    }
}

// ---------------------------------------------------------------- commitments
/// One reminder at 20:00 if any of today's commitments are not ticked.
pub fn commitments_check() {
    let (_, hr, date) = local_now(); let p = prefs();
    if hr < 20 || p["commit_reminded"].as_str() == Some(date.as_str()) { return }
    set_pref("commit_reminded", date.clone().into());
    let items = read_json("commitments.json")["items"].as_array().cloned().unwrap_or_default();
    let done: Vec<String> = p["done"][&date].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let open: Vec<String> = items.iter().filter(|i| i["until"].as_str().is_none_or(|u| u >= date.as_str()) && !done.iter().any(|d| Some(d.as_str()) == i["id"].as_str()))
        .filter_map(|i| i["title"].as_str().map(String::from)).collect();
    if !open.is_empty() { notify(&format!("{} thing{} left for today", open.len(), if open.len() == 1 { "" } else { "s" }), &open.join(" · ")) }
}
pub fn toggle_done(id: &str) {
    let date = local_now().2; let mut p = prefs();
    let mut v: Vec<Value> = p["done"][&date].as_array().cloned().unwrap_or_default();
    if let Some(i) = v.iter().position(|x| x == id) { v.remove(i); } else { v.push(id.into()); }
    if !p["done"].is_object() { p["done"] = json!({}); }
    // keep two weeks of ticks
    let keep: serde_json::Map<String, Value> = p["done"].as_object().cloned().unwrap_or_default().into_iter().filter(|(k, _)| k.as_str() >= &date[..8]).collect();
    p["done"] = Value::Object(keep); p["done"][&date] = Value::Array(v);
    let _ = fs::write(galaxy().join("prefs.json"), p.to_string());
}

// ---------------------------------------------------------------- what Claude changed + stuck detector
fn today_events() -> Vec<Value> {
    fs::read_to_string(hist_file(now())).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|e| now() - e["t"].as_f64().unwrap_or(0.0) < 86400.0).collect()
}
/// Summarises a finished Claude session: files it edited and the uncommitted +/- lines in each (from git).
pub fn task_summary(sid: &str, project: &str, steps: u32) {
    let evs = today_events();
    let mine: Vec<&Value> = evs.iter().filter(|e| e["src"] == "claude" && e["sid"] == sid).collect();
    let start = mine.iter().rev().find(|e| e["ev"] == "UserPromptSubmit").or(mine.first()).and_then(|e| e["t"].as_f64()).unwrap_or(now());
    let mut files: Vec<String> = vec![];
    for e in &mine { if e["t"].as_f64().unwrap_or(0.0) >= start && e["ev"] == "PreToolUse" && ["Edit", "Write", "MultiEdit", "NotebookEdit"].contains(&e["tool"].as_str().unwrap_or("")) {
        if let Some(p) = e["path"].as_str() { if !p.is_empty() && !files.contains(&p.to_string()) { files.push(p.to_string()) } } } }
    let mut rows = vec![]; let (mut ta, mut td) = (0u64, 0u64);
    for f in &files {
        let dir = Path::new(f).parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
        let ns = cmd("git").args(["-C", &dir, "diff", "--numstat", "HEAD", "--", f]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        let (mut a, mut d, mut known) = (0u64, 0u64, false);
        if let Some(l) = ns.lines().next() { let mut it = l.split_whitespace(); a = it.next().and_then(|x| x.parse().ok()).unwrap_or(0); d = it.next().and_then(|x| x.parse().ok()).unwrap_or(0); known = true; }
        else { let tracked = cmd("git").args(["-C", &dir, "ls-files", "--error-unmatch", f]).output().map(|o| o.status.success()).unwrap_or(false);
            if !tracked { if let Ok(s) = fs::read_to_string(f) { a = s.lines().count() as u64; known = true; } } }
        ta += a; td += d;
        rows.push(json!({"path": f, "add": a, "del": d, "known": known}));
    }
    write_json("last_task.json", &json!({"t": now(), "start": start, "sid": sid, "project": project, "steps": steps, "files": rows, "add": ta, "del": td}));
}
/// Notices an agent going in circles (same file edited 6+ times in 10 min) or working 25+ min without changing anything.
pub struct Stuck { warned: HashMap<String, Instant>, last: f64 }
impl Stuck {
    pub fn new() -> Self { Stuck { warned: HashMap::new(), last: 0.0 } }
    pub fn check(&mut self, roots: &[(String, String)]) {
        if now() - self.last < 30.0 { return } self.last = now();
        let evs: Vec<Value> = today_events().into_iter().filter(|e| e["src"] == "claude" && now() - e["t"].as_f64().unwrap_or(0.0) < 3600.0).collect();
        let mut by: HashMap<String, Vec<&Value>> = HashMap::new(); for e in &evs { by.entry(e["sid"].as_str().unwrap_or("").to_string()).or_default().push(e); }
        for (sid, es) in by {
            if es.last().is_some_and(|e| e["ev"] == "Stop" || now() - e["t"].as_f64().unwrap_or(0.0) > 300.0) { continue }   // finished or idle
            let task_start = es.iter().rev().find(|e| e["ev"] == "UserPromptSubmit").and_then(|e| e["t"].as_f64()).unwrap_or(es[0]["t"].as_f64().unwrap_or(now()));
            let task: Vec<&&Value> = es.iter().filter(|e| e["t"].as_f64().unwrap_or(0.0) >= task_start).collect();
            let proj = task.iter().find_map(|e| e["path"].as_str().filter(|p| !p.is_empty()).and_then(|p| project_of(roots, p)))
                .or_else(|| task.iter().find_map(|e| e["cwd"].as_str().map(|c| c.rsplit('/').next().unwrap_or(c).to_string()))).unwrap_or_default();
            let mut per: HashMap<&str, u32> = HashMap::new();
            for e in &task { if now() - e["t"].as_f64().unwrap_or(0.0) < 600.0 && e["ev"] == "PreToolUse" && ["Edit", "Write", "MultiEdit"].contains(&e["tool"].as_str().unwrap_or("")) {
                *per.entry(e["path"].as_str().unwrap_or("")).or_default() += 1; } }
            if let Some((p, n)) = per.into_iter().max_by_key(|x| x.1).filter(|x| x.1 >= 6) {
                let k = format!("loop|{sid}|{p}"); if !self.warned.contains_key(&k) { self.warned.insert(k, Instant::now());
                    notify(&format!("Going in circles? · {proj}"), &format!("Claude has edited {} {n} times in 10 minutes. Worth a look.", p.rsplit('/').next().unwrap_or(p))); } }
            let edits = task.iter().filter(|e| ["Edit", "Write", "MultiEdit"].contains(&e["tool"].as_str().unwrap_or(""))).count();
            if now() - task_start > 1500.0 && edits == 0 {
                let k = format!("idle|{sid}|{}", task_start as u64); if !self.warned.contains_key(&k) { self.warned.insert(k, Instant::now());
                    notify(&format!("Still exploring · {proj}"), &format!("Claude has worked {} min on this task without changing a file.", ((now() - task_start) / 60.0) as u64)); } }
        }
    }
}

// ---------------------------------------------------------------- replay + Claude sessions
fn events_between(t0: f64, t1: f64) -> Vec<Value> {
    let mut files = vec![]; let mut t = t0; while t <= t1 + 86400.0 { let f = hist_file(t); if !files.contains(&f) { files.push(f) } t += 86400.0 * 20.0; }
    if !files.contains(&hist_file(t1)) { files.push(hist_file(t1)) }
    let mut v: Vec<Value> = files.iter().flat_map(|f| fs::read_to_string(f).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect::<Vec<_>>())
        .filter(|e| { let t = e["t"].as_f64().unwrap_or(0.0); t >= t0 && t <= t1 && e["src"] != "agent" }).collect();
    v.sort_by(|a, b| a["t"].as_f64().partial_cmp(&b["t"].as_f64()).unwrap()); v
}
pub fn api_events(url: &str) -> Value {
    let q = |k: &str| url.split(&format!("{k}=")).nth(1).and_then(|s| s.split('&').next()?.parse::<f64>().ok());
    let (t1, t0) = (q("to").unwrap_or(now()), q("from").unwrap_or(now() - 86400.0));
    let sid = url.split("sid=").nth(1).map(|s| s.split('&').next().unwrap_or("").to_string()).filter(|s| !s.is_empty());
    Value::Array(events_between(t0, t1).into_iter().filter(|e| sid.as_ref().is_none_or(|s| e["sid"].as_str() == Some(s.as_str()) || e["src"] == "fs")).take(20000).collect())
}
pub fn api_csessions(days: u32) -> Value {
    let roots = roots_tags(); let evs = events_between(now() - days as f64 * 86400.0, now());
    let mut by: HashMap<String, (f64, f64, u32, u32, HashMap<String, u32>)> = HashMap::new();
    for e in evs.iter().filter(|e| e["src"] == "claude") {
        let t = e["t"].as_f64().unwrap_or(0.0); let x = by.entry(e["sid"].as_str().unwrap_or("").to_string()).or_insert((t, t, 0, 0, HashMap::new()));
        x.1 = x.1.max(t); if e["ev"] == "PreToolUse" { x.2 += 1; if ["Edit", "Write", "MultiEdit"].contains(&e["tool"].as_str().unwrap_or("")) { x.3 += 1 } }
        let p = e["path"].as_str().filter(|p| !p.is_empty()).and_then(|p| project_of(&roots, p)).or_else(|| e["cwd"].as_str().map(|c| project_of(&roots, c).unwrap_or_else(|| c.rsplit('/').next().unwrap_or(c).to_string())));
        if let Some(p) = p { *x.4.entry(p).or_default() += 1; }
    }
    let mut v: Vec<Value> = by.into_iter().filter(|(_, x)| x.2 >= 3).map(|(sid, x)| { let mut ps: Vec<(String, u32)> = x.4.into_iter().collect(); ps.sort_by_key(|p| std::cmp::Reverse(p.1));
        json!({"sid": sid, "start": x.0, "end": x.1, "steps": x.2, "edits": x.3, "projects": ps.into_iter().take(3).map(|p| p.0).collect::<Vec<_>>()}) }).collect();
    v.sort_by(|a, b| b["start"].as_f64().partial_cmp(&a["start"].as_f64()).unwrap()); Value::Array(v)
}
#[allow(dead_code)]
pub fn _keep(e: &Value) { append_history(e) }
