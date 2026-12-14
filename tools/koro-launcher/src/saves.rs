//! Save backups: zips of the title's `saves\` folder and its `settings.ini`
//! in `backups\`, made by hand or before each launch.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::install::Install;

pub struct Backup {
    pub path: PathBuf,
    pub name: String,
    pub bytes: u64,
    pub auto: bool,
}

pub fn list(install: &Install) -> Vec<Backup> {
    let mut list: Vec<Backup> = std::fs::read_dir(install.backups())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_stem()?.to_str()?.to_string();
            (path.extension()?.eq_ignore_ascii_case("zip")).then(|| Backup {
                bytes: e.metadata().map_or(0, |m| m.len()),
                auto: name.starts_with("auto_"),
                name,
                path,
            })
        })
        .collect();
    // Newest first: the names begin with their date.
    list.sort_by(|a, b| b.name.trim_start_matches("auto_").cmp(a.name.trim_start_matches("auto_")));
    list
}

/// The files in the saves folder: (path inside it, size, modified).
pub fn current(install: &Install) -> Vec<(String, u64, String)> {
    let root = install.saves();
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let meta = e.metadata().ok();
            let modified = meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%d/%m/%Y %H:%M").to_string())
                .unwrap_or_default();
            let rel = p.strip_prefix(&root).unwrap_or(&p).display().to_string();
            out.push((rel, meta.map_or(0, |m| m.len()), modified));
        }
    }
    out.sort();
    out
}

fn add_dir(zip: &mut zip::ZipWriter<std::fs::File>, dir: &Path, prefix: &str) -> zip::result::ZipResult<()> {
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        let name = format!("{prefix}/{}", e.file_name().to_string_lossy());
        if p.is_dir() {
            add_dir(zip, &p, &name)?;
        } else {
            let mut data = Vec::new();
            std::fs::File::open(&p)?.read_to_end(&mut data)?;
            zip.start_file(name, options)?;
            zip.write_all(&data)?;
        }
    }
    Ok(())
}

/// Zips the saves and the settings into `backups\`; gives the file made.
pub fn backup(install: &Install, label: &str, auto: bool) -> Result<PathBuf, String> {
    let saves = install.saves();
    let settings = install.settings_ini();
    if !saves.is_dir() && !settings.is_file() {
        return Err("rien à sauvegarder pour l'instant (pas encore de dossier saves)".into());
    }
    std::fs::create_dir_all(install.backups()).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
    let label: String = label
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let name = match (auto, label.trim_matches('_').is_empty()) {
        (true, _) => format!("auto_{stamp}"),
        (false, true) => stamp.to_string(),
        (false, false) => format!("{stamp}_{}", label.trim_matches('_')),
    };
    let path = install.backups().join(format!("{name}.zip"));
    let file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    let result = (|| -> zip::result::ZipResult<()> {
        if saves.is_dir() {
            add_dir(&mut zip, &saves, "saves")?;
        }
        if settings.is_file() {
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("settings.ini", options)?;
            zip.write_all(&std::fs::read(&settings)?)?;
        }
        zip.finish()?;
        Ok(())
    })();
    result.map_err(|e| {
        let _ = std::fs::remove_file(&path);
        e.to_string()
    })?;
    Ok(path)
}

/// Keeps the `keep` newest automatic backups.
pub fn prune(install: &Install, keep: usize) {
    for b in list(install).into_iter().filter(|b| b.auto).skip(keep) {
        let _ = std::fs::remove_file(b.path);
    }
}

/// Puts a backup's saves (and, if asked, its settings) back, after backing
/// up what is there now.
pub fn restore(install: &Install, backup_zip: &Path, with_settings: bool) -> Result<(), String> {
    let _ = backup(install, "avant-restauration", false);
    let file = std::fs::File::open(backup_zip).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let saves = install.saves();
    if saves.is_dir() {
        // The old saves go aside rather than away, in case.
        let aside = install.title_data().join(format!("saves.old-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
        std::fs::rename(&saves, &aside).map_err(|e| format!("le dossier saves est utilisé ? ({e})"))?;
    }
    std::fs::create_dir_all(&saves).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(name) = entry.enclosed_name() else { continue };
        let target = if let Ok(rest) = name.strip_prefix("saves") {
            saves.join(rest)
        } else if with_settings && name == Path::new("settings.ini") {
            install.settings_ini()
        } else {
            continue;
        };
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let mut data = Vec::new();
        entry.read_to_end(&mut data).map_err(|e| e.to_string())?;
        std::fs::write(&target, data).map_err(|e| e.to_string())?;
    }
    Ok(())
}
