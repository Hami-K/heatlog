//! Turning what Windows calls a game into what a person calls it, and
//! dates into short readable lines.

use chrono::{DateTime, Local};

/// "RainbowSix.exe" -> "Rainbow Six", "ForzaHorizon5.exe" -> "Forza
/// Horizon 5". No recording game means the desktop. Only spacing is
/// added: heatlog has no list of real titles, and does not invent one.
pub fn display_name(game: &str) -> String {
    let stem = game
        .strip_suffix(".exe")
        .or_else(|| game.strip_suffix(".EXE"))
        .unwrap_or(game);
    let mut out = String::new();
    let mut prev: Option<char> = None;
    // Letters since the last word break: "cs2" and "r5apex" stay whole,
    // "Horizon5" splits, because a number only starts a new word after a
    // real one.
    let mut word_len = 0;
    for c in stem.chars() {
        let c = if c == '_' || c == '-' { ' ' } else { c };
        let new_word = prev.is_some_and(|p| {
            (p.is_lowercase() && c.is_uppercase())
                || (p.is_lowercase() && c.is_ascii_digit() && word_len >= 4)
                || (p.is_ascii_digit() && c.is_uppercase())
        });
        if new_word {
            out.push(' ');
            word_len = 0;
        }
        word_len = if c == ' ' { 0 } else { word_len + 1 };
        out.push(c);
        prev = Some(c);
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.is_empty() {
        game.to_string()
    } else {
        out
    }
}

/// A hardware name without trademark marks: "Intel(R) Iris(R) Xe
/// Graphics" reads as "Intel Iris Xe Graphics" where room is short.
pub fn plain(name: &str) -> String {
    ["(R)", "(r)", "(TM)", "(tm)", "®", "™"]
        .iter()
        .fold(name.to_string(), |s, mark| s.replace(mark, ""))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The title of a recording: its game, or the desktop.
pub fn session_title(game: Option<&str>) -> String {
    game.map(display_name)
        .unwrap_or_else(|| "Desktop session".to_string())
}

/// Two letters standing in for an icon: "RS", "FH", "Ds".
pub fn initials(title: &str) -> String {
    let words: Vec<&str> = title.split_whitespace().collect();
    match words.as_slice() {
        [] => "?".to_string(),
        [one] => one.chars().take(2).collect(),
        [first, second, ..] => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
    }
}

/// "Fri, Dec 5 · 20:39".
pub fn short_date(at: &DateTime<Local>) -> String {
    at.format("%a, %b %-d · %H:%M").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_names_read_as_titles() {
        assert_eq!(display_name("RainbowSix.exe"), "Rainbow Six");
        assert_eq!(display_name("ForzaHorizon5.exe"), "Forza Horizon 5");
        assert_eq!(display_name("r5apex.exe"), "r5apex");
        assert_eq!(display_name("cs2.exe"), "cs2");
        assert_eq!(display_name("Cyberpunk2077.exe"), "Cyberpunk 2077");
        assert_eq!(display_name("GTA5.exe"), "GTA5");
        assert_eq!(display_name("eldenring_x64.EXE"), "eldenring x64");
        assert_eq!(display_name(".exe"), ".exe");
    }

    #[test]
    fn trademark_marks_are_dropped() {
        assert_eq!(
            plain("Intel(R) Iris(R) Xe Graphics"),
            "Intel Iris Xe Graphics"
        );
        assert_eq!(
            plain("13th Gen Intel(R) Core(TM) i9-13900H"),
            "13th Gen Intel Core i9-13900H"
        );
        assert_eq!(plain("NVIDIA GeForce RTX 4060"), "NVIDIA GeForce RTX 4060");
    }

    #[test]
    fn initials_take_two_words_or_two_letters() {
        assert_eq!(initials("Rainbow Six"), "RS");
        assert_eq!(initials("Desktop session"), "Ds");
        assert_eq!(initials("cs2"), "cs");
        assert_eq!(initials(""), "?");
    }
}
