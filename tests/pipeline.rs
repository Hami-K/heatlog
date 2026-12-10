//! End to end: recorded sessions through the whole pipeline - load,
//! analyse, verdict, slowdowns, causes, patterns, and the text and HTML
//! reports - compared against the expected output in tests/fixtures/expected.
//!
//! After a deliberate change to the output, regenerate the expected files
//! with `UPDATE_EXPECTED=1 cargo test --test pipeline` and review the diff.
//! No hardware is needed: everything comes from the files.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use heatlog::report::{self, causes, html, patterns, slowdowns};
use heatlog::session;

/// desktop.jsonl is a real recording; the siege-* sessions are synthetic
/// (see make_fixtures.py).
const FIXTURES: [&str; 5] = [
    "desktop",
    "siege-hot-1",
    "siege-hot-2",
    "siege-hot-3",
    "siege-cool",
];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.jsonl"))
}

fn visits() -> Vec<patterns::Visit> {
    FIXTURES
        .iter()
        .filter_map(|name| {
            let s = session::read(&fixture(name)).unwrap();
            let summary = report::analyze(&s).unwrap();
            patterns::visit_of(&s, &summary, &slowdowns::find(&s, &summary))
        })
        .collect()
}

/// Times print in the machine's own time zone; the expected files hold a
/// placeholder so they pass in any zone.
fn zone_free(text: &str, started: &chrono::DateTime<chrono::Local>) -> String {
    let mut text = text.replace("\r\n", "\n");
    for format in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
        text = text.replace(&started.format(format).to_string(), "<started>");
    }
    text
}

fn check(file: &str, actual: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/expected")
        .join(file);
    if std::env::var_os("UPDATE_EXPECTED").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{} is missing: run with UPDATE_EXPECTED=1", path.display()))
        .replace("\r\n", "\n");
    if expected != actual {
        let line = expected
            .lines()
            .zip(actual.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(expected.lines().count().min(actual.lines().count()));
        panic!(
            "{file} differs from the expected output at line {}:\n  expected: {:?}\n  actual:   {:?}",
            line + 1,
            expected.lines().nth(line),
            actual.lines().nth(line)
        );
    }
}

/// Everything a report says about one session, as text.
fn whole_report(name: &str, visits: &[patterns::Visit]) -> (String, String) {
    let s = session::read(&fixture(name)).unwrap();
    let summary = report::analyze(&s).unwrap();
    let pattern = summary
        .game
        .as_deref()
        .and_then(|game| patterns::pattern(visits, game, "Rainbow Six"));
    let (class, verdict) = report::verdict(&summary);
    let mut out = format!("verdict [{class}] {verdict}\n");
    for d in slowdowns::find(&s, &summary) {
        writeln!(
            out,
            "slowdown {}..{} ({} s) {:?} {:?} power_limited={} worst_at={}",
            d.start_secs,
            d.end_secs,
            d.seconds,
            d.source,
            d.first_reason,
            d.power_limited,
            d.worst_at_secs
        )
        .unwrap();
    }
    writeln!(out, "pattern {pattern:?}\n").unwrap();
    out.push_str(&report::text(&summary));
    out.push_str(&report::causes_text(&causes::causes(&s, &summary)));
    let page = html::render(&s, &summary, pattern.as_deref()).unwrap();
    (
        zone_free(&out, &summary.started),
        zone_free(&page, &summary.started),
    )
}

#[test]
fn every_fixture_reports_as_expected() {
    let visits = visits();
    for name in FIXTURES {
        let (text, page) = whole_report(name, &visits);
        check(&format!("{name}.txt"), &text);
        check(&format!("{name}.html"), &page);
    }
}

#[test]
fn the_fixtures_tell_the_story_they_were_made_for() {
    // Guards the expected files themselves: an update that quietly turned
    // a hot session clean would otherwise be accepted as the new truth.
    let visits = visits();
    let (hot, _) = whole_report("siege-hot-2", &visits);
    assert!(hot.starts_with("verdict [bad]"), "{hot}");
    assert!(hot.contains("slowdown "), "{hot}");
    assert!(
        hot.contains("Windows Defender") || hot.contains("MsMpEng"),
        "{hot}"
    );
    let (cool, _) = whole_report("siege-cool", &visits);
    assert!(cool.starts_with("verdict [good]"), "{cool}");
    assert!(!cool.contains("slowdown "), "{cool}");
    let (desktop, _) = whole_report("desktop", &visits);
    assert!(desktop.starts_with("verdict [na]"), "{desktop}");
    // Four Siege sessions, three hot: a pattern, said once.
    assert!(
        hot.contains("In 3 of your last 4 Rainbow Six sessions the GPU slowed down"),
        "{hot}"
    );
}

/// A session file can come from anyone - shared to ask "why does my game
/// stutter?" - and the exported report runs script, so nothing a session
/// names may turn into markup.
#[test]
fn a_hostile_session_cannot_put_markup_in_the_exported_report() {
    let evil = "<img src=x onerror=alert(1)>";
    let mut s = session::read(&fixture("siege-hot-1")).unwrap();
    s.meta.cpu_name = evil.into();
    s.meta.gpu_name = Some(evil.into());
    s.meta.cpu_temp_source = Some(evil.into());
    s.meta.game = Some(evil.into());
    let summary = report::analyze(&s).unwrap();
    let page = html::render(&s, &summary, Some(evil)).unwrap();
    assert!(!page.contains("<img"), "{page}");
    assert!(page.contains("&lt;img src=x onerror=alert(1)&gt;"));
}
