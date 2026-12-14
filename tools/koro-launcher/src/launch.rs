//! Starting the game: what `bin\launch.ps1` does (the same variables and
//! arguments, the log in `logs\play.log`), plus the launcher's own switches.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use crate::config::Config;
use crate::ini::Ini;
use crate::install::{Install, TITLE_EXE};

/// What the game is doing, as the launcher sees it.
#[derive(Clone, Debug, Default)]
pub enum Run {
    #[default]
    Idle,
    Running { pid: u32, series_s: bool, started: std::time::Instant },
    Ended { code: Option<i32>, minutes: u64 },
    Failed(String),
}

/// What `options.ini` gives the launch (as `launch.ps1` reads it).
pub struct Options {
    pub frame_rate: String,
    pub stream_budget: String,
    pub fsr_fg_version: String,
}

pub fn options(install: &Install) -> Options {
    let ini = Ini::load(&install.options_ini());
    let get = |k: &str, d: &str| ini.get("", k).filter(|v| !v.is_empty()).unwrap_or_else(|| d.to_string());
    Options {
        frame_rate: get("frame_rate", "60"),
        stream_budget: get("stream_budget", "default"),
        fsr_fg_version: get("fsr_fg_version", "default"),
    }
}

/// `user.env`'s `NAME=value` lines (`NAME=` takes the variable away).
fn user_env(path: &Path) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

/// Every variable the game is started with, in order (a later one wins).
pub fn environment(install: &Install, config: &Config) -> Vec<(String, String)> {
    let opt = options(install);
    let bin = install.bin();
    let mut env: Vec<(String, String)> = vec![
        ("LARP_CACHE_DIR".into(), install.cache().display().to_string()),
        ("LARP_DATA_DIR".into(), install.data().display().to_string()),
        ("LARP_FRAME_RATE".into(), opt.frame_rate),
        ("LARP_DLSS_PATH".into(), bin.join("dlss").display().to_string()),
        ("LARP_FSR_PATH".into(), bin.join("fsr").display().to_string()),
        ("LARP_DS_TRIGGERS".into(), "1".into()),
        ("LARP_PROMPTS".into(), "auto".into()),
        ("LARP_TRAINER".into(), "1".into()),
    ];
    if opt.fsr_fg_version != "default" {
        env.push(("LARP_FSR_FG_VERSION".into(), opt.fsr_fg_version));
    }
    env.extend(user_env(&install.user_env()));
    for (name, value) in &config.switches {
        if !value.is_empty() && value != "default" {
            env.push((name.clone(), value.clone()));
        }
    }
    for line in config.custom_env.lines() {
        if let Some((k, v)) = line.trim().split_once('=')
            && !k.trim().is_empty()
            && !k.trim().starts_with('#')
        {
            env.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    env
}

/// Starts the game and follows it on a thread of its own; `on_change` is
/// called when its state changes (to repaint the window).
pub fn start(
    install: &Install,
    config: &Config,
    series_s: bool,
    run: Arc<Mutex<Run>>,
    on_change: impl Fn() + Send + 'static,
) -> Result<(), String> {
    let game = install.game_dir().ok_or("aucun dossier de jeu : choisis-le dans l'onglet Outils")?;
    let title = game.join(TITLE_EXE);
    if !title.is_file() {
        return Err(format!("{} introuvable : choisis le dossier du jeu dans l'onglet Outils", title.display()));
    }
    let exe = install.bin().join(&config.exe);
    if !exe.is_file() {
        return Err(format!("{} introuvable", exe.display()));
    }
    let opt = options(install);
    let mut args: Vec<String> = vec!["run".into(), title.display().to_string(), "--execute".into()];
    if series_s {
        args.push("--console".into());
        args.push("series-s".into());
    }
    if opt.stream_budget != "default" {
        args.push("--stream-budget".into());
        args.push(opt.stream_budget.clone());
    }
    args.push("--".into());
    if !config.intro {
        args.push("-skipToIIS".into());
    }

    for dir in [install.cache(), install.data(), install.logs()] {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let log = install.play_log();
    let out = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;

    let mut command = Command::new(&exe);
    command.args(&args).current_dir(&install.root).stdout(Stdio::from(out)).stderr(Stdio::from(err));
    // Only these switches: none taken over from where the launcher was started.
    for (name, _) in std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v))) {
        if name.to_ascii_uppercase().starts_with("LARP_") {
            command.env_remove(&name);
        }
    }
    for (name, value) in environment(install, config) {
        if value.is_empty() {
            command.env_remove(&name);
        } else {
            command.env(&name, &value);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
        const HIGH_PRIORITY_CLASS: u32 = 0x0000_0080;
        let priority = match config.priority.as_str() {
            "high" => HIGH_PRIORITY_CLASS,
            "above" => ABOVE_NORMAL_PRIORITY_CLASS,
            _ => 0,
        };
        command.creation_flags(CREATE_NO_WINDOW | priority);
    }
    let mut child = command.spawn().map_err(|e| format!("{} : {e}", exe.display()))?;
    let started = std::time::Instant::now();
    *run.lock().unwrap_or_else(|e| e.into_inner()) = Run::Running { pid: child.id(), series_s, started };
    on_change();
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        *run.lock().unwrap_or_else(|e| e.into_inner()) = Run::Ended { code, minutes: started.elapsed().as_secs() / 60 };
        on_change();
    });
    Ok(())
}

/// Runs one of larp's own commands (`recommend`, `zip-logs`...) and gives
/// back what it printed.
pub fn larp_command(install: &Install, config: &Config, args: &[&str]) -> String {
    let exe = install.bin().join(&config.exe);
    let mut command = Command::new(&exe);
    command.args(args).current_dir(&install.root);
    for (name, value) in environment(install, config) {
        command.env(name, value);
    }
    if let Some(game) = install.game_dir() {
        command.env("LARP_GAME_DIR", game);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    match command.output() {
        Ok(o) => {
            let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
            let err = String::from_utf8_lossy(&o.stderr);
            if !err.trim().is_empty() {
                text.push_str("\n");
                text.push_str(&err);
            }
            strip_ansi(&text)
        }
        Err(e) => format!("{} : {e}", exe.display()),
    }
}

/// Takes terminal colour codes out of a command's output.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}
