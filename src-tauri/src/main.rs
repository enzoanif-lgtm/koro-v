#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Koro Zephyr: Enzo's launcher for his own larp build. It starts larp.exe the
//! way the package's bin\launch.ps1 does, edits the files larp reads
//! (settings.ini, koro.env, options.ini) keeping a copy of each one it
//! replaces, backs up and restores saves, and follows the game's log.
//! Look and icons after the VODKA launcher (vodka-rdna, GPL-3.0).

use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

type Reply<T> = std::result::Result<T, String>;

fn reply<T>(r: Result<T>) -> Reply<T> {
    r.map_err(|e| format!("{e:#}"))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
struct Config {
    larp_root: String,
    exe: String,
    console: String,
    intro: bool,
    theme: String,
    auto_backup: bool,
    keep_auto_backups: u32,
    minimize_on_play: bool,
    ui_scale: f64,
    /// "laptop" or "desktop": each mode keeps its own settings.ini and streaming budget.
    mode: String,
    budget_laptop: String,
    budget_desktop: String,
}

impl Default for Config {
    fn default() -> Self {
        let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
        Config {
            larp_root: if local.is_empty() { String::new() } else { format!("{local}\\CNF-Larp-Community") },
            exe: "larp.exe".into(),
            console: "series-s".into(),
            intro: false,
            theme: "zephyr".into(),
            auto_backup: true,
            keep_auto_backups: 15,
            minimize_on_play: true,
            ui_scale: 1.0,
            mode: "laptop".into(),
            budget_laptop: "2800".into(),
            budget_desktop: "2500".into(),
        }
    }
}

#[derive(Default)]
struct Game {
    pid: Option<u32>,
    started: u64,
    exe: String,
}

struct Launcher {
    base: PathBuf,
    game: Arc<Mutex<Game>>,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn stamp() -> String {
    // Local-ish stamp without a time crate: seconds since epoch are unique and sortable;
    // the frontend shows the file's modification time anyway.
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    format!("{}{:03}", t.as_secs(), t.subsec_millis())
}

fn config_path(base: &Path) -> PathBuf {
    base.join("zephyr-config.json")
}

fn load_config(base: &Path) -> Config {
    fs::read_to_string(config_path(base))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn strip_bom(s: String) -> String {
    s.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(s)
}

fn mtime_ms(meta: &fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    version: String,
    base: String,
    config: Config,
    first_run: bool,
}

#[tauri::command]
fn bootstrap(state: State<'_, Launcher>) -> Bootstrap {
    let first_run = !config_path(&state.base).is_file();
    let config = load_config(&state.base);
    if first_run {
        let _ = write_json(&config_path(&state.base), &config);
    }
    Bootstrap { version: VERSION.into(), base: state.base.display().to_string(), config, first_run }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let text = serde_json::to_string_pretty(value)?;
    atomic_write(path, text.as_bytes())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("zephyr-tmp");
    {
        let mut f = fs::File::create(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
        f.write_all(bytes)?;
        f.sync_all().ok();
    }
    fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

#[tauri::command]
fn save_config(state: State<'_, Launcher>, config: Config) -> Reply<()> {
    reply(write_json(&config_path(&state.base), &config))
}

#[tauri::command]
fn read_text(path: String) -> Reply<Option<String>> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    reply(fs::File::open(&p).and_then(|mut f| f.read_to_end(&mut bytes)).map_err(Into::into))?;
    Ok(Some(strip_bom(String::from_utf8_lossy(&bytes).into_owned())))
}

/// The last `max` bytes of a file, from the start of a line.
#[tauri::command]
fn read_tail(path: String, max: u64) -> Reply<Option<String>> {
    let p = PathBuf::from(&path);
    let Ok(mut f) = fs::File::open(&p) else { return Ok(None) };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let from = len.saturating_sub(max);
    reply(f.seek(SeekFrom::Start(from)).map_err(Into::into))?;
    let mut bytes = Vec::new();
    reply(f.read_to_end(&mut bytes).map_err(Into::into))?;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if from > 0 {
        if let Some(i) = text.find('\n') {
            text = text[i + 1..].to_owned();
        }
    }
    Ok(Some(strip_ansi(&text)))
}

/// Writes `text` to `path`. When the file exists and `backup` names a kind
/// (settings, env, options), the old file is first copied to
/// backups\<kind>\<name>.<stamp>.<ext>: nothing is replaced without a copy.
#[tauri::command]
fn write_text(state: State<'_, Launcher>, path: String, text: String, backup: Option<String>) -> Reply<Option<String>> {
    reply((|| {
        let p = PathBuf::from(&path);
        let mut kept = None;
        if let (Some(kind), true) = (backup.as_deref(), p.is_file()) {
            let old = fs::read(&p)?;
            if old != text.as_bytes() {
                let dir = state.base.join("backups").join(kind);
                fs::create_dir_all(&dir)?;
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
                let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("txt");
                let dest = dir.join(format!("{stem}.{}.{ext}", stamp()));
                fs::write(&dest, &old)?;
                prune(&dir, 60)?;
                kept = Some(dest.display().to_string());
            }
        }
        atomic_write(&p, text.as_bytes())?;
        Ok(kept)
    })())
}

fn prune(dir: &Path, keep: usize) -> Result<()> {
    let mut files: Vec<(u64, PathBuf)> = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .map(|e| (e.metadata().map(|m| mtime_ms(&m)).unwrap_or(0), e.path()))
        .collect();
    files.sort();
    let extra = files.len().saturating_sub(keep);
    for (_, path) in files.into_iter().take(extra) {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    name: String,
    path: String,
    is_dir: bool,
    size: u64,
    mtime_ms: u64,
}

#[tauri::command]
fn list_dir(path: String) -> Reply<Vec<Entry>> {
    let p = PathBuf::from(&path);
    if !p.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for e in reply(fs::read_dir(&p).map_err(Into::into))?.flatten() {
        let Ok(meta) = e.metadata() else { continue };
        out.push(Entry {
            name: e.file_name().to_string_lossy().into_owned(),
            path: e.path().display().to_string(),
            is_dir: meta.is_dir(),
            size: meta.len(),
            mtime_ms: mtime_ms(&meta),
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(out)
}

#[tauri::command]
async fn file_sha256(path: String) -> Reply<String> {
    tauri::async_runtime::spawn_blocking(move || {
        reply((|| {
            let mut f = fs::File::open(&path)?;
            let mut h = Sha256::new();
            let mut buf = vec![0u8; 1 << 20];
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>())
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn dir_size(p: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(p) else { return 0 };
    rd.flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

#[tauri::command]
fn folder_size(path: String) -> u64 {
    dir_size(Path::new(&path))
}

fn zip_add_dir<W: Write + Seek>(zip: &mut zip::ZipWriter<W>, dir: &Path, prefix: &str) -> Result<u32> {
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut n = 0;
    let mut entries: Vec<_> = fs::read_dir(dir)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = format!("{prefix}{}", e.file_name().to_string_lossy());
        let path = e.path();
        if path.is_dir() {
            zip.add_directory(format!("{name}/"), opts)?;
            n += zip_add_dir(zip, &path, &format!("{name}/"))?;
        } else {
            zip.start_file(name, opts)?;
            let mut f = fs::File::open(&path)?;
            std::io::copy(&mut f, zip)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Zips the title's saves (data\7952987A\saves) with settings.ini,
/// achievements and playtime beside them, into backups\saves.
#[tauri::command]
async fn backup_saves(state: State<'_, Launcher>, title_dir: String, label: String, auto: bool) -> Reply<String> {
    let base = state.base.clone();
    let keep = load_config(&base).keep_auto_backups.max(3) as usize;
    tauri::async_runtime::spawn_blocking(move || {
        reply((|| {
            let title = PathBuf::from(&title_dir);
            let saves = title.join("saves");
            if !saves.is_dir() {
                bail!("no saves folder in {}", title.display());
            }
            let dir = base.join("backups").join(if auto { "saves-auto" } else { "saves" });
            fs::create_dir_all(&dir)?;
            let clean: String = label
                .chars()
                .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
                .collect::<String>()
                .trim_matches('-')
                .chars()
                .take(40)
                .collect();
            let name = if clean.is_empty() { format!("saves-{}.zip", stamp()) } else { format!("saves-{}-{clean}.zip", stamp()) };
            let dest = dir.join(&name);
            let tmp = dest.with_extension("part");
            {
                let file = fs::File::create(&tmp)?;
                let mut zip = zip::ZipWriter::new(file);
                let opts = zip::write::SimpleFileOptions::default();
                zip.add_directory("saves/", opts)?;
                let count = zip_add_dir(&mut zip, &saves, "saves/")?;
                for extra in ["settings.ini", "achievements.txt", "playtime.txt"] {
                    let p = title.join(extra);
                    if p.is_file() {
                        zip.start_file(extra, opts.compression_method(zip::CompressionMethod::Deflated))?;
                        std::io::copy(&mut fs::File::open(&p)?, &mut zip)?;
                    }
                }
                zip.finish()?;
                if count == 0 {
                    bail!("the saves folder is empty");
                }
            }
            fs::rename(&tmp, &dest)?;
            if auto {
                prune(&dir, keep)?;
            }
            Ok(dest.display().to_string())
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Puts a backup's saves in place. The current saves folder is not deleted:
/// it is renamed saves.before-restore-<stamp> beside it.
#[tauri::command]
async fn restore_saves(zip_path: String, title_dir: String) -> Reply<String> {
    tauri::async_runtime::spawn_blocking(move || {
        reply((|| {
            let title = PathBuf::from(&title_dir);
            let saves = title.join("saves");
            let file = fs::File::open(&zip_path).with_context(|| format!("opening {zip_path}"))?;
            let mut archive = zip::ZipArchive::new(file)?;
            if !(0..archive.len()).any(|i| archive.by_index(i).map(|f| f.name().starts_with("saves/")).unwrap_or(false)) {
                bail!("this backup holds no saves/ folder");
            }
            let staging = title.join(format!("saves.restoring-{}", stamp()));
            fs::create_dir_all(&staging)?;
            for i in 0..archive.len() {
                let mut f = archive.by_index(i)?;
                let Some(rel) = f.enclosed_name() else { continue };
                let Ok(rel) = rel.strip_prefix("saves") else { continue };
                let out = staging.join(rel);
                if f.is_dir() {
                    fs::create_dir_all(&out)?;
                } else {
                    if let Some(parent) = out.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let mut w = fs::File::create(&out)?;
                    std::io::copy(&mut f, &mut w)?;
                }
            }
            let old = title.join(format!("saves.before-restore-{}", stamp()));
            if saves.exists() {
                fs::rename(&saves, &old).context("moving the current saves aside (is the game running?)")?;
            }
            fs::rename(&staging, &saves)?;
            Ok(old.display().to_string())
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_path(path: String, select: bool) -> Reply<()> {
    let mut cmd = Command::new("explorer");
    if select {
        cmd.arg(format!("/select,{path}"));
    } else {
        cmd.arg(&path);
    }
    reply(cmd.spawn().map(|_| ()).map_err(Into::into))
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

fn read_options(root: &Path) -> (String, String, String) {
    let mut frame_rate = "60".to_string();
    let mut stream_budget = "default".to_string();
    let mut fsr_fg = "default".to_string();
    if let Ok(text) = fs::read_to_string(root.join("options.ini")) {
        for line in strip_bom(text).lines() {
            let t = line.split([';', '#']).next().unwrap_or("").trim();
            let Some((k, v)) = t.split_once('=') else { continue };
            let (k, v) = (k.trim().to_lowercase(), v.trim().to_lowercase());
            match k.as_str() {
                "frame_rate" => frame_rate = v,
                "stream_budget" => stream_budget = v,
                "fsr_fg_version" => fsr_fg = v,
                _ => {}
            }
        }
    }
    (frame_rate, stream_budget, fsr_fg)
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct GameStatus {
    running: bool,
    pid: Option<u32>,
    started: u64,
    exe: String,
    exit_code: Option<i32>,
}

fn rotate_logs(logs: &Path) {
    for i in [2, 1] {
        let from = logs.join(format!("play.prev{i}.log"));
        if from.is_file() {
            let _ = fs::rename(&from, logs.join(format!("play.prev{}.log", i + 1)));
        }
    }
    let log = logs.join("play.log");
    if log.is_file() {
        let _ = fs::rename(&log, logs.join("play.prev1.log"));
    }
    let err = logs.join("play.log.err");
    if err.is_file() {
        let _ = fs::rename(&err, logs.join("play.prev1.log.err"));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LaunchRequest {
    root: String,
    exe: String,
    console: String,
    intro: bool,
}

#[tauri::command]
fn launch(app: AppHandle, state: State<'_, Launcher>, req: LaunchRequest) -> Reply<GameStatus> {
    reply((|| {
        {
            let g = state.game.lock().unwrap();
            if g.pid.is_some() {
                bail!("the game is already running");
            }
        }
        let root = PathBuf::from(&req.root);
        let bin = root.join("bin");
        let exe = bin.join(&req.exe);
        if !exe.is_file() {
            bail!("{} is missing", exe.display());
        }
        let game_dir = fs::read_to_string(root.join("game-dir.txt"))
            .map(strip_bom)
            .context("no game-dir.txt in the larp folder (pick the game's folder in Réglages)")?;
        let game_dir = game_dir.lines().next().unwrap_or("").trim().to_owned();
        let title = Path::new(&game_dir).join("game_scarlett_master.exe");
        if !title.is_file() {
            bail!("no game at {}", title.display());
        }
        let (frame_rate, stream_budget, fsr_fg) = read_options(&root);
        let logs = root.join("logs");
        let cache = root.join("cache");
        let data = root.join("data");
        for d in [&logs, &cache, &data] {
            fs::create_dir_all(d)?;
        }
        rotate_logs(&logs);
        let log = logs.join("play.log");
        let err = logs.join("play.log.err");
        let out = fs::File::create(&log)?;
        let errf = fs::File::create(&err)?;

        let mut cmd = Command::new(&exe);
        for (k, _) in std::env::vars_os() {
            if k.to_string_lossy().to_uppercase().starts_with("LARP_") {
                cmd.env_remove(k);
            }
        }
        cmd.env("LARP_CACHE_DIR", &cache)
            .env("LARP_DATA_DIR", &data)
            .env("LARP_FRAME_RATE", &frame_rate)
            .env("LARP_DLSS_PATH", bin.join("dlss"))
            .env("LARP_FSR_PATH", bin.join("fsr"))
            .env("LARP_DS_TRIGGERS", "1")
            .env("LARP_PROMPTS", "auto")
            .env("LARP_TRAINER", "1");
        if fsr_fg != "default" {
            cmd.env("LARP_FSR_FG_VERSION", &fsr_fg);
        }
        cmd.current_dir(&root).arg("run").arg(&title).arg("--execute");
        if req.console == "series-s" {
            cmd.args(["--console", "series-s"]);
        }
        if stream_budget != "default" {
            cmd.args(["--stream-budget", &stream_budget]);
        }
        cmd.arg("--");
        if !req.intro {
            cmd.arg("-skipToIIS");
        }
        cmd.stdin(Stdio::null()).stdout(out).stderr(errf);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd.spawn().with_context(|| format!("starting {}", exe.display()))?;
        let pid = child.id();
        let started = now_secs();
        {
            let mut g = state.game.lock().unwrap();
            *g = Game { pid: Some(pid), started, exe: req.exe.clone() };
        }
        let status = GameStatus { running: true, pid: Some(pid), started, exe: req.exe.clone(), exit_code: None };
        let _ = app.emit("game-status", status.clone());

        let done = Arc::new(Mutex::new(false));
        // Follows play.log and play.log.err and sends new lines to the window.
        {
            let app = app.clone();
            let done = done.clone();
            let (log, err) = (log.clone(), err.clone());
            thread::spawn(move || {
                let mut pos = [0u64; 2];
                let mut rest = [String::new(), String::new()];
                loop {
                    let finished = *done.lock().unwrap();
                    let mut lines = Vec::new();
                    for (i, p) in [&log, &err].iter().enumerate() {
                        let Ok(mut f) = fs::File::open(p) else { continue };
                        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
                        if len < pos[i] {
                            pos[i] = 0;
                        }
                        if len > pos[i] && f.seek(SeekFrom::Start(pos[i])).is_ok() {
                            let mut buf = Vec::new();
                            let take = (len - pos[i]).min(4 << 20);
                            if f.take(take).read_to_end(&mut buf).is_ok() {
                                pos[i] += buf.len() as u64;
                                rest[i].push_str(&String::from_utf8_lossy(&buf));
                                while let Some(n) = rest[i].find('\n') {
                                    let line: String = rest[i].drain(..=n).collect();
                                    let line = strip_ansi(line.trim_end());
                                    if !line.is_empty() {
                                        lines.push(line);
                                    }
                                }
                            }
                        }
                    }
                    if !lines.is_empty() {
                        for chunk in lines.chunks(400) {
                            let _ = app.emit("game-log", chunk.to_vec());
                        }
                    }
                    if finished {
                        break;
                    }
                    thread::sleep(Duration::from_millis(500));
                }
            });
        }
        // Waits for the game's end.
        {
            let app = app.clone();
            let game = state.game.clone();
            let exe_name = req.exe.clone();
            thread::spawn(move || {
                let code = child.wait().ok().and_then(|s| s.code());
                thread::sleep(Duration::from_millis(700));
                *done.lock().unwrap() = true;
                thread::sleep(Duration::from_millis(800));
                // As launch.ps1: the error stream joins play.log once the game has ended.
                if let Ok(text) = fs::read(&err) {
                    if let Ok(mut f) = fs::OpenOptions::new().append(true).open(&log) {
                        if f.write_all(&text).is_ok() {
                            drop(f);
                            let _ = fs::remove_file(&err);
                        }
                    }
                }
                let started = {
                    let mut g = game.lock().unwrap();
                    let s = g.started;
                    *g = Game::default();
                    s
                };
                let _ = app.emit(
                    "game-status",
                    GameStatus { running: false, pid: None, started, exe: exe_name, exit_code: code },
                );
            });
        }
        Ok(status)
    })())
}

#[tauri::command]
fn stop_game(state: State<'_, Launcher>) -> Reply<()> {
    let pid = state.game.lock().unwrap().pid;
    let Some(pid) = pid else { return Err("the game is not running from the launcher".into()) };
    let mut cmd = Command::new("taskkill");
    cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    reply(cmd.status().map(|_| ()).map_err(Into::into))
}

#[tauri::command]
fn game_status(state: State<'_, Launcher>) -> GameStatus {
    let g = state.game.lock().unwrap();
    GameStatus { running: g.pid.is_some(), pid: g.pid, started: g.started, exe: g.exe.clone(), exit_code: None }
}

/// Whether a program of this name runs (started by another launcher, say).
#[tauri::command]
fn process_running(name: String) -> bool {
    let mut cmd = Command::new("tasklist");
    cmd.args(["/FI", &format!("IMAGENAME eq {name}"), "/NH", "/FO", "CSV"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains(&format!("\"{}\"", name.to_lowercase())))
        .unwrap_or(false)
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned));
            let base = match exe_dir {
                Some(dir) if dir.join("zephyr-config.json").is_file() || dir.join("portable").exists() => dir,
                _ => app.path().app_local_data_dir()?,
            };
            fs::create_dir_all(&base)?;
            let webview = base.join("webview");
            fs::create_dir_all(&webview)?;
            app.manage(Launcher { base, game: Arc::default() });
            let window = &app.config().app.windows[0];
            tauri::WebviewWindowBuilder::from_config(app, window)?.data_directory(webview).build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            save_config,
            read_text,
            read_tail,
            write_text,
            list_dir,
            file_sha256,
            folder_size,
            backup_saves,
            restore_saves,
            open_path,
            launch,
            stop_game,
            game_status,
            process_running,
        ])
        .run(tauri::generate_context!())
        .expect("Koro Zephyr failed to start");
}
