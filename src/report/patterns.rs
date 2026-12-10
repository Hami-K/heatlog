//! What keeps happening in one game across recordings, e.g. "In 4 of
//! your last 5 Siege sessions the GPU slowed down after about 20 minutes".
//! Said only when enough recent sessions agree.

use std::path::Path;

use chrono::{DateTime, Local};

use super::slowdowns::{Slowdown, Source};
use super::Summary;
use crate::session::Session;

/// The last this many sessions of a game are looked at.
pub const LOOK_AT: usize = 5;
/// Fewer sessions than this say nothing.
pub const AT_LEAST: usize = 3;
/// Shorter sessions are left out: too short to slow down in.
pub const MIN_SECS: u64 = 5 * 60;

/// One recording, as much of it as a pattern needs.
#[derive(Clone, Debug)]
pub struct Visit {
    pub game: String,
    pub started: DateTime<Local>,
    pub duration_secs: u64,
    /// Whether the session could show slowdowns at all (verdict not "na").
    pub checked: bool,
    /// When the GPU and the CPU first slowed down, in seconds from the start.
    pub gpu_first: Option<u64>,
    pub cpu_first: Option<u64>,
}

impl Visit {
    pub fn new(
        game: String,
        started: DateTime<Local>,
        duration_secs: u64,
        checked: bool,
        slowdowns: &[Slowdown],
    ) -> Self {
        let first = |gpu: bool| {
            slowdowns
                .iter()
                .filter(|s| (s.source == Source::Gpu) == gpu)
                .map(|s| s.start_secs)
                .min()
        };
        Visit {
            game,
            started,
            duration_secs,
            checked,
            gpu_first: first(true),
            cpu_first: first(false),
        }
    }
}

/// The recording as a visit, when it was of a game.
pub fn visit_of(session: &Session, summary: &Summary, slowdowns: &[Slowdown]) -> Option<Visit> {
    Some(Visit::new(
        session.meta.game.clone()?,
        summary.started,
        summary.duration_secs,
        super::verdict(summary).0 != "na",
        slowdowns,
    ))
}

/// Every game recording in `dir`, read in full: for the command line,
/// which asks once.
pub fn visits_in(dir: &Path) -> Vec<Visit> {
    let files = crate::session::list_files(dir).unwrap_or_default();
    files
        .iter()
        // Peek first: desktop sessions are skipped without a full read.
        .filter(|f| crate::session::peek(f).is_ok_and(|p| p.meta.game.is_some()))
        .filter_map(|f| {
            let session = crate::session::read(f).ok()?;
            let summary = super::analyze(&session).ok()?;
            let slowdowns = super::slowdowns::find(&session, &summary);
            visit_of(&session, &summary, &slowdowns)
        })
        .collect()
}

/// The pattern for `game`, if its recent sessions show one.
pub fn pattern(visits: &[Visit], game: &str, title: &str) -> Option<String> {
    let mut recent: Vec<&Visit> = visits
        .iter()
        .filter(|v| v.game.eq_ignore_ascii_case(game) && v.checked && v.duration_secs >= MIN_SECS)
        .collect();
    recent.sort_by_key(|v| std::cmp::Reverse(v.started));
    recent.truncate(LOOK_AT);
    let n = recent.len();
    if n < AT_LEAST {
        return None;
    }
    for (part, first) in [
        (
            "GPU",
            recent
                .iter()
                .filter_map(|v| v.gpu_first)
                .collect::<Vec<_>>(),
        ),
        ("CPU", recent.iter().filter_map(|v| v.cpu_first).collect()),
    ] {
        // Most of them, and never fewer than three.
        if first.len() >= AT_LEAST && first.len() * 2 > n {
            let lead = match first.len() == n {
                true => format!("In all {n} of your last {title} sessions"),
                false => format!("In {} of your last {n} {title} sessions", first.len()),
            };
            return Some(format!(
                "{lead} the {part} slowed down after {}.",
                about(median(first))
            ));
        }
    }
    recent
        .iter()
        .all(|v| v.gpu_first.is_none() && v.cpu_first.is_none())
        .then(|| format!("None of your last {n} {title} sessions slowed down."))
}

fn median(mut v: Vec<u64>) -> u64 {
    v.sort_unstable();
    v[v.len() / 2]
}

/// "about 20 minutes", rounded the way a person would say it.
pub fn about(secs: u64) -> String {
    let min = (secs + 30) / 60;
    match min {
        0 | 1 => "about a minute".to_string(),
        m if m < 10 => format!("about {m} minutes"),
        m => format!("about {} minutes", (m + 2) / 5 * 5),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn visit(day: u32, gpu: Option<u64>, cpu: Option<u64>) -> Visit {
        Visit {
            game: "RainbowSix.exe".into(),
            started: Local.with_ymd_and_hms(2026, 11, day + 1, 20, 0, 0).unwrap(),
            duration_secs: 3600,
            checked: true,
            gpu_first: gpu,
            cpu_first: cpu,
        }
    }

    #[test]
    fn a_pattern_needs_most_of_the_recent_sessions_to_agree() {
        let mut v = vec![
            visit(1, Some(1180), None),
            visit(2, Some(1260), None),
            visit(3, None, None),
            visit(4, Some(1300), None),
            visit(5, Some(1150), None),
        ];
        assert_eq!(
            pattern(&v, "rainbowsix.exe", "Siege").as_deref(),
            Some("In 4 of your last 5 Siege sessions the GPU slowed down after about 20 minutes.")
        );

        // Only the last five count: an older quiet one changes nothing,
        // a newer one does.
        v.push(visit(0, None, None));
        assert!(pattern(&v, "RainbowSix.exe", "Siege")
            .unwrap()
            .starts_with("In 4 of"));
        v.push(visit(6, None, None));
        v.push(visit(7, None, None));
        assert_eq!(pattern(&v, "RainbowSix.exe", "Siege"), None);

        // Too few sessions, short ones, or unchecked ones say nothing.
        let few = vec![visit(1, Some(600), None), visit(2, Some(600), None)];
        assert_eq!(pattern(&few, "RainbowSix.exe", "Siege"), None);
        let mut short = few.clone();
        short.push(Visit {
            duration_secs: 120,
            ..visit(3, Some(60), None)
        });
        assert_eq!(pattern(&short, "RainbowSix.exe", "Siege"), None);

        // Every one, and every one quiet.
        let all: Vec<Visit> = (1..4).map(|d| visit(d, None, Some(300))).collect();
        assert_eq!(
            pattern(&all, "RainbowSix.exe", "Siege").as_deref(),
            Some("In all 3 of your last Siege sessions the CPU slowed down after about 5 minutes.")
        );
        let quiet: Vec<Visit> = (1..5).map(|d| visit(d, None, None)).collect();
        assert_eq!(
            pattern(&quiet, "RainbowSix.exe", "Siege").as_deref(),
            Some("None of your last 4 Siege sessions slowed down.")
        );
    }
}
