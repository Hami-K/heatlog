//! Sentences in the app and reports have been printed with runs of spaces
//! in the middle more than once: a hand-wrapped string literal that lost
//! its `\` continuation. Nothing else catches it, because the text is
//! valid; it just reads badly on screen.

use std::path::Path;

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Two words of a sentence with four or more spaces between them: a
/// lowercase letter or a comma before, a lowercase letter after, or a
/// full stop followed by any letter. Aligned columns ("CPU temp:     47")
/// and tool output ("InstallLocation    REG_SZ") do not match.
fn has_gap(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len()).any(|i| {
        let run = chars[i + 1..].iter().take_while(|c| **c == ' ').count();
        let after = chars.get(i + 1 + run);
        run >= 4
            && match chars[i] {
                '.' => after.is_some_and(|c| c.is_alphabetic()),
                c if c.is_lowercase() || ",;".contains(c) => {
                    after.is_some_and(|c| c.is_lowercase())
                }
                _ => false,
            }
    })
}

#[test]
fn no_string_literal_has_a_run_of_spaces_mid_sentence() {
    let mut files = Vec::new();
    rust_files(
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")),
        &mut files,
    );
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for (n, line) in text.lines().enumerate() {
            // Inside quotes only: alignment in code is fine.
            if line.split('"').skip(1).step_by(2).any(has_gap) {
                found.push(format!("{}:{}", file.display(), n + 1));
            }
        }
    }
    assert!(found.is_empty(), "stray spaces in: {found:#?}");
}

#[test]
fn the_check_itself_spots_a_gap() {
    assert!(has_gap("they are          already"));
    assert!(has_gap("a sentence.     Then another"));
    assert!(!has_gap("one space, and   three"));
    assert!(!has_gap("CPU temp:     unavailable"));
    assert!(!has_gap("    InstallLocation    REG_SZ    C:"));
}
