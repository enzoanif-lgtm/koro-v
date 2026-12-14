//! The launcher's own settings (`koro-launcher.ini` beside it) and the koro
//! switches it can set at each launch.

use crate::ini::Ini;
use crate::install::Install;

/// One environment switch offered in the "Options koro" tab.
pub struct Switch {
    pub name: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    /// Values offered besides `default` (leaving the variable unset).
    pub values: &'static [&'static str],
    /// What `default` means, shown beside it.
    pub default: &'static str,
}

pub const SWITCHES: &[Switch] = &[
    Switch {
        name: "LARP_COALESCE_SENDS",
        label: "Envois GPU groupés",
        about: "Les petits envois de LarpCity partent avec la soumission de la frame (moins d'appels au pilote AMD).",
        values: &["0"],
        default: "activé",
    },
    Switch {
        name: "LARP_SEND_AS_PREPARED",
        label: "sendprep (soumission en groupes)",
        about: "Le GPU commence pendant que le CPU prépare la suite. report = mesure sans rien changer.",
        values: &["0", "report"],
        default: "activé",
    },
    Switch {
        name: "LARP_PLACE_MOVE",
        label: "placeline (retour en VRAM)",
        about: "Remet en VRAM les données débordées en RAM quand il y a de la place.",
        values: &["0"],
        default: "activé",
    },
    Switch {
        name: "LARP_RT_FAST_TRACE",
        label: "Ray tracing rapide",
        about: "Structures de ray tracing construites pour un tracé rapide. all = aussi les objets statiques (peut faire des trous dans les ombres).",
        values: &["all", "0"],
        default: "structures du haut",
    },
    Switch {
        name: "LARP_AUDIO_ASYNC",
        label: "Audio sur threads dédiés",
        about: "La radio et la musique (Opus) sont décodées à part, plus sur le thread du jeu.",
        values: &["0"],
        default: "activé",
    },
    Switch {
        name: "LARP_AUDIO_LOCK",
        label: "Mémoire audio verrouillée",
        about: "L'audio du jeu reste en RAM (1 Go max) : pas de grésillement quand beaucoup de sons démarrent.",
        values: &["0"],
        default: "activé",
    },
    Switch {
        name: "LARP_XMA_PRIORITY",
        label: "Priorité du décodeur XMA",
        about: "Par défaut : priorité maximale + classe Windows « Pro Audio ». Un nombre de -2 à 2 la remplace.",
        values: &["2", "1", "0"],
        default: "critique + Pro Audio",
    },
    Switch {
        name: "LARP_KEPT_MIPS_MB",
        label: "Textures gardées en VRAM (Mo)",
        about: "Plus bas = moins de VRAM, textures rechargées un peu plus souvent.",
        values: &["128", "256", "512"],
        default: "VRAM / 24",
    },
    Switch {
        name: "LARP_PIPELINE_BLOBS_MEMORY_MB",
        label: "Shaders compilés gardés en RAM (Mo)",
        about: "Plus haut = moins de relectures disque, plus de RAM.",
        values: &["256", "1024", "2048"],
        default: "1024",
    },
    Switch {
        name: "LARP_DSTORAGE_WORKERS",
        label: "Threads de décompression",
        about: "Moins de threads = plus de CPU pour le reste (audio), textures un peu plus lentes à charger en roulant.",
        values: &["2", "3", "4", "6"],
        default: "4 (PC 16 Go)",
    },
    Switch {
        name: "LARP_WAIT_SPIN_US",
        label: "Attente active (µs)",
        about: "Astuce de joueurs LarpCity contre les micro-freezes.",
        values: &["10", "50"],
        default: "aucune",
    },
    Switch {
        name: "LARP_HDR",
        label: "Sortie HDR10",
        about: "Image HDR sur un écran qui la gère.",
        values: &["1"],
        default: "désactivé",
    },
];

pub struct Config {
    /// The executable in `bin\` that is started.
    pub exe: String,
    pub intro: bool,
    /// `normal`, `above` or `high`.
    pub priority: String,
    pub backup_on_launch: bool,
    pub keep_backups: usize,
    /// Each switch's value (`default`: unset).
    pub switches: Vec<(String, String)>,
    /// `NAME=value` lines of the user's own.
    pub custom_env: String,
    /// The console the big "Jouer" button starts as: Series S (else X).
    pub series_s_default: bool,
}

impl Config {
    pub fn load(install: &Install) -> Config {
        let ini = Ini::load(&install.launcher_ini());
        let get = |k: &str| ini.get("launcher", k);
        let exes = install.executables();
        let exe = get("exe").filter(|e| exes.iter().any(|x| x.eq_ignore_ascii_case(e))).unwrap_or_else(|| {
            exes.first().cloned().unwrap_or_else(|| "larp.exe".into())
        });
        let switches = SWITCHES
            .iter()
            .map(|s| (s.name.to_string(), ini.get("switches", &s.name.to_ascii_lowercase()).unwrap_or_else(|| "default".into())))
            .collect();
        let custom_env = std::fs::read_to_string(install.root.join("koro-launcher.env")).unwrap_or_default();
        Config {
            exe,
            intro: get("intro").is_some_and(|v| v == "1"),
            priority: get("priority").unwrap_or_else(|| "normal".into()),
            backup_on_launch: get("backup_on_launch").is_none_or(|v| v != "0"),
            keep_backups: get("keep_backups").and_then(|v| v.parse().ok()).unwrap_or(10),
            switches,
            custom_env,
            series_s_default: get("series").is_none_or(|v| v != "x"),
        }
    }

    pub fn save(&self, install: &Install) -> std::io::Result<()> {
        let path = install.launcher_ini();
        let mut ini = Ini::load(&path);
        if !path.exists() {
            ini = Ini::parse("; koro-launcher : ses propres réglages (le jeu ne lit pas ce fichier).");
        }
        ini.set("launcher", "exe", &self.exe);
        ini.set("launcher", "intro", if self.intro { "1" } else { "0" });
        ini.set("launcher", "priority", &self.priority);
        ini.set("launcher", "backup_on_launch", if self.backup_on_launch { "1" } else { "0" });
        ini.set("launcher", "keep_backups", &self.keep_backups.to_string());
        ini.set("launcher", "series", if self.series_s_default { "s" } else { "x" });
        for (name, value) in &self.switches {
            ini.set("switches", &name.to_ascii_lowercase(), value);
        }
        ini.save(&path)?;
        std::fs::write(install.root.join("koro-launcher.env"), &self.custom_env)
    }
}
