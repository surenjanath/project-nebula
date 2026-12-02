# Project Nebula

**Every project you've ever built, as one living 3D nebula, and it lights up while you and your AI agents work.**

Project Nebula is a small menu bar / system tray app for **macOS and Windows**. It reads all your code projects with [Graphify](https://pypi.org/project/graphifyy/), lays them out as a nebula (each star is a piece of code, each cloud a code area, each glowing mass a project), then watches them live: every save, build, test run and agent edit shows up the moment it happens.

![Project Nebula](docs/img/hero.jpg)

**[Website & demo video](https://surenjanath.github.io/project-nebula/)** · **[Download](https://github.com/surenjanath/project-nebula/releases/latest)**

## What it does

- **The nebula.** Apps that use the same libraries drift close together; switch to *By folder* to group them your way. Search any function, screen or class, trace the route between two pieces of code, scrub a timeline of when code was written, or take the cinematic tour.
- **Live.** Saves from any editor glow orange, reads cyan, commands green. Coding agents (Claude Code, Codex, Gemini CLI, Aider, OpenCode, Cursor Agent, Goose, Amp…) are spotted with the folder they work in, and a glowing alien spider crawls to each file being edited.
- **Builds & servers.** Gradle, cargo, npm/pnpm/yarn/bun, Vite, Next, Jest, tsc, pytest, uvicorn, Django, Docker, Go, Flutter and Xcode runs are detected; a web is spun over the project while they run and the feed logs how long they took.
- **Menu bar panel** (⌥⌘N on Mac, Ctrl+Alt+N on Windows): today's saves split between you, Claude and other agents, focus time, running jobs, what Claude just changed (+/− lines from git), a daily to-do list, site uptime and release countdowns.
- **Insights.** Activity per day, weekly rhythm, coding calendar, work sessions, the files and projects you touch most, languages, Claude usage by project and by kind, build times, and a health score per project (tests, tangle, giant files, staleness, README).
- **Claude Code extras** (optional hook): replay any session at 10–60×, a summary card when Claude finishes a task, "going in circles" and risky-edit warnings when a heavily connected file is changed.
- **Reports.** A daily recap and a weekly PDF report.
- **Share it.** Record a 20-second MP4 of your nebula, and use `?demo` mode to swap project names for neutral ones before you share anything.

Everything runs on your computer. Nothing is uploaded anywhere.

## Install

1. **Get the tools** (once): [uv](https://docs.astral.sh/uv/), then Graphify:
   ```sh
   # macOS
   curl -LsSf https://astral.sh/uv/install.sh | sh
   # Windows (PowerShell)
   powershell -ExecutionPolicy ByPass -c "irm https://astral.sh/uv/install.ps1 | iex"
   # both
   uv tool install graphifyy
   ```
2. **Download** from [Releases](https://github.com/surenjanath/project-nebula/releases/latest):
   - macOS 12+ (Apple Silicon and Intel): `Project-Nebula-mac.dmg`, drag it into Applications.
   - Windows 10/11: `Project-Nebula-windows-setup.exe` (or the portable zip).
3. **Open it.** A setup page opens: add the folders that hold your projects, press **Build**, and your nebula opens.

> The builds are not code-signed yet.
> **macOS:** the first time, right-click the app › **Open** (or System Settings › Privacy & Security › **Open Anyway**).
> **Windows:** SmartScreen may say "Windows protected your PC": click **More info › Run anyway**.

### Claude Code hook (optional)
The setup page can add it for you. It records what Claude reads, runs and edits, so you get replays, task summaries and usage stats. It is a small Python script ([`web/activity-hook.py`](web/activity-hook.py)) that writes to `~/.graphify/galaxy/` and never blocks Claude.

## Optional config files (in `~/.graphify/galaxy/`)
| File | What it does |
|---|---|
| `groups.json` | Your own folder groups: `[["/work/", "Client work"], ["/", "Personal"]]` (first match wins) |
| `watch.json` | Sites to check every 5 minutes: `{"sites": [{"name": "My site", "url": "https://…"}]}` |
| `commitments.json` | A daily list for the panel: `{"items": [{"id": "a", "title": "Review PRs", "until": "2026-12-31"}]}` |
| `releases.json` | Release countdowns shown in the panel |

## Build from source
Needs Rust (stable).
```sh
cargo build --release              # the app; the web page is built into it
./target/release/ProjectNebula     # menu bar / tray app
./target/release/ProjectNebula serve   # just the local server (http://127.0.0.1:8765)
scripts/package-mac.sh             # universal .app + .dmg into dist/
./bundle.sh                        # macOS: build and install into ~/Applications
```
Windows installers are built by GitHub Actions (`.github/workflows/release.yml`) with Inno Setup on every `v*` tag.

**How it's put together:** `src/main.rs` (tray, panel window, local server, file watcher, agent scan, stats), `src/extras.rs` (jobs, sites, task summaries, replay), `src/platform.rs` (everything macOS/Windows specific), `src/setup.rs` (first-run setup), `web/` (the three.js page, panel, reports, setup; three.js is vendored so it works offline), `scripts/make-galaxy.py` (the layout, using igraph).

## License
MIT. Made by [Surenjanath Systems](https://github.com/surenjanath).
