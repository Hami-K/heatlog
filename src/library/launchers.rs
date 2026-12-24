//! One reader per launcher. Each parser takes text, so it is tested on
//! samples; the thin functions around them only find and read the files.

use std::path::{Path, PathBuf};

use super::{real_exe, Game, Launcher};

/// Every game the launchers on this PC list as installed, each once.
pub fn detect() -> Vec<Game> {
    let uninstall = uninstall_entries();
    let mut games: Vec<Game> = Vec::new();
    for game in steam()
        .into_iter()
        .chain(epic())
        .chain(gog())
        .chain(xbox())
        .chain(from_uninstall(&uninstall))
    {
        // The same folder twice (an EA game bought on Steam registers with
        // both): the first, more specific record wins.
        let key = folder_key(&game.dir);
        if game.dir.is_dir() && !games.iter().any(|g| folder_key(&g.dir) == key) {
            games.push(game);
        }
    }
    // An uninstall entry often names the game's own program as its icon.
    for game in games.iter_mut().filter(|g| g.exe.is_none()) {
        game.exe = uninstall
            .iter()
            .filter(|e| {
                e.location
                    .as_ref()
                    .is_some_and(|l| folder_key(l) == folder_key(&game.dir))
            })
            .find_map(|e| real_exe(&game.dir, e.icon.as_deref()));
    }
    games.sort_by_key(|g| g.name.to_lowercase());
    games
}

fn folder_key(dir: &Path) -> String {
    dir.to_string_lossy().trim_end_matches('\\').to_lowercase()
}

// ---------------------------------------------------------------- Steam

/// Every quoted string in a Valve KeyValues (.vdf/.acf) file, in order,
/// with its escapes undone. Keys and values alternate inside a block,
/// which is all these lookups need.
fn vdf_strings(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut s = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => s.extend(chars.next()),
                c => s.push(c),
            }
        }
        out.push(s);
    }
    out
}

fn vdf_values<'a>(strings: &'a [String], key: &str) -> impl Iterator<Item = &'a str> + 'a {
    let key = key.to_string();
    strings
        .windows(2)
        .filter(move |w| w[0].eq_ignore_ascii_case(&key))
        .map(|w| w[1].as_str())
}

/// Steamworks redistributables and Proton-style tools are not games.
const STEAM_TOOLS: &[&str] = &["228980", "1070560", "1391110", "1628350", "1493710"];

fn steam_app(acf: &str, library: &Path) -> Option<Game> {
    let s = vdf_strings(acf);
    let id = vdf_values(&s, "appid").next()?;
    let name = vdf_values(&s, "name").next()?;
    let dir = vdf_values(&s, "installdir").next()?;
    if STEAM_TOOLS.contains(&id) || name.contains("Redistributable") {
        return None;
    }
    let dir = library.join("steamapps").join("common").join(dir);
    Some(Game {
        name: name.to_string(),
        launcher: Launcher::Steam,
        exe: real_exe(&dir, None),
        dir,
    })
}

fn steam() -> Vec<Game> {
    let Some(root) =
        crate::update::reg_value(r"HKLM\SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath")
    else {
        return Vec::new();
    };
    let folders = std::fs::read_to_string(Path::new(&root).join(r"steamapps\libraryfolders.vdf"))
        .unwrap_or_default();
    let strings = vdf_strings(&folders);
    let mut libraries: Vec<PathBuf> = vdf_values(&strings, "path").map(PathBuf::from).collect();
    if libraries.is_empty() {
        libraries.push(PathBuf::from(&root));
    }
    libraries
        .iter()
        .flat_map(|lib| {
            std::fs::read_dir(lib.join("steamapps"))
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    n.starts_with("appmanifest_") && n.ends_with(".acf")
                })
                .filter_map(|e| std::fs::read_to_string(e.path()).ok())
                .filter_map(|acf| steam_app(&acf, lib))
                .collect::<Vec<_>>()
        })
        .collect()
}

// ---------------------------------------------------------------- Epic

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicItem {
    display_name: String,
    install_location: PathBuf,
    #[serde(default)]
    launch_executable: Option<String>,
    #[serde(default)]
    app_categories: Vec<String>,
    #[serde(default, rename = "bIsIncompleteInstall")]
    incomplete: bool,
}

fn epic_item(json: &str) -> Option<Game> {
    let item: EpicItem = serde_json::from_str(json).ok()?;
    if item.incomplete || !item.app_categories.iter().any(|c| c == "games") {
        return None;
    }
    Some(Game {
        exe: real_exe(&item.install_location, item.launch_executable.as_deref()),
        name: item.display_name,
        launcher: Launcher::Epic,
        dir: item.install_location,
    })
}

fn epic() -> Vec<Game> {
    let dir = Path::new(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("item"))
        })
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|json| epic_item(&json))
        .collect()
}

// ---------------------------------------------------------------- registry

/// One registry key from `reg query /s` and its string values.
#[derive(Debug, Default)]
struct RegKey {
    path: String,
    values: Vec<(String, String)>,
}

impl RegKey {
    fn get(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    }
}

/// reg prints each key's full path, then its values as
/// "    Name    REG_SZ    value".
fn parse_reg(output: &str) -> Vec<RegKey> {
    let mut keys: Vec<RegKey> = Vec::new();
    for line in output.lines() {
        if line.starts_with("HKEY_") {
            keys.push(RegKey {
                path: line.trim().to_string(),
                ..Default::default()
            });
        } else if let (Some(key), Some(rest)) = (keys.last_mut(), line.strip_prefix("    ")) {
            let mut parts = rest.splitn(3, "    ");
            if let (Some(name), Some(kind), Some(value)) =
                (parts.next(), parts.next(), parts.next())
            {
                if kind.starts_with("REG_") {
                    key.values
                        .push((name.to_string(), value.trim().to_string()));
                }
            }
        }
    }
    keys
}

fn reg_tree(key: &str) -> Vec<RegKey> {
    crate::update::reg(&["query", key, "/s"])
        .map(|out| parse_reg(&out))
        .unwrap_or_default()
}

fn gog() -> Vec<Game> {
    gog_games(&reg_tree(r"HKLM\SOFTWARE\WOW6432Node\GOG.com\Games"))
}

fn gog_games(keys: &[RegKey]) -> Vec<Game> {
    keys.iter()
        .filter_map(|k| {
            let dir = PathBuf::from(k.get("path")?);
            Some(Game {
                name: k.get("gameName")?.to_string(),
                launcher: Launcher::Gog,
                exe: real_exe(&dir, k.get("exe")),
                dir,
            })
        })
        .collect()
}

/// An installed program as Windows' "Installed apps" lists it.
#[derive(Debug)]
struct Uninstall {
    name: String,
    publisher: String,
    location: Option<PathBuf>,
    /// Usually the program itself, sometimes with ",0" after it.
    icon: Option<String>,
    key: String,
}

fn uninstall_entries() -> Vec<Uninstall> {
    [
        r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall",
    ]
    .iter()
    .flat_map(|k| uninstall_from(&reg_tree(k)))
    .collect()
}

fn uninstall_from(keys: &[RegKey]) -> Vec<Uninstall> {
    keys.iter()
        .filter_map(|k| {
            Some(Uninstall {
                name: k.get("DisplayName")?.to_string(),
                publisher: k.get("Publisher").unwrap_or_default().to_string(),
                location: k
                    .get("InstallLocation")
                    .map(|l| PathBuf::from(l.trim_matches('"'))),
                icon: k.get("DisplayIcon").map(|i| {
                    let i = i.trim_matches('"');
                    i.rsplit_once(',')
                        .filter(|(_, n)| n.trim().parse::<i32>().is_ok())
                        .map_or(i, |(p, _)| p)
                        .trim_matches('"')
                        .to_string()
                }),
                key: k.path.rsplit('\\').next().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

/// Ubisoft Connect, EA app and Battle.net games, from the entries their
/// installers leave in "Installed apps". The launchers themselves and
/// their helpers are left out.
fn from_uninstall(entries: &[Uninstall]) -> Vec<Game> {
    entries
        .iter()
        .filter_map(|e| {
            let launcher = if e.key.starts_with("Uplay Install ") {
                Launcher::Ubisoft
            } else if e.publisher.starts_with("Electronic Arts") {
                Launcher::Ea
            } else if e.publisher.starts_with("Blizzard Entertainment") {
                Launcher::BattleNet
            } else {
                return None;
            };
            let launcher_itself = ["EA app", "Origin", "Battle.net", "Ubisoft Connect"]
                .iter()
                .any(|n| e.name.starts_with(n));
            let dir = e.location.clone()?;
            (!launcher_itself).then(|| Game {
                name: e.name.clone(),
                launcher,
                exe: real_exe(&dir, e.icon.as_deref()),
                dir,
            })
        })
        .collect()
}

// ---------------------------------------------------------------- Xbox

/// An attribute of the first `tag` element, read without an XML parser:
/// the config files are simple and written by tools.
fn xml_attr(xml: &str, tag: &str, name: &str) -> Option<String> {
    let start = xml.find(&format!("<{tag}"))?;
    let rest = &xml[start..];
    let rest = &rest[rest.find(&format!("{name}=\""))? + name.len() + 2..];
    Some(rest[..rest.find('"')?].to_string())
}

/// The name and program in a game's MicrosoftGame.config.
fn xbox_config(xml: &str, dir: &Path) -> Option<Game> {
    let attr = |tag: &str, name: &str| xml_attr(xml, tag, name);
    let name = attr("ShellVisuals", "DefaultDisplayName")?;
    // Localised names point into resources; the folder name reads better.
    let name = match name.starts_with("ms-resource:") {
        true => dir.parent()?.file_name()?.to_string_lossy().into_owned(),
        false => name,
    };
    Some(Game {
        exe: real_exe(dir, attr("Executable", "Name").as_deref()),
        name,
        launcher: Launcher::Xbox,
        dir: dir.to_path_buf(),
    })
}

/// The square logo an Xbox game's MicrosoftGame.config names.
pub(crate) fn xbox_logo(dir: &Path) -> Option<PathBuf> {
    let xml = std::fs::read_to_string(dir.join("MicrosoftGame.config")).ok()?;
    [
        "Square150x150Logo",
        "Square480x480Logo",
        "Square44x44Logo",
        "StoreLogo",
    ]
    .iter()
    .filter_map(|name| xml_attr(&xml, "ShellVisuals", name))
    .map(|file| dir.join(file))
    .find(|path| path.is_file())
}

/// The icon Steam keeps for a game it installed, from the app ID in the
/// manifest beside the game's folder.
pub(crate) fn steam_icon(dir: &Path) -> Option<PathBuf> {
    let steamapps = dir.parent()?.parent()?;
    let id = steam_id(steamapps, &dir.file_name()?.to_string_lossy())?;
    let root = crate::update::reg_value(r"HKLM\SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath")?;
    icon_in_cache(&Path::new(&root).join(r"appcache\librarycache"), &id)
}

fn steam_id(steamapps: &Path, installdir: &str) -> Option<String> {
    std::fs::read_dir(steamapps)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("appmanifest_"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .find_map(|acf| {
            let s = vdf_strings(&acf);
            let dir = vdf_values(&s, "installdir").next()?;
            dir.eq_ignore_ascii_case(installdir)
                .then(|| vdf_values(&s, "appid").next().map(str::to_string))?
        })
}

/// Older Steam keeps `<id>_icon.jpg`; newer keeps a folder per game with
/// the icon named by its hash, beside the larger pictures.
fn icon_in_cache(cache: &Path, id: &str) -> Option<PathBuf> {
    let old = cache.join(format!("{id}_icon.jpg"));
    if old.is_file() {
        return Some(old);
    }
    std::fs::read_dir(cache.join(id))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg"))
                && stem.len() == 40
                && stem.chars().all(|c| c.is_ascii_hexdigit())
        })
}

fn xbox() -> Vec<Game> {
    ('C'..='Z')
        .map(|d| PathBuf::from(format!(r"{d}:\XboxGames")))
        .filter(|p| p.is_dir())
        .flat_map(|root| std::fs::read_dir(root).into_iter().flatten().flatten())
        .filter_map(|e| {
            let content = e.path().join("Content");
            let xml = std::fs::read_to_string(content.join("MicrosoftGame.config")).ok()?;
            xbox_config(&xml, &content)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_and_xbox_pictures_are_found_on_disk() {
        let root = std::env::temp_dir().join(format!("heatlog-art-{}", std::process::id()));
        let steamapps = root.join("steamapps");
        let cache = root.join("librarycache");
        std::fs::create_dir_all(steamapps.join(r"common\Hades")).unwrap();
        std::fs::create_dir_all(cache.join("1145360")).unwrap();
        std::fs::write(
            steamapps.join("appmanifest_1145360.acf"),
            "\"AppState\" { \"appid\" \"1145360\" \"installdir\" \"Hades\" }",
        )
        .unwrap();
        assert_eq!(steam_id(&steamapps, "hades").as_deref(), Some("1145360"));
        assert_eq!(steam_id(&steamapps, "Celeste"), None);

        // The new layout: the hash-named picture, not header.jpg.
        let hash = "624745d333ac54aedb1ee911013e2edb7722550e";
        for file in ["header.jpg", &format!("{hash}.jpg")] {
            std::fs::write(cache.join("1145360").join(file), b"").unwrap();
        }
        let icon = icon_in_cache(&cache, "1145360").unwrap();
        assert_eq!(icon.file_stem().unwrap().to_string_lossy(), hash);
        // The old layout wins when it is there.
        std::fs::write(cache.join("1145360_icon.jpg"), b"").unwrap();
        assert!(icon_in_cache(&cache, "1145360")
            .unwrap()
            .ends_with("1145360_icon.jpg"));

        let content = root.join("Content");
        std::fs::create_dir_all(content.join("Assets")).unwrap();
        std::fs::write(
            content.join("MicrosoftGame.config"),
            r#"<Game><ShellVisuals DefaultDisplayName="X" Square150x150Logo="Assets\Missing.png" Square44x44Logo="Assets\Small.png"/></Game>"#,
        )
        .unwrap();
        // A named logo that is not on disk is skipped for the next one.
        assert_eq!(xbox_logo(&content), None);
        std::fs::write(content.join(r"Assets\Small.png"), b"").unwrap();
        assert!(xbox_logo(&content).unwrap().ends_with(r"Assets\Small.png"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn steam_manifests_give_name_and_folder() {
        let acf = r#""AppState"
{
	"appid"		"359550"
	"name"		"Tom Clancy's Rainbow Six Siege"
	"installdir"		"Tom Clancy's Rainbow Six Siege"
}"#;
        let game = steam_app(acf, Path::new(r"D:\SteamLibrary")).unwrap();
        assert_eq!(game.name, "Tom Clancy's Rainbow Six Siege");
        assert_eq!(
            game.dir,
            Path::new(r"D:\SteamLibrary\steamapps\common\Tom Clancy's Rainbow Six Siege")
        );
        assert_eq!(game.exe.as_deref(), Some("RainbowSix.exe"));
        let redist = acf.replace("359550", "228980");
        assert!(steam_app(&redist, Path::new("D:\\")).is_none());

        let folders = r#""libraryfolders" { "0" { "path" "C:\\Program Files (x86)\\Steam" } "1" { "path" "D:\\SteamLibrary" } }"#;
        let s = vdf_strings(folders);
        let paths: Vec<&str> = vdf_values(&s, "path").collect();
        assert_eq!(paths, [r"C:\Program Files (x86)\Steam", r"D:\SteamLibrary"]);
    }

    #[test]
    fn epic_manifests_skip_apps_and_unfinished_installs() {
        let item = |cats: &str, incomplete: bool| {
            format!(
                r#"{{"DisplayName":"Fortnite","InstallLocation":"D:\\Epic Games\\Fortnite",
                "LaunchExecutable":"FortniteGame/Binaries/Win64/FortniteBootstrapper.exe",
                "AppCategories":[{cats}],"bIsIncompleteInstall":{incomplete}}}"#
            )
        };
        let game = epic_item(&item(r#""games","applications""#, false)).unwrap();
        assert_eq!(
            game.exe.as_deref(),
            Some("FortniteClient-Win64-Shipping.exe")
        );
        assert!(epic_item(&item(r#""applications""#, false)).is_none());
        assert!(epic_item(&item(r#""games""#, true)).is_none());
    }

    #[test]
    fn uninstall_entries_find_ubisoft_and_ea_games_but_not_the_launchers() {
        let out = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\...\\Uninstall\\Uplay Install 635\r\n    DisplayName    REG_SZ    Tom Clancy's Rainbow Six Siege\r\n    InstallLocation    REG_SZ    C:\\Games\\Tom Clancy's Rainbow Six Siege\r\n\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\...\\Uninstall\\{CC38}\r\n    DisplayName    REG_SZ    FC 26\r\n    Publisher    REG_SZ    Electronic Arts\r\n    DisplayIcon    REG_SZ    \"D:\\Games\\FC 26\\FC 26\\FC26.exe\",0\r\n    InstallLocation    REG_SZ    D:\\Games\\FC 26\r\n\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\...\\Uninstall\\WIC\r\n    DisplayName    REG_SZ    EA app\r\n    Publisher    REG_SZ    Electronic Arts\r\n    InstallLocation    REG_SZ    C:\\EA\r\n";
        let games = from_uninstall(&uninstall_from(&parse_reg(out)));
        let found: Vec<(&str, Launcher, Option<&str>)> = games
            .iter()
            .map(|g| (g.name.as_str(), g.launcher, g.exe.as_deref()))
            .collect();
        assert_eq!(
            found,
            [
                (
                    "Tom Clancy's Rainbow Six Siege",
                    Launcher::Ubisoft,
                    Some("RainbowSix.exe")
                ),
                ("FC 26", Launcher::Ea, Some("FC26.exe")),
            ]
        );
    }

    #[test]
    fn gog_and_xbox_records_name_their_programs() {
        let out = r"HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node\GOG.com\Games\1207658924
    exe    REG_SZ    C:\GOG Games\Witcher 3\bin\x64\witcher3.exe
    gameName    REG_SZ    The Witcher 3
    path    REG_SZ    C:\GOG Games\Witcher 3
";
        let games = gog_games(&parse_reg(out));
        assert_eq!(games[0].name, "The Witcher 3");
        assert_eq!(games[0].exe.as_deref(), Some("witcher3.exe"));

        let xml = r#"<Game><Executable Name="Forza.exe" Id="Game"/><ShellVisuals DefaultDisplayName="Forza Horizon 5"/></Game>"#;
        let game = xbox_config(xml, Path::new(r"C:\XboxGames\Forza Horizon 5\Content")).unwrap();
        assert_eq!(
            (game.name.as_str(), game.exe.as_deref()),
            ("Forza Horizon 5", Some("Forza.exe"))
        );
    }
}
