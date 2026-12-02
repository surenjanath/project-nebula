//! Project Nebula: menu bar app (like Kiln) that runs the nebula server on http://127.0.0.1:8765
//! and shows a glowing star icon while any coding agent (or you) is working.
//! - serves ~/.graphify/galaxy on a private localhost port
//! - watches every mapped project folder and logs saves to activity.json (any editor or agent)
//! - scans running coding agents and the folder each is in (agents.json)
//! - menu bar panel (⌥⌘N / Ctrl+Alt+N), daily recap, weekly PDF report, risky-edit warnings
//! Runs on macOS and Windows; platform differences live in platform.rs, first-run setup in setup.rs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod extras;
mod platform;
mod setup;
use platform::{cmd, home, norm, notify, tz_off};
use notify::{EventKind, RecursiveMode, Watcher};
use std::{collections::HashMap, fs, path::{Path, PathBuf}, sync::{Arc, Mutex}, thread, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use tao::{dpi::{LogicalSize, PhysicalPosition}, event::{Event, WindowEvent}, event_loop::{ControlFlow, EventLoopBuilder}, window::WindowBuilder};
#[cfg(target_os = "macos")]
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS, WindowBuilderExtMacOS};
#[cfg(windows)]
use tao::platform::windows::WindowBuilderExtWindows;
use wry::WebViewBuilder;
use global_hotkey::{hotkey::{Code, HotKey, Modifiers}, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::{menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem}, Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

fn port_pref() -> u16 { std::env::var("NEBULA_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8765) }

fn galaxy() -> PathBuf { home().join(".graphify/galaxy") }
fn prefs() -> serde_json::Value { fs::read_to_string(galaxy().join("prefs.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).filter(|v: &serde_json::Value| v.is_object()).unwrap_or(serde_json::json!({})) }
fn set_pref(k: &str, v: serde_json::Value) { let mut p = prefs(); p[k] = v; let _ = fs::write(galaxy().join("prefs.json"), p.to_string()); }
/// (weekday 0 = Sunday, hour, "YYYY-MM-DD") in local time
fn local_now() -> (i64, i64, String) {
    let l = now() + tz_off() as f64; let (y, m, d) = ymd(l);
    (((l / 86400.0).floor() as i64 + 4).rem_euclid(7), ((l / 3600.0).floor() as i64).rem_euclid(24), format!("{y}-{m:02}-{d:02}"))
}
/// Saves the weekly report as a PDF with headless Chrome, then reveals it.
fn weekly_pdf(port: u16, open_after: bool) -> bool {
    let Some(chrome) = platform::chromium() else { return false };
    let dir = home().join("Documents/Project Nebula Reports"); let _ = fs::create_dir_all(&dir);
    let out = dir.join(format!("Week to {}.pdf", local_now().2));
    let ok = cmd(&chrome.to_string_lossy()).args(["--headless=new", "--disable-gpu", "--no-pdf-header-footer", "--virtual-time-budget=8000",
        &format!("--print-to-pdf={}", out.display()), &format!("http://127.0.0.1:{port}/report.html?days=7&print=1")])
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().map(|s| s.success()).unwrap_or(false) && out.exists();
    if ok { notify("Weekly report saved", &format!("Documents › Project Nebula Reports › {}", out.file_name().unwrap().to_string_lossy()));
        if open_after { platform::open(&out.to_string_lossy()); } }
    ok
}
fn now() -> f64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0) }

fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8", "js" | "mjs" => "text/javascript; charset=utf-8", "json" => "application/json",
        "css" => "text/css", "png" => "image/png", "svg" => "image/svg+xml", "jpg" | "jpeg" => "image/jpeg", _ => "application/octet-stream" }
}

fn serve() -> Option<u16> {
    let server = tiny_http::Server::http(("127.0.0.1", port_pref())).or_else(|_| tiny_http::Server::http("127.0.0.1:0")).ok()?;
    let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(0);
    let server = Arc::new(server);
    for _ in 0..8 {
        let s = server.clone();
        thread::spawn(move || for mut req in s.incoming_requests() {
            if req.url().starts_with("/api/setup") {
                let mut body = String::new(); let _ = req.as_reader().read_to_string(&mut body);
                let out = setup::api(req.url(), &body).to_string();
                let _ = req.respond(tiny_http::Response::from_string(out).with_header(tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap())
                    .with_header(tiny_http::Header::from_bytes("Cache-Control", "no-store").unwrap()));
                continue;
            }
            if req.url().starts_with("/api/projects") {
                let mf: serde_json::Value = fs::read_to_string(home().join(".graphify/global-manifest.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
                let mut v: Vec<String> = mf["repos"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default(); v.sort_by_key(|k| k.to_lowercase());
                let _ = req.respond(tiny_http::Response::from_string(serde_json::json!(v).to_string()).with_header(tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap()));
                continue;
            }
            if req.url().starts_with("/api/events") || req.url().starts_with("/api/csessions") {
                let body = if req.url().starts_with("/api/events") { extras::api_events(req.url()) } else {
                    extras::api_csessions(req.url().split("days=").nth(1).and_then(|s| s.split('&').next()?.parse().ok()).unwrap_or(14)) }.to_string();
                let _ = req.respond(tiny_http::Response::from_string(body).with_header(tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap())
                    .with_header(tiny_http::Header::from_bytes("Cache-Control", "no-store").unwrap()));
                continue;
            }
            if req.url().starts_with("/api/stats") {
                let days = req.url().split("days=").nth(1).and_then(|s| s.split('&').next()?.parse::<u32>().ok()).unwrap_or(30).clamp(1, 365);
                let only = req.url().split("project=").nth(1).map(|s| s.split('&').next().unwrap_or("").replace("%20", " ")).filter(|s| !s.is_empty());
                let body = stats(days, only).to_string();
                let _ = req.respond(tiny_http::Response::from_string(body)
                    .with_header(tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap())
                    .with_header(tiny_http::Header::from_bytes("Cache-Control", "no-store").unwrap()));
                continue;
            }
            let url = req.url().split('?').next().unwrap_or("/").trim_start_matches('/').to_string();
            let url = if url.is_empty() { "index.html".into() } else { url.replace("%20", " ") };
            let path = galaxy().join(&url);
            let resp = if url.contains("..") { None } else { fs::read(&path).ok() };
            let _ = match resp {
                Some(body) => req.respond(tiny_http::Response::from_data(body)
                    .with_header(tiny_http::Header::from_bytes("Content-Type", mime(&path)).unwrap())
                    .with_header(tiny_http::Header::from_bytes("Cache-Control", "no-store, max-age=0").unwrap())
                    .with_header(tiny_http::Header::from_bytes("X-Nebula", "live").unwrap())),
                None => req.respond(tiny_http::Response::from_string("not found").with_status_code(404)),
            };
        });
    }
    Some(port)
}

/// (project root with forward slashes, tag) for every project in the global graph.
pub fn manifest_roots() -> Vec<(String, String)> {
    let m: serde_json::Value = fs::read_to_string(home().join(".graphify/global-manifest.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    m["repos"].as_object().map(|o| o.iter().filter_map(|(tag, r)| { let sp = norm(r["source_path"].as_str()?);
        let root = Path::new(&sp).parent()?.parent()?.to_string_lossy().to_string(); Some((norm(&root), tag.clone())) }).collect()).unwrap_or_default()
}
fn project_roots() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = manifest_roots().into_iter().map(|(r, _)| PathBuf::from(r)).collect();
    v.sort(); v.dedup();
    let mut out: Vec<PathBuf> = vec![];
    for r in v { if r.is_dir() && !out.iter().any(|p| r.starts_with(p)) { out.push(r) } }
    out
}

/// yyyy-mm for a unix time (UTC), no date crate needed.
fn ymd(t: f64) -> (i64, u32, u32) {
    let z = (t / 86400.0).floor() as i64 + 719468; let era = z.div_euclid(146097); let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; let y = yoe + era * 400; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153; let d = (doy - (153 * mp + 2) / 5 + 1) as u32; let mo = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if mo <= 2 { y + 1 } else { y }, mo, d)
}
fn hist_file(t: f64) -> PathBuf { let (y, mo, _) = ymd(t); galaxy().join("history").join(format!("{y}-{mo:02}.jsonl")) }
/// Permanent log for Insights (activity.json only keeps the last 80 events).
fn append_history(e: &serde_json::Value) {
    use std::io::Write;
    let f = hist_file(e["t"].as_f64().unwrap_or_else(now));
    let _ = fs::create_dir_all(f.parent().unwrap());
    if let Ok(mut h) = fs::OpenOptions::new().create(true).append(true).open(f) { let _ = writeln!(h, "{e}"); }
}

/// Same file + lock as activity-hook.py, so Claude hook events and file events share one log.
fn append_activity(e: serde_json::Value) {
    append_history(&e);
    let f = galaxy().join("activity.json");
    platform::locked(&galaxy().join("activity.json.lock"), || {
        let mut log: Vec<serde_json::Value> = fs::read_to_string(&f).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        log.push(e); let n = log.len(); if n > 80 { log.drain(0..n - 80); }
        let tmp = galaxy().join("activity.json.tmp3");
        if fs::write(&tmp, serde_json::to_string(&log).unwrap_or_default()).is_ok() { let _ = fs::rename(tmp, &f); }
    });
}

const SKIP: &[&str] = &["/.git/", "/node_modules/", "/build/", "/dist/", "/.gradle/", "/.next/", "/out/", "/Pods/", "/.dart_tool/",
    "/__pycache__/", "/vendor/", "/.venv/", "/venv/", "/target/", "/graphify-out/", "/.idea/", "/.kotlin/", "/coverage/", "/.cache/"];
fn skip(p: &str) -> bool {
    SKIP.iter().any(|s| p.contains(s)) || p.ends_with('~') || p.contains("/.#") || p.contains("/.!") || p.ends_with(".DS_Store")
        || [".swp", ".tmp", ".lock", ".log", ".pyc"].iter().any(|x| p.ends_with(x))
}

fn watch() {
    let last: Mutex<HashMap<String, Instant>> = Mutex::new(HashMap::new());
    let mut w = match notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(ev) = res else { return };
        let kind = match ev.kind { EventKind::Create(_) => "created", EventKind::Modify(_) => "modified", EventKind::Remove(_) => "deleted", _ => return };
        for p in ev.paths {
            let s = norm(&p.to_string_lossy());
            if skip(&s) || p.is_dir() { continue }
            let mut l = last.lock().unwrap();
            if l.get(&s).map(|t| t.elapsed() < Duration::from_millis(1500)).unwrap_or(false) { continue }
            l.insert(s.clone(), Instant::now());
            append_activity(serde_json::json!({"t": (now()*100.0).round()/100.0, "src": "fs", "ev": kind, "path": s}));
        }
    }) { Ok(w) => w, Err(_) => return };
    // pick up projects added later (Setup, Re-scan) without a restart
    let mut watched: Vec<PathBuf> = vec![];
    loop {
        for r in project_roots() { if !watched.contains(&r) && w.watch(&r, RecursiveMode::Recursive).is_ok() { watched.push(r) } }
        thread::sleep(Duration::from_secs(20));
    }
}

const AGENTS: &[(&str, &str)] = &[("Claude Code", "claude"), ("Codex", "codex"), ("Gemini CLI", "gemini"), ("Aider", "aider"),
    ("OpenCode", "opencode"), ("Cursor Agent", "cursor-agent"), ("Goose", "goose"), ("Amp", "amp"), ("Qwen Code", "qwen"), ("Crush", "crush")];

use platform::cwd_of;

fn scan_agents() {
    let mut cache: HashMap<String, String> = HashMap::new();
    let mut last_sample = Instant::now() - Duration::from_secs(120);
    let mut jobs = extras::Jobs::new();
    loop {
        let mut out = vec![]; let mut found = vec![];
        {
            for (pid, args) in platform::processes() {
                let (pid, args) = (pid.as_str(), args.as_str());
                // the program and its first argument (node-based CLIs run as "node /path/to/codex")
                let mut parts = args.split_whitespace();
                let progs: Vec<&str> = [parts.next(), parts.next()].into_iter().flatten().map(|a| a.rsplit('/').next().unwrap_or(a)).collect();
                if let Some(label) = extras::job_label(args) {
                    let cwd = cache.entry(pid.to_string()).or_insert_with(|| cwd_of(pid)).clone();
                    if !cwd.is_empty() && cwd != "/" { found.push((pid.to_string(), label, cwd)); }
                } else if let Some((name, _)) = AGENTS.iter().find(|(_, bin)| progs.iter().any(|p| p == bin)) {
                    let cwd = cache.entry(pid.to_string()).or_insert_with(|| cwd_of(pid)).clone();
                    if !cwd.is_empty() && !cwd.contains("/.claude/") { out.push(serde_json::json!({"agent": name, "pid": pid.parse::<u32>().unwrap_or(0), "cwd": cwd})); }
                }
            }
        }
        if last_sample.elapsed() >= Duration::from_secs(60) {
            last_sample = Instant::now(); let mut seen = std::collections::HashSet::new();
            for a in &out { let k = format!("{}|{}", a["agent"], a["cwd"]); if seen.insert(k) {
                append_history(&serde_json::json!({"t": (now()*100.0).round()/100.0, "src": "agent", "agent": a["agent"], "cwd": a["cwd"]})); } }
        }
        let tmp = galaxy().join("agents.json.tmp");
        let data = fs::metadata(galaxy().join("data.js")).and_then(|m| m.modified()).ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        if fs::write(&tmp, serde_json::json!({"t": now(), "agents": out, "jobs": jobs.update(found), "data": data}).to_string()).is_ok() { let _ = fs::rename(&tmp, galaxy().join("agents.json")); }
        thread::sleep(Duration::from_secs(4));
    }
}


/// 22 pt menu bar star (44 px for Retina). `glow` 0..1 pulses while someone is working.
fn star_icon(hot: bool, glow: f32) -> Icon {
    const N: usize = 44;
    let mut px = vec![0u8; N * N * 4];
    let (base, core) = if hot { ([1.0f32, 0.62, 0.22], [1.0f32, 0.95, 0.8]) } else { ([0.72f32, 0.68, 1.0], [0.95f32, 0.95, 1.0]) };
    let halo = if hot { 0.55 + 0.45 * glow } else { 0.35 };
    for y in 0..N { for x in 0..N {
        let (dx, dy) = ((x as f32 + 0.5 - N as f32 / 2.0) / (N as f32 / 2.0), (y as f32 + 0.5 - N as f32 / 2.0) / (N as f32 / 2.0));
        let r = (dx * dx + dy * dy).sqrt();
        // bold four-point sparkle (astroid), a small second sparkle, and a soft halo
        let sparkle = |cx: f32, cy: f32, s: f32| { let (u, v) = ((dx - cx).abs() / s, (dy - cy).abs() / s); u.sqrt() + v.sqrt() };
        let big = sparkle(-0.08, 0.06, 0.86); let small = sparkle(0.58, -0.58, 0.3);
        let edge = |d: f32| ((1.0 - d) * 9.0).clamp(0.0, 1.0);
        let fill = edge(big).max(edge(small));
        let c = (-(((dx + 0.08).powi(2) + (dy - 0.06).powi(2))) / 0.02).exp();
        let h = (-(r * r) / (0.18 + 0.12 * halo)).exp() * halo * 0.55;
        let a = (fill + h).min(1.0);
        let w = (c * 1.2).min(1.0);
        let i = (y * N + x) * 4;
        for k in 0..3 { px[i + k] = ((base[k] * (1.0 - w) + core[k] * w) * 255.0) as u8; }
        px[i + 3] = (a * 255.0) as u8;
    } }
    Icon::from_rgba(px, N as u32, N as u32).expect("icon")
}

struct Live { agents: Vec<(String, String)>, recent: Vec<String>, hot: bool, finished: Option<(f64, String, u32, String)> }
fn read_live(roots: &[(String, String)]) -> Live {
    let name = |p: &str| roots.iter().filter(|(r, _)| p == r || p.starts_with(&format!("{r}/"))).max_by_key(|(r, _)| r.len()).map(|(_, n)| n.clone());
    let base = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
    let ag: serde_json::Value = fs::read_to_string(galaxy().join("agents.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let agents: Vec<(String, String)> = ag["agents"].as_array().cloned().unwrap_or_default().iter().map(|a| {
        let cwd = a["cwd"].as_str().unwrap_or(""); (a["agent"].as_str().unwrap_or("").to_string(), name(cwd).unwrap_or_else(|| base(cwd)))
    }).collect();
    let log: Vec<serde_json::Value> = fs::read_to_string(galaxy().join("activity.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let t = now(); let mut recent = vec![]; let mut hot = false;
    for e in log.iter().rev() {
        let et = e["t"].as_f64().unwrap_or(0.0); if t - et > 1800.0 || recent.len() >= 6 { break }
        let path = e["path"].as_str().unwrap_or(""); let p = if path.is_empty() { e["cwd"].as_str().unwrap_or("") } else { path };
        let proj = name(p).unwrap_or_default();
        let (who, what) = if e["src"] == "fs" { ("Saved".to_string(), base(path)) } else {
            let tool = e["tool"].as_str().unwrap_or("");
            let w = match e["ev"].as_str().unwrap_or("") { "Stop" => "finished".to_string(), "UserPromptSubmit" => "new task".to_string(),
                _ => if !path.is_empty() { format!("{} {}", tool.to_lowercase(), base(path)) } else if tool.starts_with("mcp__") { "using a tool".into() } else { tool.to_lowercase() } };
            ("Claude".to_string(), w) };
        if t - et < 15.0 && what != "finished" { hot = true }
        let ago = if t - et < 60.0 { format!("{}s", (t - et) as u64) } else { format!("{}m", ((t - et) / 60.0) as u64) };
        recent.push(format!("{who} · {}{what}   {ago}", if proj.is_empty() { String::new() } else { format!("{proj} · ") }));
    }
    let mut finished = None;
    if let Some(i) = log.iter().rposition(|e| e["src"] == "claude" && e["ev"] == "Stop") {
        let st = log[i]["t"].as_f64().unwrap_or(0.0); let sid = log[i]["sid"].clone();
        if t - st < 60.0 {
            let n = log[..i].iter().rev().take_while(|e| !(e["sid"] == sid && (e["ev"] == "Stop" || e["ev"] == "UserPromptSubmit"))).filter(|e| e["sid"] == sid && e["ev"] == "PreToolUse").count() as u32;
            let p = log[i]["cwd"].as_str().unwrap_or(""); finished = Some((st, name(p).unwrap_or_else(|| base(p)), n, sid.as_str().unwrap_or("").to_string())); } }
    Live { agents, recent, hot, finished }
}

fn open_url(port: u16) {
    let page = if galaxy().join("data.js").exists() { "index.html" } else { "setup.html" };
    platform::open(&format!("http://127.0.0.1:{port}/{page}?v={}", now() as u64));
}
fn open_page(port: u16, page: &str) { platform::open(&format!("http://127.0.0.1:{port}/{page}")); }
/// Is a Project Nebula server (not something else) already answering on this port?
fn nebula_running(port: u16) -> bool {
    use std::io::{Read, Write};
    let Ok(mut c) = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(300)) else { return false };
    let _ = c.set_read_timeout(Some(Duration::from_millis(800)));
    if c.write_all(b"HEAD /index.html HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n").is_err() { return false }
    let mut buf = String::new(); let _ = c.read_to_string(&mut buf); buf.to_lowercase().contains("x-nebula: live")
}
pub static PROXY: std::sync::OnceLock<Mutex<tao::event_loop::EventLoopProxy<Ui>>> = std::sync::OnceLock::new();

fn main() {
    let headless = std::env::args().any(|a| a == "serve");
    // Already running (another copy or `serve`)? Just open the nebula.
    if !headless && nebula_running(port_pref()) { open_url(port_pref()); return }
    setup::install_assets();
    let port = serve().expect("cannot open a local port");
    thread::spawn(watch);
    thread::spawn(scan_agents);
    thread::spawn(extras::watch_sites);
    if headless { println!("Project Nebula on http://127.0.0.1:{port}"); loop { thread::sleep(Duration::from_secs(3600)) } }

    let roots: Vec<(String, String)> = manifest_roots();

    #[allow(unused_mut)]
    let mut event_loop = EventLoopBuilder::<Ui>::with_user_event().build();
    #[cfg(target_os = "macos")]
    event_loop.set_activation_policy(ActivationPolicy::Accessory);
    let proxy = event_loop.create_proxy();
    let _ = PROXY.set(Mutex::new(proxy.clone()));

    // Right-click menu (left click opens the panel, like Slane)
    let menu = Menu::new();
    let open = MenuItem::new("Open Project Nebula", true, None);
    let about_i = MenuItem::new("About Project Nebula", true, None);
    let relayout = MenuItem::new("Rebuild Nebula Layout (~15 s)", true, None);
    let rescan = MenuItem::new("Re-scan All Projects (slow)", true, None);
    let folders = MenuItem::new("Choose Project Folders…", true, None);
    let login = CheckMenuItem::new("Start at Login", true, platform::login_enabled(), None);
    let quit = MenuItem::new("Quit Project Nebula", true, None);
    let _ = menu.append_items(&[&open, &about_i, &PredefinedMenuItem::separator(), &relayout, &rescan, &folders, &login, &PredefinedMenuItem::separator(), &quit]);

    // The panel: a small borderless window with the panel page, shown under the tray icon
    let (pw, ph) = (340.0, 600.0);
    let cur_h = std::cell::Cell::new(ph);
    let wb = WindowBuilder::new().with_title("Project Nebula").with_decorations(false).with_resizable(false).with_visible(false)
        .with_always_on_top(true).with_transparent(true).with_inner_size(LogicalSize::new(pw, ph));
    #[cfg(target_os = "macos")]
    let wb = wb.with_titlebar_transparent(true).with_has_shadow(true);
    #[cfg(windows)]
    let wb = wb.with_skip_taskbar(true);
    let panel = wb.build(&event_loop).expect("panel window");
    let ipx = proxy.clone();
    let webview = WebViewBuilder::new().with_url(format!("http://127.0.0.1:{port}/panel.html")).with_transparent(true)
        .with_ipc_handler(move |r| { let _ = ipx.send_event(Ui::Ipc(r.body().to_string())); })
        .build(&panel).expect("panel webview");
    let mut anchor: Option<PhysicalPosition<f64>> = None;  // bottom-centre of the tray icon

    // ⌥⌘N opens the panel from any app
    let hk_mgr = GlobalHotKeyManager::new().ok();
    let hk = HotKey::new(Some(if cfg!(target_os = "macos") { Modifiers::ALT | Modifiers::SUPER } else { Modifiers::CONTROL | Modifiers::ALT }), Code::KeyN);
    let hk_label = if cfg!(target_os = "macos") { "⌥⌘N" } else { "Ctrl+Alt+N" };
    if let Some(m) = &hk_mgr { let _ = m.register(hk); }

    let mut tray = None;
    let busy = Arc::new(Mutex::new(None::<String>));
    let mut last_today = Instant::now() - Duration::from_secs(60);
    let (mut last_read, mut phase, mut hot) = (Instant::now() - Duration::from_secs(10), 0f32, false);
    let started = Instant::now();
    let mut title = String::new();
    let mut shown_at = Instant::now();
    let mut seen_stop = now();
    let mut risky = Risky::new();
    let mut stuck = extras::Stuck::new(); let roots_t = extras::roots_tags();

    // About window: created the first time it is asked for, hidden (not destroyed) when closed
    let mut about: Option<(tao::window::Window, wry::WebView)> = None;
    let about_proxy = proxy.clone();
    let panel_id = panel.id();
    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(if hot { 120 } else { 1000 }));
        let _ = &hk_mgr;
        let toggle = |show: Option<bool>, anchor: &Option<PhysicalPosition<f64>>, shown_at: &mut Instant| {
            let vis = panel.is_visible(); let want = show.unwrap_or(!vis);
            if want {
                let sf = panel.scale_factor(); let w = pw * sf;
                let m = panel.current_monitor().or_else(|| panel.primary_monitor());
                let (mx, my, mw, mh) = m.map(|m| (m.position().x as f64, m.position().y as f64, m.size().width as f64, m.size().height as f64)).unwrap_or((0.0, 0.0, 1600.0, 900.0));
                // macOS: menu bar on top. Windows: taskbar usually at the bottom, so the panel opens upwards.
                let bottom = cfg!(windows) && anchor.map(|a| a.y > my + mh / 2.0).unwrap_or(true);
                let h = cur_h.get() * sf;
                let pos = anchor.unwrap_or_else(|| PhysicalPosition::new(mx + mw - w / 2.0 - 16.0 * sf, if bottom { my + mh - 52.0 * sf } else { my + 30.0 * sf }));
                let x = (pos.x - w / 2.0).clamp(mx + 8.0 * sf, mx + mw - w - 8.0 * sf);
                let y = if bottom { pos.y - h - 12.0 * sf } else { pos.y + 6.0 * sf };
                panel.set_outer_position(PhysicalPosition::new(x, y));
                let _ = webview.evaluate_script("window.nebulaShow&&nebulaShow()");
                panel.set_visible(true); panel.set_focus(); *shown_at = Instant::now();
            } else if vis { panel.set_visible(false); let _ = webview.evaluate_script("window.nebulaHide&&nebulaHide()"); }
        };
        match &event {
            Event::NewEvents(tao::event::StartCause::Init) => {
                tray = TrayIconBuilder::new().with_menu(Box::new(menu.clone())).with_menu_on_left_click(false).with_tooltip(format!("Project Nebula  ·  {hk_label}"))
                    .with_icon(star_icon(false, 0.0)).build().ok();
                if started.elapsed() < Duration::from_secs(5) && (!platform::started_at_login() || !galaxy().join("data.js").exists()) { open_url(port); }
            }
            Event::UserEvent(Ui::About) => {
                if about.is_none() {
                    let w = WindowBuilder::new().with_title("About Project Nebula").with_inner_size(LogicalSize::new(400.0, 640.0)).with_resizable(false)
                        .with_minimizable(false).with_maximizable(false).with_visible(false).build(target).expect("about window");
                    let ap = about_proxy.clone();
                    let v = WebViewBuilder::new().with_url(format!("http://127.0.0.1:{port}/about.html"))
                        .with_ipc_handler(move |r| { let _ = ap.send_event(Ui::Ipc(r.body().to_string())); }).build(&w).expect("about webview");
                    if let Some(m) = w.current_monitor().or_else(|| w.primary_monitor()) {
                        let (sz, ws) = (m.size(), w.outer_size());
                        w.set_outer_position(PhysicalPosition::new(m.position().x as f64 + (sz.width as f64 - ws.width as f64) / 2.0, m.position().y as f64 + (sz.height as f64 - ws.height as f64) / 3.0));
                    }
                    about = Some((w, v));
                } else if let Some((_, v)) = &about { let _ = v.evaluate_script("window.aboutShow&&aboutShow()"); }
                if let Some((w, _)) = &about { w.set_visible(true); w.set_focus(); }
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } if about.as_ref().is_some_and(|(w, _)| w.id() == *window_id) => {
                if let Some((w, _)) = &about { w.set_visible(false); }
            }
            Event::WindowEvent { window_id, event: WindowEvent::Focused(false), .. } if *window_id == panel_id => {
                if shown_at.elapsed() > Duration::from_millis(300) { toggle(Some(false), &anchor, &mut shown_at) }
            }
            Event::UserEvent(Ui::Ipc(m)) => match m.as_str() {
                "open" => { toggle(Some(false), &anchor, &mut shown_at); open_url(port) }
                "insights" => { toggle(Some(false), &anchor, &mut shown_at); open_page(port, &format!("index.html?v={}#insights", now() as u64)); }
                "hide" => toggle(Some(false), &anchor, &mut shown_at),
                "about" => { toggle(Some(false), &anchor, &mut shown_at); let _ = proxy.send_event(Ui::About); }
                "about-close" => { if let Some((w, _)) = &about { w.set_visible(false); } }
                m if m.starts_with("url:https://") => platform::open(&m[4..]),
                "quit" => *flow = ControlFlow::Exit,
                "report" => { toggle(Some(false), &anchor, &mut shown_at); thread::spawn(move || { if !weekly_pdf(port, true) { notify("Weekly report", "Could not make the PDF: is Google Chrome installed?") } }); }
                "recap" => { toggle(Some(false), &anchor, &mut shown_at); open_page(port, "report.html?days=1"); }
                "setup" => { toggle(Some(false), &anchor, &mut shown_at); open_page(port, "setup.html"); }
                m if m.starts_with("done:") => extras::toggle_done(&m[5..]),
                "task" | "sites" => { toggle(Some(false), &anchor, &mut shown_at); open_page(port, &format!("index.html?v={}#{m}", now() as u64)); }
                m if m.starts_with("pin:") => { let v = &m[4..]; set_pref("pin", if v.is_empty() { serde_json::Value::Null } else { v.into() }); last_today = Instant::now() - Duration::from_secs(60); }
                m if m.starts_with("h:") => { if let Ok(h) = m[2..].parse::<f64>() { let h = h.clamp(200.0, 1080.0); cur_h.set(h); panel.set_inner_size(LogicalSize::new(pw, h)); } }
                "relayout" | "rescan" => { let _ = proxy.send_event(Ui::Rebuild(m == "rescan")); }
                _ => {}
            },
            Event::UserEvent(Ui::Pick(tx)) => { let _ = tx.send(setup::pick_folder()); }
            Event::UserEvent(Ui::Rebuild(full)) if setup::own_folders() => { setup::start_build(*full); }
            Event::UserEvent(Ui::Rebuild(full)) => {
                let full = *full; let b = busy.clone();
                *b.lock().unwrap() = Some(if full { "Re-scanning every project…".into() } else { "Rebuilding the layout…".into() });
                thread::spawn(move || {
                    let cmd = if full { "~/.graphify/refresh-all.sh" } else { "uv run --quiet --with igraph --with numpy python ~/.graphify/make-galaxy.py" };
                    let ok = platform::shell(cmd).stdin(std::process::Stdio::null()).output().map(|o| o.status.success()).unwrap_or(false);
                    *b.lock().unwrap() = if ok { None } else { Some("Rebuild failed: run it in Terminal to see why".into()) };
                    let _ = fs::write(galaxy().join("busy.txt"), b.lock().unwrap().clone().unwrap_or_default());
                });
                let _ = fs::write(galaxy().join("busy.txt"), busy.lock().unwrap().clone().unwrap_or_default());
            }
            _ => {}
        }
        while let Ok(e) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } = e {
                anchor = Some(PhysicalPosition::new(rect.position.x + rect.size.width as f64 / 2.0, rect.position.y + rect.size.height as f64));
                toggle(None, &anchor, &mut shown_at);
            }
        }
        while let Ok(e) = GlobalHotKeyEvent::receiver().try_recv() {
            if e.id == hk.id() && e.state == HotKeyState::Pressed { toggle(None, &anchor, &mut shown_at) }
        }
        while let Ok(e) = MenuEvent::receiver().try_recv() {
            if e.id == open.id() { open_url(port) }
            else if e.id == about_i.id() { let _ = proxy.send_event(Ui::About); }
            else if e.id == quit.id() { *flow = ControlFlow::Exit }
            else if e.id == login.id() { platform::set_login(login.is_checked()) }
            else if e.id == folders.id() { open_page(port, "setup.html") }
            else if e.id == relayout.id() || e.id == rescan.id() { let _ = proxy.send_event(Ui::Rebuild(e.id == rescan.id())); }
        }
        if last_today.elapsed() >= Duration::from_secs(20) {
            last_today = Instant::now();
            let pin = prefs()["pin"].as_str().map(String::from);
            let s = stats(1, pin.clone()); let d = s["days"].as_array().and_then(|a| a.last().cloned()).unwrap_or_default();
            let n = |k: &str| d[k].as_u64().unwrap_or(0);
            let t = format!(" {}", n("you") + n("claude") + n("other"));
            if t != title { title = t.clone(); if let Some(tr) = &tray { if cfg!(target_os = "macos") { tr.set_title(Some(t)); } } }
            // Daily recap at 21:00 and the weekly PDF on Monday from 09:00 (once each)
            extras::commitments_check();
            let (wd, hr, date) = local_now(); let p = prefs();
            if hr >= 21 && p["recap_done"].as_str() != Some(date.as_str()) {
                set_pref("recap_done", date.clone().into());
                let all = stats(1, None); let d = all["days"].as_array().and_then(|a| a.last().cloned()).unwrap_or_default(); let n = |k: &str| d[k].as_u64().unwrap_or(0);
                let saves = n("you") + n("claude") + n("other"); let pj = all["projects"].as_array().cloned().unwrap_or_default();
                if saves + n("actions") > 0 { notify("Today's recap", &format!("{saves} saves · {} Claude actions across {} project{}. Most work: {}. Open the panel › Today's recap.",
                    n("actions"), pj.len(), if pj.len() == 1 { "" } else { "s" }, pj.first().and_then(|x| x["name"].as_str()).unwrap_or("–"))); }
            }
            if wd == 1 && hr >= 9 && p["weekly_done"].as_str() != Some(date.as_str()) {
                set_pref("weekly_done", date.into()); thread::spawn(move || { weekly_pdf(port, false); });
            }
        }
        if last_read.elapsed() >= Duration::from_millis(1500) {
            last_read = Instant::now();
            let l = read_live(&roots);
            risky.check();
            let was = hot; hot = l.hot;
            if let Some(t) = &tray { let _ = t.set_tooltip(Some(format!("Project Nebula — {} ·{} saves today  ·  {hk_label}", if hot { "working" } else { "idle" }, title))); if was != hot && !hot { let _ = t.set_icon(Some(star_icon(false, 0.0))); } }
            // One quiet heads-up: Claude finished a long piece of work
            stuck.check(&roots_t);
            if let Some((t, proj, n, sid)) = l.finished.clone() { if t > seen_stop { seen_stop = t;
                { let (sid, proj) = (sid.clone(), proj.clone()); thread::spawn(move || extras::task_summary(&sid, &proj, n)); }
                if n >= 15 && !panel.is_visible() { notify(&format!("Claude Code · {proj}"), &format!("Finished after {n} steps")); } } }
        }
        if hot { phase += 0.35; if let Some(t) = &tray { let _ = t.set_icon(Some(star_icon(true, 0.5 + 0.5 * phase.sin()))); } }
    });
}

#[derive(Debug, Clone)]
pub enum Ui { Ipc(String), Rebuild(bool), Pick(std::sync::mpsc::Sender<String>), About }

/// Warns (once per file per 2 h) when Claude or another agent edits a file holding some of the most connected code.
struct Risky { hot: serde_json::Value, loaded: Option<SystemTime>, last_t: f64, warned: HashMap<String, Instant> }
impl Risky {
    fn new() -> Self { Risky { hot: serde_json::Value::Null, loaded: None, last_t: now(), warned: HashMap::new() } }
    fn check(&mut self) {
        let f = galaxy().join("hotspots.json");
        let m = fs::metadata(&f).and_then(|m| m.modified()).ok();
        if m != self.loaded { self.loaded = m; self.hot = fs::read_to_string(&f).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default(); }
        if !self.hot.is_object() { return }
        let log: Vec<serde_json::Value> = fs::read_to_string(galaxy().join("activity.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let ag: serde_json::Value = fs::read_to_string(galaxy().join("agents.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let agents: Vec<(String, String)> = ag["agents"].as_array().cloned().unwrap_or_default().iter().map(|a| (a["agent"].as_str().unwrap_or("").to_string(), a["cwd"].as_str().unwrap_or("").to_string())).collect();
        let mut top = self.last_t;
        for e in &log {
            let t = e["t"].as_f64().unwrap_or(0.0); if t <= self.last_t { continue } top = top.max(t);
            let path = e["path"].as_str().unwrap_or(""); let h = &self.hot[path]; if !h.is_object() { continue }
            let who = if e["src"] == "claude" { if e["ev"] == "PreToolUse" && ["Edit", "Write", "MultiEdit"].contains(&e["tool"].as_str().unwrap_or("")) { Some("Claude Code".to_string()) } else { None } }
                else { agents.iter().find(|(a, c)| a != "Claude Code" && !c.is_empty() && path.starts_with(c.as_str())).map(|(a, _)| a.clone()) };
            let Some(who) = who else { continue };
            if self.warned.get(path).is_some_and(|w| w.elapsed() < Duration::from_secs(7200)) { continue }
            self.warned.insert(path.to_string(), Instant::now());
            let file = path.rsplit('/').next().unwrap_or(path); let nm = h["name"].as_str().unwrap_or("");
            let what = if nm.is_empty() || nm == file { "it".to_string() } else { nm.to_string() };
            notify(&format!("Risky edit · {}", h["repo"].as_str().unwrap_or("")), &format!("{who} is changing {file}: {what} has {} links, among the most connected code here. Worth testing after.", h["deg"]));
        }
        self.last_t = top;
    }
}

/// Aggregates the history log for the Insights panel: who saved what, where, when, and agent time.
fn stats(days: u32, only: Option<String>) -> serde_json::Value {
    use serde_json::json;
    let roots: Vec<(String, String)> = { let mut v = manifest_roots(); v.sort_by_key(|(r, _)| std::cmp::Reverse(r.len())); v };
    let proj = |p: &str| roots.iter().find(|(r, _)| p == r || p.starts_with(&format!("{r}/"))).map(|(_, n)| n.clone());
    let t_end = now(); let t0 = t_end - days as f64 * 86400.0; let tp = t0 - days as f64 * 86400.0;  // tp: start of the previous period (for deltas)
    // read the months that overlap the window
    let mut evs: Vec<serde_json::Value> = vec![];
    let mut t = tp; let mut files = vec![];
    while t <= t_end + 86400.0 { let f = hist_file(t); if !files.contains(&f) { files.push(f) } t += 86400.0 * 20.0; }
    if !files.contains(&hist_file(t_end)) { files.push(hist_file(t_end)) }
    for f in files { if let Ok(s) = fs::read_to_string(f) { for l in s.lines() {
        if let Ok(e) = serde_json::from_str::<serde_json::Value>(l) { if e["t"].as_f64().unwrap_or(0.0) >= tp { evs.push(e) } } } } }
    evs.sort_by(|a, b| a["t"].as_f64().partial_cmp(&b["t"].as_f64()).unwrap());
    let tz = tz_off();
    let day_of = |t: f64| { let (y, mo, d) = ymd(t + tz as f64); format!("{y}-{mo:02}-{d:02}") };
    let mut day: HashMap<String, [u32; 4]> = HashMap::new();          // you, claude, other agents, claude actions
    let mut pj: HashMap<String, (u32, u32, u32, u32, u32, f64)> = HashMap::new();  // you, claude, other, actions, agent minutes, last
    let mut fl: HashMap<String, (String, u32, f64)> = HashMap::new();
    let mut minutes = [[0u32; 4]; 60];   // last hour, per minute: you, claude, other, claude actions
    let mut bump = |t: f64, k: usize| { let a = t_end - t; if (0.0..3600.0).contains(&a) { minutes[59 - (a / 60.0) as usize][k] += 1; } };
    let mut agent_min: HashMap<String, u32> = HashMap::new();
    let mut hours = [0u32; 24];
    let mut prev = [0u32; 5];             // previous period: you, claude, other, actions, agent minutes
    let mut week = [[0u32; 24]; 7];       // weekday (0 = Sunday) x hour
    let mut exts: HashMap<String, u32> = HashMap::new();
    let mut work_t: Vec<f64> = vec![];
    let mut tools: HashMap<&'static str, u32> = HashMap::new();       // Claude actions by kind
    let mut jobs: HashMap<String, (u32, f64)> = HashMap::new();       // job label -> (runs, seconds)    // times of saves + Claude actions, for work sessions
    let mut recent_claude: Vec<(f64, String, Option<String>)> = vec![];  // (t, path, project)
    let mut present: HashMap<String, (f64, String)> = HashMap::new();   // project -> (t, agent) last agent sample
    for e in &evs {
        let t = e["t"].as_f64().unwrap_or(0.0); let src = e["src"].as_str().unwrap_or("");
        let path = e["path"].as_str().unwrap_or(""); let cwd = e["cwd"].as_str().unwrap_or("");
        let p = proj(if path.is_empty() { cwd } else { path });
        if only.is_some() && p != only { continue }
        match src {
            "agent" if t < t0 => { if p.is_some() || only.is_none() { prev[4] += 1 } if let Some(p) = &p { present.insert(p.clone(), (t, e["agent"].as_str().unwrap_or("").to_string())); } }
            "agent" => { let a = e["agent"].as_str().unwrap_or("").to_string(); *agent_min.entry(a.clone()).or_default() += 1;
                if let Some(p) = &p { present.insert(p.clone(), (t, a)); let x = pj.entry(p.clone()).or_default(); x.4 += 1; } }
            "claude" => { recent_claude.push((t, path.to_string(), p.clone())); recent_claude.retain(|(rt, _, _)| t - rt < 120.0);
                if e["ev"] == "PreToolUse" && t < t0 { prev[3] += 1; continue }
                if e["ev"] == "PreToolUse" { let tl = e["tool"].as_str().unwrap_or("");
                    *tools.entry(match tl { "Read" | "Grep" | "Glob" | "LS" => "Reading code", "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => "Writing code",
                        "Bash" => "Running commands", "WebFetch" | "WebSearch" => "Web research", "Agent" | "Task" => "Helpers", _ if tl.starts_with("mcp__") => "Apps & browser", _ => "Planning & other" }).or_default() += 1;
                    work_t.push(t); day.entry(day_of(t)).or_default()[3] += 1; bump(t, 3);
                    if let Some(p) = &p { let x = pj.entry(p.clone()).or_default(); x.3 += 1; x.5 = x.5.max(t); } } }
            "job" => { let l = e["what"].as_str().unwrap_or("").split_whitespace().take(2).collect::<Vec<_>>().join(" ");
                let x = jobs.entry(l).or_default(); x.0 += 1; x.1 += e["dur"].as_f64().unwrap_or(0.0); }
            "fs" => {
                let Some(pn) = p.clone() else { continue };
                let who = if recent_claude.iter().any(|(rt, rp, _)| rp == path && t - rt < 15.0) { 1 }
                    else if recent_claude.iter().any(|(rt, rp, _)| rp.is_empty() && t - rt < 8.0 && t >= *rt) { 1 }  // Claude shell command just ran
                    else if let Some((pt, a)) = present.get(&pn).filter(|(pt, _)| t - pt < 120.0) { let _ = pt; if a == "Claude Code" {
                        if recent_claude.iter().any(|(rt, _, rpj)| rpj.as_deref() == Some(&pn) && t - rt < 60.0) { 1 } else { 0 } } else { 2 } }
                    else { 0 };
                if t < t0 { prev[who] += 1; continue }
                work_t.push(t);
                let ext = Path::new(path).extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_else(|| "other".into());
                if ext.len() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()) && ext.chars().any(|c| c.is_ascii_alphabetic()) && ext != "other" && ext != "tmp" { *exts.entry(ext).or_default() += 1; }
                day.entry(day_of(t)).or_default()[who] += 1;
                let x = pj.entry(pn.clone()).or_default(); match who { 0 => x.0 += 1, 1 => x.1 += 1, _ => x.2 += 1 } x.5 = x.5.max(t);
                let f = fl.entry(path.to_string()).or_insert((pn, 0, 0.0)); f.1 += 1; f.2 = f.2.max(t); bump(t, who);
                let h = (((t + tz as f64) / 3600.0).floor() as i64).rem_euclid(24) as usize; hours[h] += 1;
                let wd = ((((t + tz as f64) / 86400.0).floor() as i64) + 4).rem_euclid(7) as usize; week[wd][h] += 1;
            }
            _ => {}
        }
    }
    let mut dlist = vec![]; let mut tt = t0;
    while tt <= t_end + 1.0 { let k = day_of(tt); if !dlist.iter().any(|d: &serde_json::Value| d["d"] == k) {
        let v = day.get(&k).copied().unwrap_or_default(); dlist.push(json!({"d": k, "you": v[0], "claude": v[1], "other": v[2], "actions": v[3]})); } tt += 86400.0; }
    let mut plist: Vec<_> = pj.into_iter().map(|(k, v)| json!({"name": k, "you": v.0, "claude": v.1, "other": v.2, "actions": v.3, "agentMin": v.4, "last": v.5})).collect();
    plist.sort_by_key(|p| std::cmp::Reverse(p["you"].as_u64().unwrap_or(0) + p["claude"].as_u64().unwrap_or(0) + p["other"].as_u64().unwrap_or(0) + p["actions"].as_u64().unwrap_or(0) / 4));
    let touched: serde_json::Map<String, serde_json::Value> = fl.iter().map(|(k, (_, n, l))| (k.clone(), json!([l, n]))).collect();
    let mut flist: Vec<_> = fl.into_iter().map(|(k, (p, n, l))| json!({"path": k, "project": p, "n": n, "last": l})).collect();
    flist.sort_by_key(|f| std::cmp::Reverse(f["n"].as_u64().unwrap_or(0))); flist.truncate(15);
    let mut alist: Vec<_> = agent_min.into_iter().map(|(a, m)| json!({"agent": a, "minutes": m})).collect();
    alist.sort_by_key(|a| std::cmp::Reverse(a["minutes"].as_u64().unwrap_or(0)));
    // work sessions: runs of activity with gaps under 25 minutes
    work_t.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut sess: Vec<(f64, f64, u32)> = vec![];
    for &w in &work_t { match sess.last_mut() { Some(s) if w - s.1 < 1500.0 => { s.1 = w; s.2 += 1 } _ => sess.push((w, w, 1)) } }
    let slist: Vec<_> = sess.iter().filter(|s| s.2 >= 3).map(|s| json!({"start": s.0, "end": s.1, "n": s.2})).collect();
    let mut elist: Vec<_> = exts.into_iter().map(|(k, n)| json!({"ext": k, "n": n})).collect();
    elist.sort_by_key(|e| std::cmp::Reverse(e["n"].as_u64().unwrap_or(0))); elist.truncate(10);
    let mut tlist: Vec<serde_json::Value> = tools.into_iter().map(|(k, n)| json!({"k": k, "n": n})).collect(); tlist.sort_by_key(|x| std::cmp::Reverse(x["n"].as_u64().unwrap_or(0)));
    let mut jlist: Vec<serde_json::Value> = jobs.into_iter().map(|(k, (n, s))| json!({"label": k, "n": n, "secs": s})).collect(); jlist.sort_by(|a, b| b["secs"].as_f64().partial_cmp(&a["secs"].as_f64()).unwrap());
    let since = evs.iter().find(|e| e["t"].as_f64().unwrap_or(0.0) >= t0).and_then(|e| e["t"].as_f64());
    json!({"days": dlist, "projects": plist, "files": flist, "agents": alist, "hours": hours, "since": since, "today": day_of(t_end), "minutes": minutes.iter().map(|r| r.to_vec()).collect::<Vec<_>>(), "touched": touched, "now": t_end,
        "prev": {"you": prev[0], "claude": prev[1], "other": prev[2], "actions": prev[3], "agentMin": prev[4]},
        "week": week.iter().map(|r| r.to_vec()).collect::<Vec<_>>(), "sessions": slist, "exts": elist,
        "tools": tlist, "jobs": jlist})
}
