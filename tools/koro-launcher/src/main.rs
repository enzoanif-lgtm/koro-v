//! koro-launcher: Enzo's launcher for his LarpCity fork. Starts the game as
//! an Xbox Series S or X, edits the game's settings (`settings.ini`, what
//! F10 shows), the koro switches and `options.ini`, and keeps save backups.
//! It sits in the Larp folder, beside `bin\`.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod config;
mod ini;
mod install;
mod launch;
mod saves;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use eframe::egui;
use serde::Deserialize;

use config::{Config, SWITCHES};
use ini::Ini;
use install::Install;
use launch::Run;

/// One game setting, as larp's own table has it (`settings.json`, made
/// from `larp_game::settings::SETTINGS`).
#[derive(Deserialize, Clone)]
struct Setting {
    key: String,
    page: String,
    label: String,
    about: String,
    env: Option<String>,
    default: Option<String>,
    choices: Vec<String>,
}

fn catalog() -> Vec<Setting> {
    serde_json::from_str(include_str!("settings.json")).expect("settings.json")
}

/// French names for the settings people change most.
fn french(key: &str) -> Option<&'static str> {
    Some(match key {
        "language" => "Langue du menu",
        "resolution" => "Résolution de sortie",
        "frame_rate" => "Limite d'images/s",
        "upscaler" => "Upscaler",
        "upscaler_mode" => "Mode de l'upscaler",
        "upscaler_sharpening" => "Netteté de l'upscaler",
        "frame_generation" => "Génération d'images",
        "frame_generator" => "Générateur d'images",
        "texture_detail" => "Détail des textures",
        "crowd_density" => "Densité des piétons",
        "traffic_density" => "Densité du trafic",
        "motion_blur" => "Flou de mouvement",
        "motion_blur_scale" => "Force du flou de mouvement",
        "first_person" => "Vue à la première personne",
        "object_detail_distance" => "Distance de détail des objets",
        "small_cull_threshold" => "Masquer les petits objets",
        "grass_lod" => "Distance de détail de l'herbe",
        "vehicle_hd_count" => "Véhicules haute définition",
        "tree_quality" => "Qualité des arbres",
        "hair_simulation_quality" => "Simulation des cheveux",
        "rt_local_shadows" => "Ombres locales en ray tracing",
        "directional_shadow_quality" => "Qualité des ombres du soleil",
        "local_shadow_quality" => "Qualité des ombres locales",
        "volumetrics_quality" => "Qualité volumétrique",
        "reflection_quality" => "Qualité des réflexions",
        "film_grain" => "Grain de film",
        "vignette" => "Vignettage",
        "lens_flares" => "Reflets d'objectif",
        "hdr" => "HDR",
        "reflex" => "Reflex",
        "antilag2" => "Anti-Lag 2",
        _ => return None,
    })
}

/// What Enzo settled on for his G14 (Ryzen 9 6900HS, RX 6700S 8 GB).
const PRESET_G14: &[(&str, &str)] = &[
    ("crowd_density", "50%"),
    ("traffic_density", "50%"),
    ("object_detail_distance", "0.5"),
    ("upscaler", "fsr"),
    ("upscaler_mode", "balanced"),
    ("frame_generator", "mvfg"),
    ("frame_generation", "3x"),
    ("motion_blur", "off"),
];

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Play,
    Settings,
    Koro,
    Saves,
    Tools,
}

struct App {
    install: Install,
    config: Config,
    config_dirty: bool,
    run: Arc<Mutex<Run>>,
    tab: Tab,
    message: Option<(bool, String)>,

    settings: Vec<Setting>,
    settings_ini: Ini,
    /// Edited values not yet written (key -> value; `default` included).
    pending: BTreeMap<String, String>,
    filter: String,
    show_untested: bool,

    options: Ini,
    options_dirty: bool,

    backup_label: String,
    restore_settings_too: bool,
    confirm_restore: Option<std::path::PathBuf>,
    confirm_delete: Option<std::path::PathBuf>,

    game_dir_text: String,
    tool_output: String,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> App {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let install = Install::find();
        let config = Config::load(&install);
        let game_dir_text = install.game_dir().map(|p| p.display().to_string()).unwrap_or_default();
        App {
            settings_ini: Ini::load(&install.settings_ini()),
            options: Ini::load(&install.options_ini()),
            config,
            config_dirty: false,
            run: Arc::new(Mutex::new(Run::Idle)),
            tab: Tab::Play,
            message: None,
            settings: catalog(),
            pending: BTreeMap::new(),
            filter: String::new(),
            show_untested: false,
            options_dirty: false,
            backup_label: String::new(),
            restore_settings_too: false,
            confirm_restore: None,
            confirm_delete: None,
            game_dir_text,
            tool_output: String::new(),
            install,
        }
    }

    fn running(&self) -> bool {
        matches!(*self.run.lock().unwrap_or_else(|e| e.into_inner()), Run::Running { .. })
    }

    fn ok(&mut self, text: impl Into<String>) {
        self.message = Some((true, text.into()));
    }
    fn err(&mut self, text: impl Into<String>) {
        self.message = Some((false, text.into()));
    }

    fn save_config(&mut self) {
        match self.config.save(&self.install) {
            Ok(()) => {
                self.config_dirty = false;
                self.ok("Options du launcher enregistrées.");
            }
            Err(e) => self.err(format!("koro-launcher.ini : {e}")),
        }
    }

    fn launch(&mut self, ui: &egui::Ui, series_s: bool) {
        if self.config_dirty {
            let _ = self.config.save(&self.install);
            self.config_dirty = false;
        }
        if self.config.backup_on_launch && self.install.saves().is_dir() {
            if let Err(e) = saves::backup(&self.install, "", true) {
                self.err(format!("sauvegarde automatique ratée : {e}"));
            }
            saves::prune(&self.install, self.config.keep_backups);
        }
        let ctx = ui.ctx().clone();
        let result = launch::start(&self.install, &self.config, series_s, self.run.clone(), move || {
            ctx.request_repaint()
        });
        match result {
            Ok(()) => self.ok(format!("Jeu lancé en Xbox Series {}.", if series_s { "S" } else { "X" })),
            Err(e) => {
                *self.run.lock().unwrap_or_else(|e| e.into_inner()) = Run::Failed(e.clone());
                self.err(e);
            }
        }
    }

    fn current_value(&self, s: &Setting) -> String {
        if let Some(v) = self.pending.get(&s.key) {
            return v.clone();
        }
        self.settings_ini.get(&s.page, &s.key).unwrap_or_else(|| "default".into())
    }

    fn write_settings(&mut self) {
        let path = self.install.settings_ini();
        let mut ini = Ini::load(&path);
        if !path.exists() {
            ini = Ini::parse(
                "; Réglages du jeu (le même fichier que le menu F10). Écrit par koro-launcher.\n[picture]\n\n[untested]",
            );
        }
        for (key, value) in &self.pending {
            if let Some(s) = self.settings.iter().find(|s| &s.key == key) {
                ini.set(&s.page, key, value);
            }
        }
        match ini.save(&path) {
            Ok(()) => {
                self.settings_ini = ini;
                let n = self.pending.len();
                self.pending.clear();
                self.ok(format!("{n} réglage(s) enregistré(s) dans {}.", path.display()));
            }
            Err(e) => self.err(format!("{} : {e}", path.display())),
        }
    }

    // ---------------------------------------------------------------- tabs

    fn tab_play(&mut self, ui: &mut egui::Ui) {
        let run = self.run.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let running = matches!(run, Run::Running { .. });
        ui.add_space(8.0);
        ui.heading("Jouer");
        ui.add_space(4.0);
        match self.install.game_dir() {
            Some(dir) if dir.join(install::TITLE_EXE).is_file() => {
                ui.label(format!("Jeu : {}", dir.display()));
            }
            _ => {
                ui.colored_label(egui::Color32::from_rgb(240, 120, 80), "Dossier du jeu non configuré : va dans Outils.");
            }
        }
        ui.horizontal(|ui| {
            ui.label("Programme :");
            let exes = self.install.executables();
            egui::ComboBox::from_id_salt("exe").selected_text(&self.config.exe).show_ui(ui, |ui| {
                for e in exes {
                    if ui.selectable_value(&mut self.config.exe, e.clone(), &e).changed() {
                        self.config_dirty = true;
                    }
                }
            });
        });
        ui.add_space(12.0);
        ui.add_enabled_ui(!running, |ui| {
            ui.horizontal(|ui| {
                let big = egui::vec2(220.0, 56.0);
                let s = ui.add_sized(big, egui::Button::new(egui::RichText::new("▶  Xbox Series S").size(20.0)));
                let x = ui.add_sized(big, egui::Button::new(egui::RichText::new("▶  Xbox Series X").size(20.0)));
                if s.on_hover_text("Recommandé pour 6 à 10 Go de VRAM (ta RX 6700S).").clicked() {
                    self.config.series_s_default = true;
                    self.launch(ui, true);
                }
                if x.on_hover_text("Pour les cartes de 16 Go de VRAM ou plus.").clicked() {
                    self.config.series_s_default = false;
                    self.launch(ui, false);
                }
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.checkbox(&mut self.config.intro, "Garder la vidéo d'intro").changed() {
                self.config_dirty = true;
            }
            if ui.checkbox(&mut self.config.backup_on_launch, "Sauvegarder mes saves avant chaque lancement").changed() {
                self.config_dirty = true;
            }
        });
        ui.add_space(12.0);
        ui.separator();
        match run {
            Run::Idle => {
                ui.label("Le jeu n'est pas lancé.");
            }
            Run::Running { pid, series_s, started } => {
                let m = started.elapsed().as_secs() / 60;
                ui.colored_label(
                    egui::Color32::from_rgb(120, 220, 120),
                    format!("En cours : Series {} (pid {pid}), depuis {m} min.", if series_s { "S" } else { "X" }),
                );
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(5));
            }
            Run::Ended { code, minutes } => {
                let text = match code {
                    Some(0) => format!("Le jeu s'est fermé normalement après {minutes} min."),
                    Some(78) => "Exit 78 : la carte utilisée n'a pas de ray tracing. Vérifie le mode GPU (pas Éco) et le chargeur.".into(),
                    Some(c) => format!("Le jeu s'est arrêté avec le code {c} après {minutes} min. Regarde play.log."),
                    None => "Le jeu s'est arrêté.".into(),
                };
                ui.label(text);
            }
            Run::Failed(e) => {
                ui.colored_label(egui::Color32::from_rgb(240, 120, 80), e);
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Ouvrir play.log").clicked() {
                install::open(&self.install.play_log());
            }
            if ui.button("Ouvrir le dossier Larp").clicked() {
                install::open(&self.install.root);
            }
        });
    }

    fn tab_settings(&mut self, ui: &mut egui::Ui) {
        let running = self.running();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.heading("Réglages du jeu");
            ui.weak("(le même fichier que le menu F10)");
        });
        if running {
            ui.colored_label(
                egui::Color32::from_rgb(240, 180, 80),
                "Le jeu tourne : change les réglages dans F10, ou ferme le jeu avant d'enregistrer ici.",
            );
        }
        ui.horizontal(|ui| {
            ui.label("Chercher :");
            ui.text_edit_singleline(&mut self.filter);
            ui.checkbox(&mut self.show_untested, "Afficher les réglages avancés (non testés)");
        });
        ui.horizontal(|ui| {
            if ui.button("Preset G14 d'Enzo").on_hover_text(
                "Piétons et trafic 50 %, détail des objets 0.5, FSR équilibré, MVFG x3, flou de mouvement désactivé.",
            ).clicked() {
                for (k, v) in PRESET_G14 {
                    self.pending.insert((*k).to_string(), (*v).to_string());
                }
            }
            if ui.button("Tout remettre par défaut").clicked() {
                for s in &self.settings {
                    self.pending.insert(s.key.clone(), "default".into());
                }
            }
            ui.add_enabled_ui(!self.pending.is_empty() && !running, |ui| {
                if ui.button(format!("Enregistrer ({})", self.pending.len())).clicked() {
                    self.write_settings();
                }
            });
            if ui.add_enabled(!self.pending.is_empty(), egui::Button::new("Annuler")).clicked() {
                self.pending.clear();
            }
            if ui.button("Recharger").clicked() {
                self.settings_ini = Ini::load(&self.install.settings_ini());
                self.pending.clear();
            }
        });
        ui.separator();
        let filter = self.filter.to_lowercase();
        let rows: Vec<Setting> = self
            .settings
            .iter()
            .filter(|s| self.show_untested || s.page == "picture")
            .filter(|s| {
                filter.is_empty()
                    || s.key.contains(&filter)
                    || s.label.to_lowercase().contains(&filter)
                    || french(&s.key).is_some_and(|f| f.to_lowercase().contains(&filter))
            })
            .cloned()
            .collect();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Grid::new("settings").num_columns(3).striped(true).spacing([16.0, 6.0]).show(ui, |ui| {
                for s in rows {
                    let current = self.current_value(&s);
                    let changed = self.pending.contains_key(&s.key);
                    let name = french(&s.key).unwrap_or(&s.label);
                    let mut text = egui::RichText::new(name);
                    if changed {
                        text = text.color(egui::Color32::from_rgb(120, 200, 255));
                    }
                    let mut about = s.about.clone();
                    if let Some(env) = &s.env {
                        about.push_str(&format!("\n\n(La variable {env} gagne sur ce réglage si elle est définie.)"));
                    }
                    ui.label(text).on_hover_text(&about);
                    let mut value = current.clone();
                    let default_text = match &s.default {
                        Some(d) => format!("défaut ({d})"),
                        None => "défaut (celui du jeu)".into(),
                    };
                    let shown = if value == "default" { default_text.clone() } else { value.clone() };
                    egui::ComboBox::from_id_salt(&s.key).width(220.0).selected_text(shown).show_ui(ui, |ui| {
                        ui.selectable_value(&mut value, "default".to_string(), &default_text);
                        if !s.choices.contains(&current) && current != "default" {
                            ui.selectable_value(&mut value, current.clone(), &current);
                        }
                        for c in &s.choices {
                            ui.selectable_value(&mut value, c.clone(), c);
                        }
                    });
                    if value != current {
                        self.pending.insert(s.key.clone(), value);
                    }
                    ui.weak(if s.page == "picture" { "" } else { "non testé" });
                    ui.end_row();
                }
            });
        });
    }

    fn tab_koro(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.heading("Options koro");
        ui.label("Appliquées à chaque lancement depuis ce launcher. « défaut » = le comportement de ton build.");
        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Grid::new("switches").num_columns(3).striped(true).spacing([16.0, 6.0]).show(ui, |ui| {
                for (i, sw) in SWITCHES.iter().enumerate() {
                    ui.label(sw.label).on_hover_text(format!("{}\n\n{}", sw.about, sw.name));
                    let value = &mut self.config.switches[i].1;
                    let default_text = format!("défaut ({})", sw.default);
                    let shown = if value == "default" { default_text.clone() } else { value.clone() };
                    egui::ComboBox::from_id_salt(sw.name).width(200.0).selected_text(shown).show_ui(ui, |ui| {
                        if ui.selectable_value(value, "default".to_string(), &default_text).changed() {
                            self.config_dirty = true;
                        }
                        for v in sw.values {
                            if ui.selectable_value(value, (*v).to_string(), *v).changed() {
                                self.config_dirty = true;
                            }
                        }
                    });
                    ui.weak(sw.name);
                    ui.end_row();
                }
                ui.label("Priorité du processus du jeu").on_hover_text("La priorité Windows de larp.exe (jamais « temps réel »).");
                let label = |p: &str| match p {
                    "high" => "haute",
                    "above" => "supérieure à la normale",
                    _ => "normale",
                };
                egui::ComboBox::from_id_salt("priority").width(200.0).selected_text(label(&self.config.priority)).show_ui(ui, |ui| {
                    for p in ["normal", "above", "high"] {
                        if ui.selectable_value(&mut self.config.priority, p.to_string(), label(p)).changed() {
                            self.config_dirty = true;
                        }
                    }
                });
                ui.weak("");
                ui.end_row();
            });

            ui.add_space(10.0);
            ui.separator();
            ui.label(egui::RichText::new("options.ini").strong());
            let mut opt_row = |ui: &mut egui::Ui, key: &str, label: &str, values: &[&str], about: &str| {
                let mut value = self.options.get("", key).unwrap_or_else(|| "default".into());
                let before = value.clone();
                ui.horizontal(|ui| {
                    ui.label(label).on_hover_text(about);
                    egui::ComboBox::from_id_salt(format!("opt_{key}")).selected_text(&value).show_ui(ui, |ui| {
                        if !values.contains(&before.as_str()) {
                            ui.selectable_value(&mut value, before.clone(), &before);
                        }
                        for v in values {
                            ui.selectable_value(&mut value, (*v).to_string(), *v);
                        }
                    });
                });
                if value != before {
                    self.options.set("", key, &value);
                    self.options_dirty = true;
                }
            };
            opt_row(ui, "frame_rate", "Images/s visées par le jeu", &["30", "40", "60"], "Le jeu d'origine vise 30.");
            opt_row(
                ui,
                "stream_budget",
                "Budget de streaming (Mo)",
                &["default", "2000", "2500", "3000", "3500", "4000"],
                "Mémoire du jeu pour les textures streamées. Pas en dessous de ~2500 sur 8 Go.",
            );
            opt_row(ui, "fsr_fg_version", "Version de la génération FSR", &["default", "3.1"], "default = la plus récente du pilote.");
            if ui.add_enabled(self.options_dirty, egui::Button::new("Enregistrer options.ini")).clicked() {
                match self.options.save(&self.install.options_ini()) {
                    Ok(()) => {
                        self.options_dirty = false;
                        self.ok("options.ini enregistré.");
                    }
                    Err(e) => self.err(format!("options.ini : {e}")),
                }
            }

            ui.add_space(10.0);
            ui.separator();
            ui.label(egui::RichText::new("Variables en plus").strong())
                .on_hover_text("Une par ligne, NOM=valeur. Les lignes qui commencent par # sont ignorées.");
            if ui
                .add(egui::TextEdit::multiline(&mut self.config.custom_env).desired_rows(4).desired_width(f32::INFINITY).code_editor())
                .changed()
            {
                self.config_dirty = true;
            }
            ui.add_space(6.0);
            if ui.add_enabled(self.config_dirty, egui::Button::new("Enregistrer les options koro")).clicked() {
                self.save_config();
            }
        });
    }

    fn tab_saves(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.heading("Sauvegardes");
        ui.label(format!("Dossier des saves : {}", self.install.saves().display()));
        ui.horizontal(|ui| {
            ui.label("Nom (optionnel) :");
            ui.text_edit_singleline(&mut self.backup_label);
            if ui.button("Sauvegarder maintenant").clicked() {
                let label = std::mem::take(&mut self.backup_label);
                match saves::backup(&self.install, &label, false) {
                    Ok(p) => self.ok(format!("Sauvegarde créée : {}", p.display())),
                    Err(e) => self.err(e),
                }
            }
            if ui.button("Ouvrir le dossier des saves").clicked() {
                install::open(&self.install.saves());
            }
            if ui.button("Ouvrir les sauvegardes").clicked() {
                let _ = std::fs::create_dir_all(self.install.backups());
                install::open(&self.install.backups());
            }
        });
        ui.horizontal(|ui| {
            ui.label("Sauvegardes automatiques gardées :");
            let mut keep = self.config.keep_backups as u32;
            if ui.add(egui::DragValue::new(&mut keep).range(1..=50)).changed() {
                self.config.keep_backups = keep as usize;
                self.config_dirty = true;
            }
            ui.checkbox(&mut self.restore_settings_too, "Restaurer aussi les réglages (settings.ini)");
        });
        ui.separator();
        let running = self.running();
        let backups = saves::list(&self.install);
        egui::ScrollArea::vertical().id_salt("backups").max_height(260.0).show(ui, |ui| {
            if backups.is_empty() {
                ui.weak("Aucune sauvegarde pour l'instant.");
            }
            egui::Grid::new("backup_grid").num_columns(4).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                for b in &backups {
                    ui.label(if b.auto { format!("{} (auto)", b.name.trim_start_matches("auto_")) } else { b.name.clone() });
                    ui.weak(install::size_text(b.bytes));
                    if ui.add_enabled(!running, egui::Button::new("Restaurer")).clicked() {
                        self.confirm_restore = Some(b.path.clone());
                    }
                    if ui.button("Supprimer").clicked() {
                        self.confirm_delete = Some(b.path.clone());
                    }
                    ui.end_row();
                }
            });
        });
        ui.separator();
        ui.label(egui::RichText::new("Saves actuelles").strong());
        let current = saves::current(&self.install);
        egui::ScrollArea::vertical().id_salt("current").show(ui, |ui| {
            if current.is_empty() {
                ui.weak("Pas encore de saves (lance le jeu une fois).");
            }
            for (name, bytes, modified) in current {
                ui.horizontal(|ui| {
                    ui.label(name);
                    ui.weak(format!("{}  ·  {modified}", install::size_text(bytes)));
                });
            }
        });
    }

    fn tab_tools(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.heading("Outils");
        ui.label("Dossier du jeu (celui qui contient game_scarlett_master.exe) :");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.game_dir_text).desired_width(420.0));
            #[cfg(windows)]
            if ui.button("Parcourir…").clicked()
                && let Some(dir) = rfd::FileDialog::new().pick_folder()
            {
                self.game_dir_text = dir.display().to_string();
            }
            if ui.button("Valider").clicked() {
                let dir = std::path::PathBuf::from(self.game_dir_text.trim().trim_matches('"'));
                match self.install.set_game_dir(&dir) {
                    Ok(()) => self.ok("Dossier du jeu enregistré dans game-dir.txt."),
                    Err(e) => self.err(e),
                }
            }
        });
        ui.add_space(8.0);
        let exe = self.install.bin().join(&self.config.exe);
        if let Ok(meta) = std::fs::metadata(&exe) {
            let modified = meta
                .modified()
                .ok()
                .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%d/%m/%Y %H:%M").to_string())
                .unwrap_or_default();
            ui.label(format!("{} : {}, du {modified}", self.config.exe, install::size_text(meta.len())));
        }
        ui.label(format!(
            "Cache des shaders : {}",
            install::size_text(install::dir_size(&self.install.cache()))
        ));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Réglages conseillés (larp recommend)").clicked() {
                self.tool_output = launch::larp_command(&self.install, &self.config, &["recommend"]);
            }
            if ui.button("Créer le zip des logs").clicked() {
                self.tool_output = launch::larp_command(&self.install, &self.config, &["zip-logs"]);
            }
            if ui.button("Rapport de démarrage").clicked() {
                self.tool_output = launch::larp_command(&self.install, &self.config, &["startup-report"]);
            }
            if ui.button("Dossier des logs").clicked() {
                let _ = std::fs::create_dir_all(self.install.logs());
                install::open(&self.install.logs());
            }
        });
        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.tool_output.as_str())
                    .code_editor()
                    .desired_width(f32::INFINITY),
            );
        });
    }

    fn dialogs(&mut self, ui: &mut egui::Ui) {
        if let Some(path) = self.confirm_restore.clone() {
            let mut close = false;
            egui::Modal::new(egui::Id::unique("restore")).show(ui.ctx(), |ui| {
                ui.heading("Restaurer cette sauvegarde ?");
                ui.label(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                ui.label("Tes saves actuelles sont d'abord sauvegardées, puis mises de côté (saves.old-…).");
                ui.horizontal(|ui| {
                    if ui.button("Restaurer").clicked() {
                        match saves::restore(&self.install, &path, self.restore_settings_too) {
                            Ok(()) => {
                                self.settings_ini = Ini::load(&self.install.settings_ini());
                                self.ok("Sauvegarde restaurée.");
                            }
                            Err(e) => self.err(format!("Restauration ratée : {e}")),
                        }
                        close = true;
                    }
                    if ui.button("Annuler").clicked() {
                        close = true;
                    }
                });
            });
            if close {
                self.confirm_restore = None;
            }
        }
        if let Some(path) = self.confirm_delete.clone() {
            let mut close = false;
            egui::Modal::new(egui::Id::unique("delete")).show(ui.ctx(), |ui| {
                ui.heading("Supprimer cette sauvegarde ?");
                ui.label(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                ui.label("Elle sera supprimée définitivement.");
                ui.horizontal(|ui| {
                    if ui.button("Supprimer").clicked() {
                        match std::fs::remove_file(&path) {
                            Ok(()) => self.ok("Sauvegarde supprimée."),
                            Err(e) => self.err(e.to_string()),
                        }
                        close = true;
                    }
                    if ui.button("Annuler").clicked() {
                        close = true;
                    }
                });
            });
            if close {
                self.confirm_delete = None;
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("tabs").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("koro-launcher").size(18.0).strong());
                ui.add_space(16.0);
                for (tab, name) in [
                    (Tab::Play, "Jouer"),
                    (Tab::Settings, "Réglages du jeu"),
                    (Tab::Koro, "Options koro"),
                    (Tab::Saves, "Sauvegardes"),
                    (Tab::Tools, "Outils"),
                ] {
                    ui.selectable_value(&mut self.tab, tab, name);
                }
            });
            ui.add_space(4.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                match &self.message {
                    Some((true, m)) => {
                        ui.colored_label(egui::Color32::from_rgb(120, 220, 120), m);
                    }
                    Some((false, m)) => {
                        ui.colored_label(egui::Color32::from_rgb(240, 120, 80), m);
                    }
                    None => {
                        ui.weak(self.install.root.display().to_string());
                    }
                }
                if self.config_dirty {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Enregistrer les options").clicked() {
                            self.save_config();
                        }
                    });
                }
            });
        });
        egui::CentralPanel::default().show(ui, |ui| match self.tab {
            Tab::Play => self.tab_play(ui),
            Tab::Settings => self.tab_settings(ui),
            Tab::Koro => self.tab_koro(ui),
            Tab::Saves => self.tab_saves(ui),
            Tab::Tools => self.tab_tools(ui),
        });
        self.dialogs(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.config_dirty {
            let _ = self.config.save(&self.install);
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("koro-launcher")
            .with_inner_size([960.0, 680.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native("koro-launcher", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_reads_and_the_preset_uses_its_choices() {
        let all = catalog();
        assert!(all.len() > 100);
        for (key, value) in PRESET_G14 {
            let s = all.iter().find(|s| s.key == *key).unwrap_or_else(|| panic!("{key}"));
            assert!(s.choices.iter().any(|c| c == value), "{key} = {value}");
        }
    }
}
