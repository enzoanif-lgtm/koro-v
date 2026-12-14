//! A line-keeping ini editor: `key = value` lines under `[section]` headers,
//! `;` or `#` comments. Changing a value rewrites its one line and keeps every
//! other line (comments included), as larp's own settings file does.

use std::path::Path;

#[derive(Clone, Default)]
pub struct Ini {
    lines: Vec<String>,
}

/// A line's key and value (without its inline comment), if it is `key = value`.
fn key_value(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with(';') || t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    let (k, v) = t.split_once('=')?;
    let v = v.trim();
    let v = if let Some(rest) = v.strip_prefix('"') {
        rest.rsplit_once('"').map_or(v, |(inner, _)| inner)
    } else {
        v.split([';', '#']).next().unwrap_or("").trim()
    };
    Some((k.trim().to_ascii_lowercase(), v.to_string()))
}

fn section_of(line: &str) -> Option<String> {
    let t = line.trim();
    t.strip_prefix('[')
        .and_then(|r| r.split_once(']'))
        .map(|(s, _)| s.trim().to_ascii_lowercase())
}

impl Ini {
    pub fn load(path: &Path) -> Ini {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        Ini::parse(&text)
    }

    pub fn parse(text: &str) -> Ini {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        Ini { lines: text.lines().map(str::to_owned).collect() }
    }

    pub fn text(&self) -> String {
        let mut out = self.lines.join("\r\n");
        out.push_str("\r\n");
        out
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.text())
    }

    /// The value of `key` in `section` (`""` for the lines before any header).
    pub fn get(&self, section: &str, key: &str) -> Option<String> {
        let mut current = String::new();
        for line in &self.lines {
            if let Some(s) = section_of(line) {
                current = s;
            } else if current == section
                && let Some((k, v)) = key_value(line)
                && k == key
            {
                return Some(v);
            }
        }
        None
    }

    /// Sets `key` in `section`: its line is replaced, or a line is added at
    /// the end of the section (made if it is missing).
    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        let needs_quotes = value.contains([';', '#']) || value != value.trim();
        let value = if needs_quotes { format!("\"{value}\"") } else { value.to_string() };
        let new_line = format!("{key} = {value}");
        let mut current = String::new();
        let mut last_in_section: Option<usize> = None;
        let mut header_at: Option<usize> = if section.is_empty() { Some(0) } else { None };
        for (i, line) in self.lines.iter().enumerate() {
            if let Some(s) = section_of(line) {
                current = s;
                if current == section {
                    header_at = Some(i);
                    last_in_section = Some(i);
                }
                continue;
            }
            if current == section {
                if let Some((k, _)) = key_value(line)
                    && k == key
                {
                    self.lines[i] = new_line;
                    return;
                }
                if !line.trim().is_empty() {
                    last_in_section = Some(i);
                }
            }
        }
        match (header_at, last_in_section) {
            (_, Some(i)) => self.lines.insert(i + 1, new_line),
            (Some(_), None) => self.lines.insert(0, new_line),
            (None, _) => {
                if self.lines.last().is_some_and(|l| !l.trim().is_empty()) {
                    self.lines.push(String::new());
                }
                self.lines.push(format!("[{section}]"));
                self.lines.push(new_line);
            }
        }
    }

    /// Takes `key`'s line out of `section`, if it has one.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn remove(&mut self, section: &str, key: &str) {
        let mut current = String::new();
        let mut at = None;
        for (i, line) in self.lines.iter().enumerate() {
            if let Some(s) = section_of(line) {
                current = s;
            } else if current == section
                && let Some((k, _)) = key_value(line)
                && k == key
            {
                at = Some(i);
                break;
            }
        }
        if let Some(i) = at {
            self.lines.remove(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_lines_and_replaces_values() {
        let mut ini = Ini::parse("; top\n[picture]\ncrowd_density = 100% ; note\n\n[untested]\ngrass_lod = 1\n");
        assert_eq!(ini.get("picture", "crowd_density").as_deref(), Some("100%"));
        ini.set("picture", "crowd_density", "50%");
        ini.set("picture", "traffic_density", "40%");
        ini.set("untested", "object_detail_distance", "0.5");
        ini.set("koro", "x", "1");
        let text = ini.text();
        assert!(text.starts_with("; top\r\n[picture]\r\ncrowd_density = 50%\r\ntraffic_density = 40%\r\n"));
        assert!(text.contains("grass_lod = 1\r\nobject_detail_distance = 0.5"));
        assert!(text.ends_with("[koro]\r\nx = 1\r\n"));
        ini.remove("picture", "traffic_density");
        assert_eq!(ini.get("picture", "traffic_density"), None);
    }

    #[test]
    fn top_level_keys() {
        let mut ini = Ini::parse("; options\nframe_rate = 60\n");
        assert_eq!(ini.get("", "frame_rate").as_deref(), Some("60"));
        ini.set("", "frame_rate", "30");
        assert_eq!(ini.get("", "frame_rate").as_deref(), Some("30"));
        ini.set("", "stream_budget", "3000");
        assert_eq!(ini.get("", "stream_budget").as_deref(), Some("3000"));
    }
}
