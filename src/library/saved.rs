//! What the user and heatlog have learned about the games, on top of what
//! the launchers report: games added by hand, ones hidden as not games,
//! and programs confirmed by seeing the game run. Kept in library.json.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{Game, Launcher};

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    /// Install folders of detected entries that are not games.
    #[serde(default)]
    pub hidden: Vec<PathBuf>,
    /// Games added by hand, by their program's name.
    #[serde(default)]
    pub added: Vec<Added>,
    /// A detected game's folder and the program seen running from it.
    #[serde(default)]
    pub confirmed: Vec<(PathBuf, String)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Added {
    pub name: String,
    pub exe: String,
}

fn path() -> Result<PathBuf> {
    Ok(crate::config::data_dir()?.join("library.json"))
}

/// A missing or unreadable file is an empty library, never an error:
/// detection still works without it.
pub fn load() -> Saved {
    path()
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(saved: &Saved) -> Result<()> {
    let path = path()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(saved)?)?;
    Ok(())
}

fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

impl Saved {
    /// The detected games with what is saved applied: confirmed programs
    /// filled in, hidden ones left out, and hand-added ones at the end.
    pub fn apply(&self, detected: Vec<Game>) -> Vec<Game> {
        let mut games: Vec<Game> = detected
            .into_iter()
            .filter(|g| !self.hidden.iter().any(|h| same(h, &g.dir)))
            .map(|mut g| {
                if let Some((_, exe)) = self.confirmed.iter().find(|(d, _)| same(d, &g.dir)) {
                    g.exe = Some(exe.clone());
                }
                g
            })
            .collect();
        for a in &self.added {
            let known = games.iter().any(|g| {
                g.exe
                    .as_deref()
                    .is_some_and(|e| e.eq_ignore_ascii_case(&a.exe))
            });
            if !known {
                games.push(Game {
                    name: a.name.clone(),
                    launcher: Launcher::Added,
                    dir: PathBuf::new(),
                    exe: Some(a.exe.clone()),
                });
            }
        }
        games
    }

    /// The detected games the user hid.
    pub fn hidden_of(&self, detected: &[Game]) -> Vec<Game> {
        detected
            .iter()
            .filter(|g| self.hidden.iter().any(|h| same(h, &g.dir)))
            .cloned()
            .collect()
    }

    /// Shows a hidden game again, however many times it was hidden.
    pub fn unhide(&mut self, dir: &Path) {
        self.hidden.retain(|h| !same(h, dir));
    }

    /// The user's answer to "which program is the game?".
    pub fn choose(&mut self, dir: &Path, exe: &str) {
        self.confirmed.retain(|(d, _)| !same(d, dir));
        self.confirmed.push((dir.to_path_buf(), exe.to_string()));
    }

    /// Records the program a game was seen running as, for each game in
    /// `games` whose program was not known and whose folder holds `running`.
    /// True when anything was learned.
    pub fn learn(&mut self, games: &[Game], running: &str) -> bool {
        let mut learned = false;
        for g in games.iter().filter(|g| g.exe.is_none()) {
            if super::owns(g, running) {
                self.choose(&g.dir, running);
                learned = true;
            }
        }
        learned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(name: &str, dir: &Path, exe: Option<&str>) -> Game {
        Game {
            name: name.into(),
            launcher: Launcher::Steam,
            dir: dir.to_path_buf(),
            exe: exe.map(str::to_string),
        }
    }

    #[test]
    fn hidden_confirmed_and_added_games_are_applied() {
        let dir = std::env::temp_dir().join(format!("heatlog-saved-{}", std::process::id()));
        let racing = dir.join("assettocorsa");
        std::fs::create_dir_all(&racing).unwrap();
        std::fs::write(racing.join("acs.exe"), b"").unwrap();
        let tool = dir.join("SomeTool");
        let detected = vec![
            game("Assetto Corsa", &racing, None),
            game("Tool", &tool, None),
        ];

        let mut saved = Saved {
            hidden: vec![tool.clone()],
            added: vec![Added {
                name: "GTA IV".into(),
                exe: "GTAIV.exe".into(),
            }],
            ..Default::default()
        };
        // Seen running: its program is in the game's folder, so it is the game's.
        assert!(!saved.learn(&detected, "chrome.exe"));
        assert!(saved.learn(&detected, "acs.exe"));

        assert_eq!(saved.hidden_of(&detected), [detected[1].clone()]);
        let games = saved.apply(detected);
        let names: Vec<(&str, Option<&str>, Launcher)> = games
            .iter()
            .map(|g| (g.name.as_str(), g.exe.as_deref(), g.launcher))
            .collect();
        assert_eq!(
            names,
            [
                ("Assetto Corsa", Some("acs.exe"), Launcher::Steam),
                ("GTA IV", Some("GTAIV.exe"), Launcher::Added),
            ]
        );

        // Hidden twice by a double click, shown again by one Unhide.
        saved.hidden.push(tool.clone());
        saved.unhide(&tool);
        assert!(saved.hidden.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
