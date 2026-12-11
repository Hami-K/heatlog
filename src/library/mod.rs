//! The games installed on this PC, found by reading the launchers' own
//! records: files and registry values they keep locally. Read-only and
//! offline; no launcher is started, asked or written to, and no game's
//! process is ever opened.

mod launchers;
pub mod saved;

use std::path::{Path, PathBuf};

pub use launchers::detect;

/// The library as shown: detected games with what was saved applied.
pub fn games() -> Vec<Game> {
    saved::load().apply(detect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launcher {
    Steam,
    Epic,
    Ubisoft,
    Ea,
    Gog,
    Xbox,
    BattleNet,
    /// Added by hand, from its program's name.
    Added,
}

impl Launcher {
    pub fn name(self) -> &'static str {
        match self {
            Launcher::Steam => "Steam",
            Launcher::Epic => "Epic Games",
            Launcher::Ubisoft => "Ubisoft Connect",
            Launcher::Ea => "EA app",
            Launcher::Gog => "GOG Galaxy",
            Launcher::Xbox => "Xbox",
            Launcher::BattleNet => "Battle.net",
            Launcher::Added => "Added by you",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub name: String,
    pub launcher: Launcher,
    /// The game's install folder.
    pub dir: PathBuf,
    /// The program the game runs as (a file name, as Your games lists it),
    /// or None until it is known: confirmed when the game is first seen
    /// running, or picked by the user.
    pub exe: Option<String>,
}

/// Games whose launcher names a bootstrapper or launcher rather than the
/// program that actually runs, keyed by install folder name (the same
/// under every launcher that sells the game).
const KNOWN: &[(&str, &str)] = &[
    ("Tom Clancy's Rainbow Six Siege", "RainbowSix.exe"),
    ("Fortnite", "FortniteClient-Win64-Shipping.exe"),
    ("GTAVEnhanced", "GTA5_Enhanced.exe"),
    ("Grand Theft Auto V Enhanced", "GTA5_Enhanced.exe"),
    ("Grand Theft Auto V", "GTA5.exe"),
    ("GTAV", "GTA5.exe"),
    ("Counter-Strike Global Offensive", "cs2.exe"),
    ("Apex Legends", "r5apex_dx12.exe"),
    ("Call of Duty", "cod.exe"),
];

/// Names a launcher gives that are never the game itself.
const NOT_THE_GAME: &[&str] = &[
    "PlayGTAV.exe",
    "FortniteBootstrapper.exe",
    "RainbowSix_BE.exe",
    "RainbowSix_Vulkan.exe",
    "Launcher.exe",
    "EasyAntiCheat_EOS_Setup.exe",
    "start_protected_game.exe",
];

/// The program a game runs as: the known one for its folder, else the
/// launcher's own answer unless that is a bootstrapper.
fn real_exe(dir: &Path, offered: Option<&str>) -> Option<String> {
    let folder = dir.file_name()?.to_string_lossy();
    if let Some((_, exe)) = KNOWN.iter().find(|(f, _)| f.eq_ignore_ascii_case(&folder)) {
        return Some(exe.to_string());
    }
    let offered = Path::new(offered?)
        .file_name()?
        .to_string_lossy()
        .into_owned();
    let bad = NOT_THE_GAME
        .iter()
        .any(|n| n.eq_ignore_ascii_case(&offered))
        || !offered.to_ascii_lowercase().ends_with(".exe")
        || crate::sensors::presentmon::not_a_game(&offered);
    (!bad).then_some(offered)
}

/// Whether a program seen running belongs to this game: its name is a file
/// somewhere in the game's folder. Only names and files on disk are
/// compared; the running game is never opened.
pub fn owns(game: &Game, running: &str) -> bool {
    !crate::sensors::presentmon::not_a_game(running) && find_file(&game.dir, running, 4).is_some()
}

/// The programs in a game's folder that could be the game, for asking the
/// user when heatlog can't tell: installers, uninstallers, crash
/// reporters and launchers left out.
pub fn candidates(game: &Game) -> Vec<String> {
    const NOT: &[&str] = &[
        "unins",
        "setup",
        "crash",
        "redist",
        "vcredist",
        "dxsetup",
        "report",
        "helper",
        "install",
        "anticheat",
        "elevate",
    ];
    let mut found = Vec::new();
    collect_exes(&game.dir, 3, &mut found);
    found.retain(|n| {
        let lower = n.to_ascii_lowercase();
        !NOT.iter().any(|x| lower.contains(x))
            && !NOT_THE_GAME.iter().any(|x| x.eq_ignore_ascii_case(n))
            && !crate::sensors::presentmon::not_a_game(n)
    });
    found.sort_by_key(|n| n.to_lowercase());
    found.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    found
}

fn collect_exes(dir: &Path, depth: u32, out: &mut Vec<String>) {
    if dir.as_os_str().is_empty() {
        return;
    }
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() && depth > 0 => collect_exes(&e.path(), depth - 1, out),
            Ok(t) if t.is_file() => {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.to_ascii_lowercase().ends_with(".exe") {
                    out.push(name);
                }
            }
            _ => {}
        }
    }
}

/// Where the game's program is on disk: Windows keys per-program settings
/// by full path. None for a game added by hand, which has no folder.
pub fn exe_path(game: &Game) -> Option<PathBuf> {
    find_file(&game.dir, game.exe.as_deref()?, 4)
}

fn find_file(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    if dir.as_os_str().is_empty() {
        return None;
    }
    std::fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let path = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => (depth > 0)
                .then(|| find_file(&path, name, depth - 1))
                .flatten(),
            Ok(_) => e
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(name)
                .then_some(path),
            Err(_) => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lists what this PC's launchers report. Reads files and the registry
    /// only: `cargo test -- --ignored --nocapture lists_this_pcs_games`.
    #[test]
    #[ignore]
    fn lists_this_pcs_games() {
        for g in detect() {
            if g.exe.is_none() {
                println!("  candidates: {:?}", candidates(&g));
            }
            println!(
                "{:<16} {:<40} {:?}  {}",
                g.launcher.name(),
                g.name,
                g.exe,
                g.dir.display()
            );
        }
    }

    #[test]
    fn a_bootstrapper_is_never_taken_for_the_game() {
        let siege = Path::new(r"C:\Games\Tom Clancy's Rainbow Six Siege");
        assert_eq!(
            real_exe(siege, Some("RainbowSix_BE.exe")).unwrap(),
            "RainbowSix.exe"
        );
        let fortnite = Path::new(r"D:\Epic Games\Fortnite");
        assert_eq!(
            real_exe(
                fortnite,
                Some("FortniteGame/Binaries/Win64/FortniteBootstrapper.exe")
            )
            .unwrap(),
            "FortniteClient-Win64-Shipping.exe"
        );
        // Unknown game: the launcher's answer, unless it is a launcher.
        let other = Path::new(r"C:\Games\The Escapists 2");
        assert_eq!(
            real_exe(other, Some("TheEscapists2.exe")).unwrap(),
            "TheEscapists2.exe"
        );
        assert!(real_exe(other, Some("Launcher.exe")).is_none());
        assert!(real_exe(other, None).is_none());
    }

    #[test]
    fn a_running_program_belongs_to_the_game_whose_folder_holds_it() {
        let dir = std::env::temp_dir().join(format!("heatlog-owns-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("bin").join("x64")).unwrap();
        std::fs::write(dir.join("bin").join("x64").join("Game.exe"), b"").unwrap();
        let game = Game {
            name: "Game".into(),
            launcher: Launcher::Steam,
            dir: dir.clone(),
            exe: None,
        };
        assert!(owns(&game, "game.exe"));
        assert!(!owns(&game, "Other.exe"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
