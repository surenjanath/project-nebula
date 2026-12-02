//! First run on a new machine: ship the page inside the app, let people pick their project folders,
//! build their graph with Graphify, and (optionally) add the Claude Code hook.
//! Someone who already has ~/.graphify set up by hand (no "folders" in prefs) keeps their own scripts.
#[allow(unused_imports)]
use super::{galaxy, now, prefs, set_pref, platform::{cmd, home, norm, shell}};
use include_dir::{include_dir, Dir};
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}, sync::Mutex, thread, time::Duration};

static WEB: Dir = include_dir!("$CARGO_MANIFEST_DIR/web");
const MAKE_GALAXY: &str = include_str!("../scripts/make-galaxy.py");

fn fnv(h: &mut u64, b: &[u8]) { for x in b { *h ^= *x as u64; *h = h.wrapping_mul(0x100000001b3); } }
fn walk<'a>(d: &'a Dir<'a>, out: &mut Vec<&'a include_dir::File<'a>>) { for f in d.files() { out.push(f) } for s in d.dirs() { walk(s, out) } }

/// Writes the built-in page files into ~/.graphify/galaxy when this build's copy is new.
/// Your data files (data.js, history, prefs…) are never touched.
pub fn install_assets() {
    let mut files = vec![]; walk(&WEB, &mut files);
    let mut h = 0xcbf29ce484222325u64; for f in &files { fnv(&mut h, f.path().to_string_lossy().as_bytes()); fnv(&mut h, f.contents()); } fnv(&mut h, MAKE_GALAXY.as_bytes());
    let stamp = format!("{}-{h:x}", env!("CARGO_PKG_VERSION"));
    let mark = galaxy().join(".assets");
    if fs::read_to_string(&mark).ok().as_deref() == Some(stamp.as_str()) { return }
    for f in files { let p = galaxy().join(f.path()); if let Some(d) = p.parent() { let _ = fs::create_dir_all(d); } let _ = fs::write(p, f.contents()); }
    let _ = fs::write(home().join(".graphify/make-galaxy.py"), MAKE_GALAXY);
    let _ = fs::create_dir_all(galaxy().join("history"));
    let _ = fs::write(mark, stamp);
}

/// True when the folders were chosen in Setup (the app builds the graph itself).
pub fn own_folders() -> bool { prefs()["folders"].as_array().is_some_and(|a| !a.is_empty()) || cfg!(windows) }

const MARKERS: &[&str] = &[".git", "package.json", "Cargo.toml", "pyproject.toml", "requirements.txt", "setup.py", "go.mod", "build.gradle", "build.gradle.kts",
    "settings.gradle", "settings.gradle.kts", "pubspec.yaml", "Package.swift", "composer.json", "Gemfile", "pom.xml", "CMakeLists.txt", "deno.json", "Makefile", "index.html"];
fn is_project(d: &Path) -> bool {
    MARKERS.iter().any(|m| d.join(m).exists()) || fs::read_dir(d).map(|r| r.flatten().any(|e| { let n = e.file_name().to_string_lossy().to_lowercase(); n.ends_with(".sln") || n.ends_with(".csproj") || n.ends_with(".xcodeproj") })).unwrap_or(false)
}
fn skip_dir(n: &str) -> bool { n.starts_with('.') || ["node_modules", "build", "dist", "target", "venv", "Pods", "vendor", "__pycache__", "graphify-out"].contains(&n) }
/// The projects inside the chosen folders: a folder that is a project, or projects up to two levels below it.
pub fn discover(folders: &[String]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    fn add(out: &mut Vec<(String, String)>, d: &Path) {
        let p = norm(&d.to_string_lossy()); if out.iter().any(|(x, _)| *x == p) { return }
        let mut tag = d.file_name().map(|n| n.to_string_lossy().replace(' ', "-")).unwrap_or_else(|| "project".into());
        if out.iter().any(|(_, t)| *t == tag) { tag = format!("{}-{tag}", d.parent().and_then(|x| x.file_name()).map(|n| n.to_string_lossy().replace(' ', "-")).unwrap_or_default()); }
        out.push((p, tag));
    }
    fn scan(out: &mut Vec<(String, String)>, d: &Path, depth: u32) {
        if is_project(d) { add(out, d); return }
        if depth == 0 { return }
        let Ok(rd) = fs::read_dir(d) else { return };
        let mut kids: Vec<PathBuf> = rd.flatten().filter(|e| e.path().is_dir() && !skip_dir(&e.file_name().to_string_lossy())).map(|e| e.path()).collect(); kids.sort();
        for k in kids { scan(out, &k, depth - 1) }
    }
    for f in folders { scan(&mut out, Path::new(f), 2) }
    out
}

fn has_tool(name: &str) -> bool {
    if home().join(".local/bin").join(if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }).exists() { return true }
    #[cfg(windows)] { cmd("where").arg(name).output().map(|o| o.status.success()).unwrap_or(false) }
    #[cfg(not(windows))] { shell(&format!("command -v {name}")).output().map(|o| o.status.success()).unwrap_or(false) }
}
fn claude_settings() -> PathBuf { home().join(".claude/settings.json") }
fn hook_cmd() -> String {
    let py = if cfg!(windows) { "python" } else { "python3" };
    format!("{py} \"{}\"", norm(&galaxy().join("activity-hook.py").to_string_lossy()))
}
fn hook_installed() -> bool { fs::read_to_string(claude_settings()).map(|s| s.contains("activity-hook.py")).unwrap_or(false) }
/// Adds the activity hook to ~/.claude/settings.json (keeps everything already there).
fn install_hook() -> Result<(), String> {
    if hook_installed() { return Ok(()) }
    let f = claude_settings(); let _ = fs::create_dir_all(f.parent().unwrap());
    let mut v: Value = match fs::read_to_string(&f) { Ok(s) => serde_json::from_str(&s).map_err(|_| "~/.claude/settings.json is not valid JSON, so it was left alone.".to_string())?, Err(_) => json!({}) };
    if !v.is_object() { return Err("~/.claude/settings.json has an unexpected shape, so it was left alone.".into()) }
    let _ = fs::copy(&f, f.with_extension("json.nebula-backup"));
    if !v["hooks"].is_object() { v["hooks"] = json!({}); }
    for ev in ["PreToolUse", "Stop", "UserPromptSubmit"] {
        let mut entry = json!({"hooks": [{"type": "command", "command": hook_cmd(), "async": true, "timeout": 5}]});
        if ev == "PreToolUse" { entry["matcher"] = "*".into(); }
        if !v["hooks"][ev].is_array() { v["hooks"][ev] = json!([]); }
        v["hooks"][ev].as_array_mut().unwrap().push(entry);
    }
    fs::write(&f, serde_json::to_string_pretty(&v).unwrap()).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- build
static BUILD: Mutex<Option<Value>> = Mutex::new(None);
fn status(f: impl FnOnce(&mut Value)) { let mut g = BUILD.lock().unwrap(); let v = g.get_or_insert_with(|| json!({"running": false, "log": []})); f(v); }
fn log(line: String) { status(|v| { let a = v["log"].as_array_mut().unwrap(); a.push(line.into()); let n = a.len(); if n > 200 { a.drain(0..n - 200); } }); }
/// Graphs every project in the chosen folders, merges them, and lays out the nebula.
pub fn start_build(_full: bool) {
    if BUILD.lock().unwrap().as_ref().is_some_and(|v| v["running"] == true) { return }
    let folders: Vec<String> = prefs()["folders"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let projects = discover(&folders);
    status(|v| { *v = json!({"running": true, "done": 0, "total": projects.len(), "step": "Starting", "log": [], "ok": Value::Null, "t": now()}); });
    let _ = fs::write(galaxy().join("busy.txt"), "Building your nebula…");
    thread::spawn(move || {
        let mut added = 0;
        for (i, (dir, tag)) in projects.iter().enumerate() {
            status(|v| { v["step"] = format!("Mapping {tag}").into(); v["done"] = i.into(); });
            let ok = shell("graphify update .").current_dir(dir).output().map(|o| o.status.success()).unwrap_or(false);
            let g = Path::new(dir).join("graphify-out/graph.json");
            if ok && g.exists() {
                let r = shell(&format!("graphify global add \"{}\" --as \"{tag}\"", norm(&g.to_string_lossy()))).output();
                if r.map(|o| o.status.success()).unwrap_or(false) { added += 1; log(format!("✓ {tag}")); } else { log(format!("✗ {tag}: could not add to the global graph")); }
            } else { log(format!("– {tag}: no code Graphify could read")); }
        }
        status(|v| { v["done"] = projects.len().into(); v["step"] = "Laying out the nebula".into(); });
        let script = norm(&home().join(".graphify/make-galaxy.py").to_string_lossy());
        let o = shell(&format!("uv run --quiet --with igraph --with numpy python \"{script}\"")).output();
        let ok = added > 0 && o.as_ref().map(|o| o.status.success()).unwrap_or(false) && galaxy().join("data.js").exists();
        if let Ok(o) = &o { if !o.status.success() { for l in String::from_utf8_lossy(&o.stderr).lines().rev().take(6).collect::<Vec<_>>().into_iter().rev() { log(l.to_string()) } } }
        status(|v| { v["running"] = false.into(); v["ok"] = ok.into(); v["step"] = (if ok { "Done" } else if added == 0 { "No projects could be mapped" } else { "Layout failed" }).into(); });
        let _ = fs::write(galaxy().join("busy.txt"), "");
    });
}

/// Native folder picker; runs on the UI thread (asked through the event loop).
pub fn pick_folder() -> String {
    rfd::FileDialog::new().set_title("Choose a folder with your projects").set_directory(home()).pick_folder().map(|p| norm(&p.to_string_lossy())).unwrap_or_default()
}

/// /api/setup endpoints for setup.html.
pub fn api(url: &str, body: &str) -> Value {
    let path = url.split('?').next().unwrap_or("");
    let folders = || -> Vec<String> { prefs()["folders"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
    match path {
        "/api/setup/pick" => {
            let (tx, rx) = std::sync::mpsc::channel();
            let sent = super::PROXY.get().map(|p| p.lock().unwrap().send_event(super::Ui::Pick(tx)).is_ok()).unwrap_or(false);
            let picked = if sent { rx.recv_timeout(Duration::from_secs(600)).unwrap_or_default() } else { String::new() };
            if !picked.is_empty() { let mut f = folders(); if !f.contains(&picked) { f.push(picked.clone()); } set_pref("folders", json!(f)); }
            json!({"picked": picked, "folders": folders(), "projects": discover(&folders())})
        }
        "/api/setup/folders" => {   // {"folders": [...]} replaces the list (typed paths or removals)
            let v: Value = serde_json::from_str(body).unwrap_or_default();
            let f: Vec<String> = v["folders"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(|s| { let s = s.trim(); let s = if let Some(r) = s.strip_prefix('~') { format!("{}{r}", norm(&home().to_string_lossy())) } else { s.to_string() }; norm(&s).trim_end_matches('/').to_string() }).filter(|s| !s.is_empty() && Path::new(s).is_dir()).collect()).unwrap_or_default();
            set_pref("folders", json!(f));
            json!({"folders": folders(), "projects": discover(&folders())})
        }
        "/api/setup/build" => { start_build(true); json!({"started": true}) }
        "/api/setup/hook" => match install_hook() { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) },
        "/api/setup/show-about" => { let ok = super::PROXY.get().map(|p| p.lock().unwrap().send_event(super::Ui::About).is_ok()).unwrap_or(false); json!({"ok": ok}) }
        "/api/setup/about" => {
            let n = super::manifest_roots().len();
            let stars = fs::read(galaxy().join("data.js")).ok().map(|b| b.len()).unwrap_or(0);
            json!({"version": env!("CARGO_PKG_VERSION"), "os": std::env::consts::OS, "arch": std::env::consts::ARCH, "projects": n, "hasNebula": stars > 0,
                "data": super::galaxy().to_string_lossy(), "since": prefs()["first_run"].clone()})
        }
        "/api/setup/status" => BUILD.lock().unwrap().clone().unwrap_or(json!({"running": false})),
        _ => {
            let f = folders();
            json!({"os": std::env::consts::OS, "version": env!("CARGO_PKG_VERSION"), "hasNebula": galaxy().join("data.js").exists(),
                "folders": f, "projects": discover(&f), "uv": has_tool("uv"), "graphify": has_tool("graphify"), "git": has_tool("git"),
                "claude": home().join(".claude").is_dir(), "hook": hook_installed(), "manual": !own_folders() && galaxy().join("data.js").exists(),
                "build": BUILD.lock().unwrap().clone()})
        }
    }
}
