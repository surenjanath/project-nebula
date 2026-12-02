//! Everything that differs between macOS and Windows lives here: home folder, running commands without
//! flashing a console, opening links, notifications, local time zone, process list + working folder,
//! file locking, start at login, and finding a Chromium browser for PDF reports.
//! Paths handed to the rest of the app always use forward slashes, so one code path works everywhere.
use std::{fs, path::PathBuf, process::Command};

pub fn home() -> PathBuf {
    let h = std::env::var("HOME").ok().filter(|s| !s.is_empty()).or_else(|| std::env::var("USERPROFILE").ok()).unwrap_or_default();
    PathBuf::from(h)
}
/// Forward slashes everywhere (Windows paths become C:/Users/...).
pub fn norm(s: &str) -> String { if cfg!(windows) { s.replace('\\', "/") } else { s.to_string() } }

/// A Command that never opens a console window on Windows.
pub fn cmd(prog: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(prog);
    #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }
    c
}
/// Runs a command line in the user's shell (login shell on macOS, so PATH has uv/graphify).
pub fn shell(line: &str) -> Command {
    #[cfg(windows)] { let mut c = cmd("cmd"); c.args(["/C", line]); c }
    #[cfg(not(windows))] { let mut c = cmd("/bin/zsh"); c.args(["-lc", line]); c }
}
/// Opens a URL or file with the default app.
pub fn open(target: &str) {
    #[cfg(target_os = "macos")] { let _ = cmd("open").arg(target).spawn(); }
    #[cfg(windows)] { let _ = cmd("cmd").args(["/C", "start", "", target]).spawn(); }
    #[cfg(all(unix, not(target_os = "macos")))] { let _ = cmd("xdg-open").arg(target).spawn(); }
}
pub fn notify(title: &str, body: &str) {
    #[cfg(target_os = "macos")] {
        let q = |s: &str| s.replace(['\\', '"'], "'");
        let _ = cmd("osascript").args(["-e", &format!("display notification \"{}\" with title \"{}\"", q(body), q(title))]).spawn();
    }
    #[cfg(windows)] {
        let _ = tauri_winrt_notification::Toast::new(tauri_winrt_notification::Toast::POWERSHELL_APP_ID).title(title).text1(body).show();
    }
    #[cfg(all(unix, not(target_os = "macos")))] { let _ = cmd("notify-send").args([title, body]).spawn(); }
}
/// Local time offset in seconds, read once.
pub fn tz_off() -> i64 {
    static TZ: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *TZ.get_or_init(|| {
        #[cfg(windows)] {
            return cmd("powershell").args(["-NoProfile", "-Command", "[int][TimeZoneInfo]::Local.GetUtcOffset([DateTime]::Now).TotalSeconds"]).output().ok()
                .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()).unwrap_or(0);
        }
        #[cfg(not(windows))]
        cmd("date").arg("+%z").output().ok().and_then(|o| { let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let sign = if s.starts_with('-') { -1 } else { 1 }; let n: i64 = s.trim_start_matches(['+', '-']).parse().ok()?; Some(sign * ((n / 100) * 3600 + (n % 100) * 60)) }).unwrap_or(0)
    })
}
/// Chrome, Edge, Brave or Chromium, for headless PDF printing.
pub fn chromium() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = vec![];
    #[cfg(target_os = "macos")]
    for a in ["Google Chrome", "Microsoft Edge", "Brave Browser", "Chromium"] { c.push(PathBuf::from(format!("/Applications/{a}.app/Contents/MacOS/{a}"))); }
    #[cfg(windows)]
    for base in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] { if let Ok(b) = std::env::var(base) {
        c.push(PathBuf::from(&b).join("Google/Chrome/Application/chrome.exe"));
        c.push(PathBuf::from(&b).join("Microsoft/Edge/Application/msedge.exe"));
        c.push(PathBuf::from(&b).join("BraveSoftware/Brave-Browser/Application/brave.exe")); } }
    #[cfg(all(unix, not(target_os = "macos")))]
    for a in ["/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser", "/usr/bin/microsoft-edge"] { c.push(PathBuf::from(a)); }
    c.into_iter().find(|p| p.exists())
}

/// Every running process as (pid, command line); command lines use forward slashes and no .exe.
pub fn processes() -> Vec<(String, String)> {
    #[cfg(not(windows))] {
        let Ok(o) = cmd("ps").args(["-axo", "pid=,args="]).output() else { return vec![] };
        String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| { let (p, a) = l.trim().split_once(' ')?; Some((p.to_string(), a.to_string())) }).collect()
    }
    #[cfg(windows)] {
        let s = sys();
        s.processes().iter().filter_map(|(pid, p)| {
            let parts: Vec<String> = p.cmd().iter().map(|a| { let a = a.to_string_lossy().replace('\\', "/");
                let l = a.to_lowercase(); if l.ends_with(".exe") || l.ends_with(".cmd") { a[..a.len() - 4].to_string() } else { a } }).collect();
            if parts.is_empty() { None } else { Some((pid.as_u32().to_string(), parts.join(" "))) }
        }).collect()
    }
}
#[cfg(windows)]
fn sys() -> std::sync::MutexGuard<'static, sysinfo::System> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    static S: std::sync::OnceLock<std::sync::Mutex<System>> = std::sync::OnceLock::new();
    let m = S.get_or_init(|| std::sync::Mutex::new(System::new()));
    let mut g = m.lock().unwrap();
    g.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_cmd(UpdateKind::OnlyIfNotSet).with_cwd(UpdateKind::OnlyIfNotSet));
    g
}
/// The folder a process is working in ("" if unknown).
pub fn cwd_of(pid: &str) -> String {
    #[cfg(not(windows))] {
        cmd("lsof").args(["-a", "-d", "cwd", "-p", pid, "-Fn"]).output().ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| s.lines().find(|l| l.starts_with('n')).map(|l| l[1..].to_string())).unwrap_or_default()
    }
    #[cfg(windows)] {
        let Ok(n) = pid.parse::<u32>() else { return String::new() };
        let s = sys();
        s.process(sysinfo::Pid::from_u32(n)).and_then(|p| p.cwd()).map(|c| norm(&c.to_string_lossy()).trim_end_matches('/').to_string()).unwrap_or_default()
    }
}

/// Runs `f` while holding an exclusive lock on `lock` (the Claude hook takes the same lock).
pub fn locked<T>(lock: &std::path::Path, f: impl FnOnce() -> T) -> T {
    #[cfg(unix)] {
        if let Ok(lk) = fs::File::create(lock) {
            use std::os::unix::io::AsRawFd;
            unsafe { libc::flock(lk.as_raw_fd(), libc::LOCK_EX) };
            return f();
        }
        f()
    }
    #[cfg(windows)] {
        // create_new acts as a lock file; give up waiting after ~1 s so a stale lock never blocks
        for _ in 0..50 {
            if fs::OpenOptions::new().write(true).create_new(true).open(lock).is_ok() { let r = f(); let _ = fs::remove_file(lock); return r; }
            if fs::metadata(lock).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e.as_secs() > 5) { let _ = fs::remove_file(lock); }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        f()
    }
}

// ---------------------------------------------------------------- start at login
#[cfg(target_os = "macos")]
fn login_plist() -> PathBuf { home().join("Library/LaunchAgents/com.surenjanath.projectnebula.plist") }
pub fn login_enabled() -> bool {
    #[cfg(target_os = "macos")] { return login_plist().exists(); }
    #[cfg(windows)] { return cmd("reg").args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "ProjectNebula"]).output().map(|o| o.status.success()).unwrap_or(false); }
    #[allow(unreachable_code)] false
}
pub fn set_login(on: bool) {
    #[cfg(target_os = "macos")] {
        if on {
            let app = std::env::current_exe().ok().and_then(|p| p.ancestors().nth(3).map(|a| a.to_path_buf()))
                .filter(|p| p.extension().map(|e| e == "app").unwrap_or(false)).map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| home().join("Applications/Project Nebula.app").to_string_lossy().to_string());
            let _ = fs::create_dir_all(login_plist().parent().unwrap());
            let _ = fs::write(login_plist(), format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>Label</key><string>com.surenjanath.projectnebula</string>
<key>ProgramArguments</key><array><string>/usr/bin/open</string><string>-g</string><string>{app}</string></array>
<key>RunAtLoad</key><true/></dict></plist>"#));
        } else { let _ = fs::remove_file(login_plist()); }
    }
    #[cfg(windows)] {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        if on { if let Ok(exe) = std::env::current_exe() {
            let _ = cmd("reg").args(["add", key, "/v", "ProjectNebula", "/t", "REG_SZ", "/d", &format!("\"{}\" --background", exe.display()), "/f"]).status(); } }
        else { let _ = cmd("reg").args(["delete", key, "/v", "ProjectNebula", "/f"]).status(); }
    }
    #[cfg(all(unix, not(target_os = "macos")))] { let _ = on; }
}
/// Started by the login item (so: don't pop the browser open).
pub fn started_at_login() -> bool {
    std::env::args().any(|a| a == "--background") || { #[cfg(target_os = "macos")] { login_plist().exists() } #[cfg(not(target_os = "macos"))] { false } }
}
