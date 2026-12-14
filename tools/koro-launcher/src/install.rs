//! The Larp folder the launcher sits in, and where everything is in it.

use std::path::{Path, PathBuf};

/// The title's executable in the game's folder.
pub const TITLE_EXE: &str = "game_scarlett_master.exe";
/// The title's id: its saves and settings are in `data\<id>`.
pub const TITLE_ID: &str = "7952987A";

#[derive(Clone)]
pub struct Install {
    pub root: PathBuf,
}

impl Install {
    /// The folder of the launcher's own executable; if that holds no `bin\`,
    /// the working folder.
    pub fn find() -> Install {
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        let candidates = exe_dir.into_iter().chain(std::env::current_dir().ok());
        for dir in candidates {
            if dir.join("bin").is_dir() {
                return Install { root: dir };
            }
            // Started from inside bin\.
            if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin"))
                && let Some(parent) = dir.parent()
            {
                return Install { root: parent.to_path_buf() };
            }
        }
        Install { root: std::env::current_dir().unwrap_or_default() }
    }

    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }
    pub fn options_ini(&self) -> PathBuf {
        self.root.join("options.ini")
    }
    pub fn launcher_ini(&self) -> PathBuf {
        self.root.join("koro-launcher.ini")
    }
    pub fn user_env(&self) -> PathBuf {
        self.root.join("user.env")
    }
    pub fn game_dir_file(&self) -> PathBuf {
        self.root.join("game-dir.txt")
    }
    pub fn data(&self) -> PathBuf {
        self.root.join("data")
    }
    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn play_log(&self) -> PathBuf {
        self.logs().join("play.log")
    }
    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }

    /// The title's folder in `data\`: the one holding a settings file or
    /// saves, else the known id's.
    pub fn title_data(&self) -> PathBuf {
        let known = self.data().join(TITLE_ID);
        if known.is_dir() {
            return known;
        }
        if let Ok(entries) = std::fs::read_dir(self.data()) {
            for e in entries.flatten() {
                let p = e.path();
                if p.join("settings.ini").is_file() || p.join("saves").is_dir() {
                    return p;
                }
            }
        }
        known
    }
    pub fn settings_ini(&self) -> PathBuf {
        self.title_data().join("settings.ini")
    }
    pub fn saves(&self) -> PathBuf {
        self.title_data().join("saves")
    }

    pub fn game_dir(&self) -> Option<PathBuf> {
        let text = std::fs::read_to_string(self.game_dir_file()).ok()?;
        let line = text.trim_start_matches('\u{feff}').lines().next()?.trim().trim_matches('"');
        (!line.is_empty()).then(|| PathBuf::from(line))
    }

    pub fn set_game_dir(&self, dir: &Path) -> Result<(), String> {
        if !dir.join(TITLE_EXE).is_file() {
            return Err(format!("pas de {TITLE_EXE} dans {}", dir.display()));
        }
        std::fs::write(self.game_dir_file(), dir.display().to_string()).map_err(|e| e.to_string())
    }

    /// The larp executables in `bin\` (`larp.exe` first).
    pub fn executables(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.bin())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| {
                let l = n.to_ascii_lowercase();
                l.ends_with(".exe") && l.starts_with("larp")
            })
            .collect();
        names.sort_by_key(|n| (!n.eq_ignore_ascii_case("larp.exe"), n.to_ascii_lowercase()));
        names
    }
}

/// Opens a file or folder with its Windows program (Explorer, Notepad...).
pub fn open(path: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

/// A size in MB or GB, for people.
pub fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 { format!("{:.1} Go", mb / 1024.0) } else { format!("{mb:.1} Mo") }
}

/// Total size of the files under `dir`.
pub fn dir_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(_) => total += e.metadata().map_or(0, |m| m.len()),
                Err(_) => {}
            }
        }
    }
    total
}
