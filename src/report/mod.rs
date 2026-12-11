pub mod causes;
pub mod charts;
pub mod html;
pub mod patterns;
pub mod slowdowns;

use std::collections::BTreeSet;

use anyhow::{ensure, Result};
use chrono::{DateTime, Local};

use crate::session::{Sample, Session};

/// CPU "throttling" is a heuristic (Windows exposes no direct signal):
/// a sample counts when overall usage is above `LOAD_PCT` while the fastest
/// core sits below `DROP_RATIO` of the loaded baseline clock.
const LOAD_PCT: f32 = 80.0;
const BASELINE_LOAD_PCT: f32 = 50.0;
const DROP_RATIO: f64 = 0.75;

pub struct Summary {
    pub started: DateTime<Local>,
    pub game: Option<String>,
    /// The game is one of the user's games, not just the program that
    /// was fullscreen for most of the session.
    pub game_listed: bool,
    /// Time the game was not in front, left out of the frame rate and
    /// the slowdowns.
    pub away_secs: u64,
    pub interval_secs: u64,
    pub duration_secs: u64,
    pub sample_count: usize,
    pub gpu_name: Option<String>,
    pub cpu_name: String,
    pub gpu: Option<GpuSummary>,
    /// Which interface the GPU was read through, when the session says.
    pub gpu_source: Option<String>,
    /// A second GPU's own figures, never folded into the main one's.
    pub gpu2: Option<SecondGpu>,
    pub cpu: CpuSummary,
    pub cpu_temp: Option<Series>,
    pub cpu_temp_source: Option<String>,
    pub ram_peak_mib: u64,
    pub ram_total_mib: Option<u64>,
    pub fan_rpm: Option<Series>,
    pub cooling: Cooling,
    /// Battery or mains, and Windows' power mode, including any change
    /// part-way through. None for sessions recorded before heatlog read
    /// this, or on a machine that would not say.
    pub power: Option<PowerSummary>,
    /// Frames per second, for sessions recorded with PresentMon running.
    pub fps: Option<FpsSummary>,
}

/// Frames per second over a session, for the program that presented the
/// most frames - during a game, the game.
#[derive(Debug, Clone, PartialEq)]
pub struct FpsSummary {
    pub app: String,
    pub avg_fps: f64,
    pub low1_fps: f64,
    pub stutters: u64,
}

fn analyze_fps(samples: &[Sample], away: &[bool]) -> Option<FpsSummary> {
    let in_game = || {
        samples
            .iter()
            .zip(away)
            .filter(|(_, away)| !**away)
            .filter_map(|(s, _)| s.fps.as_ref())
    };
    let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
    for fps in in_game() {
        *counts.entry(fps.app.as_str()).or_default() += 1;
    }
    let app = counts.into_iter().max_by_key(|(_, n)| *n)?.0;
    // Only that program's frames: a launcher or the desktop before the
    // game started would otherwise pull the figures around.
    let stats = crate::sensors::presentmon::stats(
        in_game()
            .filter(|f| f.app == app)
            .map(|f| f.frame_hist.as_slice()),
    )?;
    Some(FpsSummary {
        app: app.to_string(),
        avg_fps: stats.avg_fps,
        low1_fps: stats.low1_fps,
        stutters: stats.stutters,
    })
}

/// What the machine was running on during a session, and whether that
/// changed while it ran.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PowerSummary {
    /// Seconds of the session spent on battery.
    pub on_battery_secs: u64,
    /// Seconds with a power reading at all, so the figure above has
    /// something to be a share of.
    pub measured_secs: u64,
    /// Power modes seen, in the order they first appeared.
    pub modes: Vec<String>,
    /// Each change of power source: seconds into the session, and
    /// whether it moved onto battery.
    pub source_changes: Vec<(u64, bool)>,
    /// Each change of power mode: seconds into the session, and the new
    /// mode's name.
    pub mode_changes: Vec<(u64, String)>,
}

impl PowerSummary {
    /// True when the machine was on battery for the whole session.
    pub fn always_on_battery(&self) -> bool {
        self.measured_secs > 0 && self.on_battery_secs == self.measured_secs
    }

    /// The mode in force for most of the session: the first one seen,
    /// which is also the only one unless it changed.
    pub fn mode(&self) -> Option<&str> {
        self.modes.first().map(String::as_str)
    }
}

/// What the fans were doing while the hardware throttled, which is the
/// difference between "this laptop cannot cool itself" and "something is
/// holding the fans back".
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Cooling {
    /// No fan readings, or nothing throttled, so nothing to say.
    Unknown,
    /// Fans were at full and the hardware still slowed down.
    AtLimit,
    /// The hardware slowed down while the fans still had room.
    FansHeldBack,
}

pub struct Series {
    pub avg: f64,
    pub peak: f64,
    pub peak_at_secs: u64,
}

pub struct GpuSummary {
    /// Optional throughout: an integrated GPU reports load and memory but
    /// commonly no temperature, clock or power at all.
    pub temp_c: Option<Series>,
    pub core_mhz: Option<Series>,
    pub power_w: Option<Series>,
    pub util_pct: Series,
    pub mem_used_mib: Series,
    /// None when this GPU cannot report throttling. That is not the same
    /// as reporting none, and no verdict may treat it as such.
    pub throttle: Option<Vec<Throttle>>,
}

/// The integrated GPU beside a dedicated one: what little it reports.
pub struct SecondGpu {
    pub name: Option<String>,
    pub util_pct: Series,
    pub mem_used_mib: Series,
}

pub struct Throttle {
    pub reason: String,
    pub seconds: u64,
    pub episodes: usize,
    /// When the first episode began, in seconds from the start.
    pub first_at_secs: u64,
    pub longest_at_secs: u64,
}

pub struct CpuSummary {
    pub usage_pct: Series,
    pub max_core_mhz: Series,
    pub throttle: Option<CpuThrottle>,
}

pub struct CpuThrottle {
    pub baseline_mhz: u64,
    pub seconds: u64,
    pub episodes: usize,
    pub longest_at_secs: u64,
}

/// The game a session was about, and whether it is one of the user's
/// games: the one auto-record waited for, else the listed game most
/// often in front, else a program fullscreen for most of the session.
pub fn game_of(session: &Session) -> Option<(String, bool)> {
    if let Some(game) = &session.meta.game {
        return Some((game.clone(), true));
    }
    let mut listed: std::collections::BTreeMap<&str, usize> = Default::default();
    let mut other: std::collections::BTreeMap<&str, usize> = Default::default();
    for front in session.samples.iter().filter_map(|s| s.front.as_ref()) {
        let counts = if front.listed {
            &mut listed
        } else {
            &mut other
        };
        *counts.entry(front.app.as_str()).or_default() += 1;
    }
    if let Some((app, _)) = listed.into_iter().max_by_key(|(_, n)| *n) {
        return Some((app.to_string(), true));
    }
    other
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .filter(|(_, n)| n * 2 > session.samples.len())
        .map(|(app, _)| (app.to_string(), false))
}

/// For each sample, whether the session's game was not in front: the
/// user was alt-tabbed, or the game had not started yet. All false for
/// sessions that did not record what was in front, or had no game.
pub fn away_flags(session: &Session) -> Vec<bool> {
    let game = game_of(session).filter(|_| session.meta.tracks_front);
    let out: Vec<bool> = session
        .samples
        .iter()
        .map(|s| {
            game.as_ref().is_some_and(|(game, _)| {
                !s.front
                    .as_ref()
                    .is_some_and(|f| f.app.eq_ignore_ascii_case(game))
            })
        })
        .collect();
    // The front is read at the end of a sample but its frames cover the
    // second before, and a game takes another second to climb back from
    // its background frame rate: the two samples after a return are out too.
    (0..out.len())
        .map(|i| out[i.saturating_sub(2)..=i].iter().any(|a| *a))
        .collect()
}

pub fn analyze(session: &Session) -> Result<Summary> {
    let samples = &session.samples;
    ensure!(!samples.is_empty(), "session contains no samples");
    let away = away_flags(session);
    let game = game_of(session);

    let interval = session.meta.interval_secs.max(1);
    let t0 = samples[0].t_ms;
    let offsets: Vec<u64> = samples
        .iter()
        .map(|s| (s.t_ms - t0).max(0) as u64 / 1000)
        .collect();
    let duration_secs = offsets[offsets.len() - 1] + interval;

    Ok(Summary {
        started: session.meta.started,
        game_listed: game.as_ref().is_some_and(|(_, listed)| *listed),
        game: game.map(|(name, _)| name),
        away_secs: away.iter().filter(|a| **a).count() as u64 * interval,
        interval_secs: interval,
        duration_secs,
        sample_count: samples.len(),
        gpu_name: session.meta.gpu_name.clone(),
        cpu_name: session.meta.cpu_name.clone(),
        gpu: analyze_gpu(samples, &offsets, interval, &away),
        gpu_source: session.meta.gpu_source.clone(),
        gpu2: analyze_second_gpu(samples, &offsets, session.meta.gpu2_name.clone()),
        cpu: analyze_cpu(samples, &offsets, interval, &away),
        cpu_temp: series(
            samples
                .iter()
                .zip(&offsets)
                .filter_map(|(s, &t)| s.cpu_temp_c.map(|c| (t, f64::from(c)))),
        ),
        cpu_temp_source: session.meta.cpu_temp_source.clone(),
        ram_peak_mib: samples.iter().map(|s| s.ram_used_mib).max().unwrap_or(0),
        ram_total_mib: session.meta.ram_total_mib,
        fan_rpm: series(
            samples
                .iter()
                .zip(&offsets)
                .filter_map(|(s, &t)| s.fastest_fan().map(|rpm| (t, f64::from(rpm)))),
        ),
        cooling: cooling_verdict(samples),
        power: analyze_power(samples, &offsets, interval),
        fps: analyze_fps(samples, &away),
    })
}

/// Walks the samples' power readings, counting battery time and noting
/// every change, so a report can say "it was unplugged half-way through"
/// rather than just "on battery".
fn analyze_power(samples: &[Sample], offsets: &[u64], interval: u64) -> Option<PowerSummary> {
    let mut summary = PowerSummary::default();
    let mut last: Option<(bool, Option<String>)> = None;
    for (sample, &at) in samples.iter().zip(offsets) {
        let Some(power) = &sample.power else { continue };
        summary.measured_secs += interval;
        if power.on_battery {
            summary.on_battery_secs += interval;
        }
        if let Some(mode) = &power.mode {
            if !summary.modes.iter().any(|seen| seen == mode) {
                summary.modes.push(mode.clone());
            }
        }
        match &last {
            None => {}
            Some((was_on_battery, was_mode)) => {
                if *was_on_battery != power.on_battery {
                    summary.source_changes.push((at, power.on_battery));
                }
                if was_mode.as_deref() != power.mode.as_deref() {
                    if let Some(mode) = &power.mode {
                        summary.mode_changes.push((at, mode.clone()));
                    }
                }
            }
        }
        last = Some((power.on_battery, power.mode.clone()));
    }
    (summary.measured_secs > 0).then_some(summary)
}

fn analyze_gpu(
    samples: &[Sample],
    offsets: &[u64],
    interval: u64,
    away: &[bool],
) -> Option<GpuSummary> {
    let all: Vec<(u64, &crate::session::GpuSample, bool)> = samples
        .iter()
        .zip(offsets)
        .zip(away)
        .filter_map(|((s, &t), &away)| s.gpu.as_ref().map(|g| (t, g, away)))
        .collect();
    if all.is_empty() {
        return None;
    }
    let gpu: Vec<(u64, &crate::session::GpuSample)> = all.iter().map(|&(t, g, _)| (t, g)).collect();
    // Slowdowns count only while the game was in front.
    let in_game: Vec<(u64, &crate::session::GpuSample)> = all
        .iter()
        .filter(|(_, _, away)| !away)
        .map(|&(t, g, _)| (t, g))
        .collect();

    // A GPU that never reported throttling at all is a different thing
    // from one that reported none.
    let reportable = gpu.iter().any(|(_, g)| g.throttle.is_some());
    let throttle = reportable.then(|| {
        let gpu = &in_game;
        let reasons: BTreeSet<&String> = gpu
            .iter()
            .filter_map(|(_, g)| g.throttle.as_ref())
            .flatten()
            .collect();
        reasons
            .into_iter()
            .filter_map(|reason| {
                let flags: Vec<bool> = gpu
                    .iter()
                    .map(|(_, g)| {
                        g.throttle
                            .as_ref()
                            .is_some_and(|reasons| reasons.contains(reason))
                    })
                    .collect();
                let runs = episodes(&flags);
                let longest = runs.iter().max_by_key(|(_, len)| *len)?;
                Some(Throttle {
                    reason: reason.clone(),
                    seconds: flags.iter().filter(|f| **f).count() as u64 * interval,
                    episodes: runs.len(),
                    first_at_secs: gpu[runs[0].0].0,
                    longest_at_secs: gpu[longest.0].0,
                })
            })
            .collect()
    });

    Some(GpuSummary {
        temp_c: series(
            gpu.iter()
                .filter_map(|(t, g)| g.temp_c.map(|c| (*t, f64::from(c)))),
        ),
        core_mhz: series(
            gpu.iter()
                .filter_map(|(t, g)| g.core_mhz.map(|mhz| (*t, f64::from(mhz)))),
        ),
        power_w: series(gpu.iter().filter_map(|(t, g)| g.power_w.map(|w| (*t, w)))),
        util_pct: series(gpu.iter().map(|(t, g)| (*t, f64::from(g.util_pct))))?,
        mem_used_mib: series(gpu.iter().map(|(t, g)| (*t, g.memory_used_mib() as f64)))?,
        throttle,
    })
}

fn analyze_second_gpu(
    samples: &[Sample],
    offsets: &[u64],
    name: Option<String>,
) -> Option<SecondGpu> {
    let gpu: Vec<(u64, &crate::session::GpuSample)> = samples
        .iter()
        .zip(offsets)
        .filter_map(|(s, &t)| s.gpu2.as_ref().map(|g| (t, g)))
        .collect();
    Some(SecondGpu {
        name,
        util_pct: series(gpu.iter().map(|(t, g)| (*t, f64::from(g.util_pct))))?,
        mem_used_mib: series(gpu.iter().map(|(t, g)| (*t, g.memory_used_mib() as f64)))?,
    })
}

fn max_core(s: &Sample) -> u64 {
    s.cpu.per_core_mhz.iter().copied().max().unwrap_or(0)
}

/// Per-sample CPU throttle flags, shared by the text summary and the HTML
/// chart shading so the heuristic lives in one place.
/// Samples where the game was not in front (see [`away_flags`]) are
/// never flagged.
pub(crate) fn cpu_throttle_flags(samples: &[Sample], away: &[bool]) -> Option<(u64, Vec<bool>)> {
    let mut loaded_clocks: Vec<u64> = samples
        .iter()
        .filter(|s| s.cpu.usage_pct > BASELINE_LOAD_PCT)
        .map(max_core)
        .collect();
    (!loaded_clocks.is_empty()).then(|| {
        loaded_clocks.sort_unstable();
        // 90th percentile rather than max, so one boost spike doesn't set an
        // unreachable baseline.
        let baseline = loaded_clocks[(loaded_clocks.len() - 1) * 9 / 10];
        let threshold = baseline as f64 * DROP_RATIO;
        let flags = samples
            .iter()
            .enumerate()
            .map(|(i, s)| {
                s.cpu.usage_pct > LOAD_PCT
                    && (max_core(s) as f64) < threshold
                    && !away.get(i).copied().unwrap_or(false)
            })
            .collect();
        (baseline, flags)
    })
}

fn analyze_cpu(samples: &[Sample], offsets: &[u64], interval: u64, away: &[bool]) -> CpuSummary {
    let throttle = cpu_throttle_flags(samples, away).map(|(baseline, flags)| {
        let runs = episodes(&flags);
        CpuThrottle {
            baseline_mhz: baseline,
            seconds: flags.iter().filter(|f| **f).count() as u64 * interval,
            episodes: runs.len(),
            longest_at_secs: runs
                .iter()
                .max_by_key(|(_, len)| *len)
                .map(|&(start, _)| offsets[start])
                .unwrap_or(0),
        }
    });

    CpuSummary {
        usage_pct: series(
            samples
                .iter()
                .zip(offsets)
                .map(|(s, &t)| (t, f64::from(s.cpu.usage_pct))),
        )
        .unwrap_or(Series {
            avg: 0.0,
            peak: 0.0,
            peak_at_secs: 0,
        }),
        max_core_mhz: series(
            samples
                .iter()
                .zip(offsets)
                .map(|(s, &t)| (t, max_core(s) as f64)),
        )
        .unwrap_or(Series {
            avg: 0.0,
            peak: 0.0,
            peak_at_secs: 0,
        }),
        throttle,
    }
}

/// Which verdict colour the session earns. Thermal throttling is the red
/// case; power-limit throttling, estimated CPU drops, or merely running hot
/// are amber. A quiet session with too little load to check (the CPU check
/// needs sustained CPU load; the GPU check a busy GPU that reports) is grey ("na"), not green — "nothing found" is not
/// "all clear".
fn verdict_level(
    thermal_episodes: usize,
    other_episodes: usize,
    cpu_estimated: usize,
    gpu_peak_c: Option<f64>,
    load_checked: bool,
    gpu_throttle_known: bool,
) -> &'static str {
    if thermal_episodes > 0 {
        "bad"
    } else if other_episodes > 0 || cpu_estimated > 0 || gpu_peak_c.is_some_and(|p| p >= 85.0) {
        "warn"
    } else if !gpu_throttle_known {
        // The GPU cannot say whether it slowed down, so neither can we.
        "na"
    } else if load_checked {
        "good"
    } else {
        "na"
    }
}

/// Plain-language session verdict: a level ("good", "warn", "bad", "na")
/// and one or two sentences, shared by the HTML report and the GUI.
pub fn verdict(s: &Summary) -> (&'static str, String) {
    let (class, lines) = verdict_lines(s);
    (class, lines.join(" "))
}

/// The verdict sentence by sentence, the headline first, for a display
/// that sets the headline apart from the explanation.
pub fn verdict_lines(s: &Summary) -> (&'static str, Vec<String>) {
    let (mut thermal, mut other) = (0usize, 0usize);
    let mut thermal_at: Option<u64> = None;
    if let Some(gpu) = &s.gpu {
        for t in gpu.throttle.iter().flatten() {
            if t.reason.contains("thermal") || t.reason.contains("slowdown") {
                thermal += t.episodes;
                // When it started: the moment a game's pattern counts
                // from, so the headline and the pattern never disagree.
                thermal_at = Some(thermal_at.map_or(t.first_at_secs, |at| at.min(t.first_at_secs)));
            } else {
                other += t.episodes;
            }
        }
    }
    let cpu_est = s.cpu.throttle.as_ref().map_or(0, |t| t.episodes);
    let gpu_peak = s
        .gpu
        .as_ref()
        .and_then(|g| g.temp_c.as_ref())
        .map(|t| t.peak);
    // No GPU at all leaves the GPU question open rather than unanswerable.
    let gpu_throttle_known = s.gpu.as_ref().is_none_or(|g| g.throttle.is_some());
    // A game that loads the GPU but not the CPU (most of them) is still a
    // real check, as long as the GPU says when it slows down.
    let gpu_checked = s
        .gpu
        .as_ref()
        .is_some_and(|g| g.throttle.is_some() && g.util_pct.avg >= 50.0);
    let class = verdict_level(
        thermal,
        other,
        cpu_est,
        gpu_peak,
        s.cpu.throttle.is_some() || gpu_checked,
        gpu_throttle_known,
    );

    let mut lines = Vec::new();
    if thermal > 0 {
        let when = thermal_at
            .map(|t| {
                if s.duration_secs >= 120 {
                    format!(", first after {}", patterns::about(t))
                } else {
                    format!(", first at {}", fmt_time(t))
                }
            })
            .unwrap_or_default();
        lines.push(format!(
            "Your GPU slowed itself down {thermal} time(s) to avoid overheating{when}."
        ));
    }
    if other > 0 {
        lines.push(format!(
            "Your GPU hit its power limit {other} time(s) — common on gaming laptops."
        ));
    }
    if cpu_est > 0 {
        lines.push(format!(
            "Your CPU appears to have slowed down {cpu_est} time(s) under heavy load (estimated)."
        ));
    }
    if lines.is_empty() {
        lines.push(if !gpu_throttle_known {
            // The honest answer, even though it is the dull one.
            format!(
                "{} does not tell Windows when it slows itself down, so heatlog cannot say \
                 whether it did. The CPU and memory figures in this report are unaffected.",
                s.gpu_name.as_deref().unwrap_or("This GPU")
            )
        } else if class == "na" {
            "Not enough load to check for slowdowns — record during a game for a real result."
                .to_string()
        } else {
            match gpu_peak {
                Some(p) if p >= 85.0 => {
                    format!("Your GPU ran hot (peak {p:.0} °C) but did not slow itself down.")
                }
                Some(_) => "Your laptop stayed cool — no throttling detected.".to_string(),
                None => "No slowdowns detected.".to_string(),
            }
        });
    }
    match s.cooling {
        Cooling::AtLimit => lines.push(
            "The fans were at full speed when that happened, so this is as much cooling as the machine has."
                .to_string(),
        ),
        Cooling::FansHeldBack => lines.push(
            "The fans still had room to spin faster, so a fan curve or power plan may be holding them back - check the laptop maker's own utility."
                .to_string(),
        ),
        Cooling::Unknown => {}
    }
    lines.extend(away_line(s));
    (class, lines)
}

/// "Left out 7 minutes while you were alt-tabbed out of ...", when any
/// time was.
pub fn away_line(s: &Summary) -> Option<String> {
    (s.away_secs > 0).then(|| {
        let game = s.game.as_deref().unwrap_or("the game");
        format!(
            "Left out {} while you were alt-tabbed out of {}: the frame rate and slowdowns count only time in the game.",
            match s.away_secs {
                1 => "1 second".to_string(),
                n if n < 60 => format!("{n} seconds"),
                n => patterns::about(n).trim_start_matches("about ").to_string(),
            },
            game.strip_suffix(".exe").unwrap_or(game),
        )
    })
}

/// Compares fan speed during thermal throttling against the fastest the
/// fans ran all session. Near that ceiling means the cooling system was
/// giving everything it had.
fn cooling_verdict(samples: &[Sample]) -> Cooling {
    let fastest = samples.iter().filter_map(Sample::fastest_fan).max();
    let Some(fastest) = fastest.filter(|rpm| *rpm > 0) else {
        return Cooling::Unknown;
    };
    let throttled: Vec<u32> = samples
        .iter()
        .filter(|s| {
            s.gpu.as_ref().is_some_and(|g| {
                g.throttle
                    .iter()
                    .flatten()
                    .any(|r| r.contains("thermal") || r.contains("slowdown"))
            })
        })
        .filter_map(Sample::fastest_fan)
        .collect();
    if throttled.is_empty() {
        return Cooling::Unknown;
    }
    let mean = throttled.iter().map(|rpm| f64::from(*rpm)).sum::<f64>() / throttled.len() as f64;
    let share = mean / f64::from(fastest);
    if share >= 0.95 {
        Cooling::AtLimit
    } else if share <= 0.85 {
        Cooling::FansHeldBack
    } else {
        Cooling::Unknown
    }
}

fn series(points: impl Iterator<Item = (u64, f64)>) -> Option<Series> {
    let mut count = 0u64;
    let mut sum = 0.0;
    let mut peak = f64::NEG_INFINITY;
    let mut peak_at = 0;
    for (t, value) in points {
        count += 1;
        sum += value;
        if value > peak {
            peak = value;
            peak_at = t;
        }
    }
    (count > 0).then(|| Series {
        avg: sum / count as f64,
        peak,
        peak_at_secs: peak_at,
    })
}

/// Runs of consecutive `true` flags as (start index, length).
fn episodes(flags: &[bool]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut start = None;
    for (i, &flag) in flags.iter().enumerate() {
        match (flag, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                runs.push((s, i - s));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        runs.push((s, flags.len() - s));
    }
    runs
}

/// Appends one formatted line to a report being built.
macro_rules! outln {
    ($out:expr, $($arg:tt)*) => {{
        $out.push_str(&format!($($arg)*));
        $out.push('\n');
    }};
}

/// The text report, as `heatlog report` prints it.
pub fn text(s: &Summary) -> String {
    let mut out = String::new();
    outln!(
        out,
        "Session {}{}",
        s.started.format("%Y-%m-%d %H:%M:%S"),
        s.game
            .as_deref()
            .map(|g| format!("  ({g})"))
            .unwrap_or_default()
    );
    outln!(
        out,
        "Duration {}  ({} samples @ {}s)",
        fmt_time(s.duration_secs),
        s.sample_count,
        s.interval_secs
    );
    if let Some(line) = away_line(s) {
        outln!(out, "{line}");
    }

    if let Some(fps) = &s.fps {
        outln!(
            out,
            "FPS  {:.0} average, {:.0} 1% low, {} stutter(s)  ({})",
            fps.avg_fps,
            fps.low1_fps,
            fps.stutters,
            fps.app
        );
    }

    out.push('\n');
    match (&s.gpu, &s.gpu_name) {
        (Some(gpu), name) => {
            let via = match s.gpu_source.as_deref() {
                Some("Windows") => "  (via Windows)",
                _ => "",
            };
            outln!(out, "GPU  {}{via}", name.as_deref().unwrap_or("unknown"));
            // Only what this GPU could report: a figure it cannot give is
            // left out rather than printed as zero.
            if let Some(temp) = &gpu.temp_c {
                print_series(&mut out, "Temperature", temp, "°C", 0);
            }
            if let Some(clock) = &gpu.core_mhz {
                print_series(&mut out, "Core clock", clock, "MHz", 0);
            }
            print_series(&mut out, "Utilisation", &gpu.util_pct, "%", 0);
            if let Some(power) = &gpu.power_w {
                print_series(&mut out, "Power draw", power, "W", 1);
            }
            print_series(&mut out, "Memory used", &gpu.mem_used_mib, "MiB", 0);
            match &gpu.throttle {
                None => outln!(out, "  Throttling not reported by this GPU"),
                Some(reasons) if reasons.is_empty() => outln!(out, "  Throttling none"),
                Some(reasons) => {
                    outln!(out, "  Throttling");
                    for t in reasons {
                        outln!(
                            out,
                            "    {}: {} episode(s), {} total, longest at {}",
                            t.reason,
                            t.episodes,
                            fmt_time(t.seconds),
                            fmt_time(t.longest_at_secs)
                        );
                    }
                }
            }
        }
        _ => outln!(out, "GPU  not recorded"),
    }

    if let Some(second) = &s.gpu2 {
        out.push('\n');
        outln!(
            out,
            "Second GPU  {}",
            second.name.as_deref().unwrap_or("unknown")
        );
        print_series(&mut out, "Utilisation", &second.util_pct, "%", 0);
        print_series(&mut out, "Memory used", &second.mem_used_mib, "MiB", 0);
    }

    out.push('\n');
    outln!(out, "CPU  {}", s.cpu_name);
    print_series(&mut out, "Usage", &s.cpu.usage_pct, "%", 0);
    print_series(&mut out, "Fastest core", &s.cpu.max_core_mhz, "MHz", 0);
    match &s.cpu_temp {
        Some(temp) => {
            print_series(&mut out, "Temperature", temp, "°C", 0);
            if let Some(source) = &s.cpu_temp_source {
                outln!(out, "               (source: {source})");
            }
        }
        None => outln!(out, "  Temperature  not recorded"),
    }
    match &s.cpu.throttle {
        Some(t) if t.episodes > 0 => {
            outln!(
                out,
                "  Clock drops under load (heuristic): {} episode(s), {} total, longest at {}",
                t.episodes,
                fmt_time(t.seconds),
                fmt_time(t.longest_at_secs)
            );
            outln!(
                out,
                "    (fastest core below {:.0}% of the {}-MHz loaded baseline while usage > {:.0}%;",
                DROP_RATIO * 100.0,
                t.baseline_mhz,
                LOAD_PCT
            );
            outln!(
                out,
                "     Windows exposes no direct CPU throttle signal, so treat as an estimate)"
            );
        }
        Some(_) => outln!(out, "  Clock drops under load (heuristic): none detected"),
        None => outln!(
            out,
            "  Clock drops under load (heuristic): not enough high-load samples"
        ),
    }

    if let Some(fan) = &s.fan_rpm {
        out.push('\n');
        outln!(out, "FANS");
        print_series(&mut out, "Speed", fan, "rpm", 0);
        match s.cooling {
            Cooling::AtLimit => {
                outln!(
                    out,
                    "  Fans were at full speed while the GPU throttled: cooling limit."
                )
            }
            Cooling::FansHeldBack => {
                outln!(
                    out,
                    "  The GPU throttled while the fans still had room - check the fan curve."
                )
            }
            Cooling::Unknown => {}
        }
    }

    if let Some(power) = &s.power {
        out.push('\n');
        outln!(out, "POWER");
        outln!(out, "  Source       {}", power_source_line(power));
        if let Some(mode) = power.mode() {
            let changes: Vec<String> = power
                .mode_changes
                .iter()
                .map(|(at, mode)| format!("{mode} at {}", fmt_time(*at)))
                .collect();
            match changes.is_empty() {
                true => outln!(out, "  Windows mode {mode}"),
                false => outln!(out, "  Windows mode {mode}, then {}", changes.join(", ")),
            }
        }
    }

    out.push('\n');
    outln!(out, "RAM  peak {} MiB", s.ram_peak_mib);
    out
}

/// "mains", "battery", or the mixture with the moment it changed.
pub fn power_source_line(power: &PowerSummary) -> String {
    if power.source_changes.is_empty() {
        return match power.on_battery_secs > 0 {
            true => "battery".to_string(),
            false => "plugged in".to_string(),
        };
    }
    let changes: Vec<String> = power
        .source_changes
        .iter()
        .map(|(at, to_battery)| {
            let what = if *to_battery {
                "unplugged"
            } else {
                "plugged in"
            };
            format!("{what} at {}", fmt_time(*at))
        })
        .collect();
    format!(
        "on battery for {} of {} ({})",
        fmt_time(power.on_battery_secs),
        fmt_time(power.measured_secs),
        changes.join(", ")
    )
}

/// What might explain the session's slow moments, as text. Always labelled:
/// these are suggestions, not findings.
pub fn causes_text(found: &[causes::Cause]) -> String {
    let mut out = String::new();
    if found.is_empty() {
        return out;
    }
    out.push('\n');
    outln!(out, "POSSIBLE CAUSES (suggestions, not certainties)");
    for cause in found {
        outln!(out, "  {}", cause.headline);
        outln!(out, "    {}", cause.detail);
    }
    out
}

fn print_series(out: &mut String, label: &str, series: &Series, unit: &str, decimals: usize) {
    outln!(
        *out,
        "  {label:<12} avg {avg:.decimals$} {unit}, peak {peak:.decimals$} {unit} at {at}",
        avg = series.avg,
        peak = series.peak,
        at = fmt_time(series.peak_at_secs),
    );
}

pub fn fmt_time(total_secs: u64) -> String {
    let (h, m, s) = (total_secs / 3600, total_secs % 3600 / 60, total_secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{CpuSample, GpuSample, SessionMeta};

    fn sample(i: i64, gpu_temp: u32, throttle: &[&str], usage: f32, max_mhz: u64) -> Sample {
        Sample {
            t_ms: i * 1000,
            cpu: CpuSample {
                usage_pct: usage,
                per_core_mhz: vec![max_mhz, max_mhz.saturating_sub(200)],
                per_core_usage: vec![usage, usage],
            },
            gpu: Some(GpuSample {
                temp_c: Some(gpu_temp),
                core_mhz: Some(2400),
                mem_mhz: Some(8000),
                util_pct: 95,
                mem_util_pct: Some(50),
                power_w: Some(100.0),
                vram_used_mib: 4000,
                throttle: Some(throttle.iter().map(|t| t.to_string()).collect()),
                ..Default::default()
            }),
            gpu2: None,
            cpu_temp_c: Some(70.0 + i as f32),
            ram_used_mib: 12_000 + i as u64,
            fans: Vec::new(),
            top_procs: Vec::new(),
            power: None,
            fps: None,
            front: None,
        }
    }

    fn session(samples: Vec<Sample>) -> Session {
        Session {
            meta: SessionMeta {
                started: chrono::Local::now(),
                interval_secs: 1,
                cpu_name: "test cpu".into(),
                ram_total_mib: Some(16_003),
                gpu_name: Some("test gpu".into()),
                vram_total_mib: Some(8192),
                gpu_source: None,
                gpu2_name: None,
                cpu_temp_source: Some("test".into()),
                game: None,
                tracks_front: false,
            },
            samples,
        }
    }

    /// "Program not known yet: play it once", end to end: a recording with
    /// the game fullscreen in front names its program, and the Library
    /// learns it from the game's folder.
    #[test]
    fn a_recording_teaches_the_library_a_games_program() {
        use crate::library::{saved::Saved, Game, Launcher};
        let dir = std::env::temp_dir().join(format!("heatlog-learn-{}", std::process::id()));
        let f1 = dir.join("F1 25");
        std::fs::create_dir_all(f1.join("bin")).unwrap();
        std::fs::write(f1.join("bin").join("F1_25.exe"), b"").unwrap();
        std::fs::write(f1.join("EasyAntiCheat_EOS_Setup.exe"), b"").unwrap();
        let games = vec![Game {
            name: "F1 25".into(),
            launcher: Launcher::Steam,
            dir: f1.clone(),
            exe: None,
        }];
        let recorded = |apps: &[&str]| {
            session(
                apps.iter()
                    .enumerate()
                    .map(|(i, app)| Sample {
                        front: (!app.is_empty()).then(|| front(app, false)).flatten(),
                        ..sample(i as i64, 60, &[], 50.0, 4000)
                    })
                    .collect(),
            )
        };

        // Fullscreen for most of the recording: learned.
        let played = recorded(&["", "F1_25.exe", "F1_25.exe", "F1_25.exe", "F1_25.exe"]);
        let (app, listed) = game_of(&played).unwrap();
        assert_eq!((app.as_str(), listed), ("F1_25.exe", false));
        let mut saved = Saved::default();
        assert!(saved.learn(&games, &app));
        assert_eq!(
            saved.apply(games.clone())[0].exe.as_deref(),
            Some("F1_25.exe")
        );

        // In front for under half of it, or a program from elsewhere: nothing.
        let brief = recorded(&["", "", "", "F1_25.exe", "F1_25.exe"]);
        assert_eq!(game_of(&brief), None);
        let mut saved = Saved::default();
        assert!(!saved.learn(&games, "chrome.exe"));
        std::fs::remove_dir_all(&dir).ok();
    }

    fn front(app: &str, listed: bool) -> Option<crate::sensors::focus::Front> {
        Some(crate::sensors::focus::Front {
            app: app.into(),
            listed,
        })
    }

    /// Frames are counted over the second before each sample and the game
    /// climbs back from its background rate: two samples after a return
    /// still count as away.
    #[test]
    fn the_seconds_after_alt_tabbing_back_are_left_out_too() {
        let mut samples: Vec<Sample> = (0..8).map(|i| sample(i, 70, &[], 20.0, 4000)).collect();
        for (i, s) in samples.iter_mut().enumerate() {
            s.front = if i == 3 {
                None
            } else {
                front("Game.exe", true)
            };
        }
        let mut s = session(samples);
        s.meta.tracks_front = true;
        assert_eq!(
            away_flags(&s),
            [false, false, false, true, true, true, false, false]
        );
    }

    /// 40 s in a listed game, then 20 s alt-tabbed in which the GPU
    /// reports a thermal slowdown: left out of the verdict, the
    /// slowdowns and the frame rate, and said so.
    #[test]
    fn time_alt_tabbed_is_left_out() {
        let mut samples: Vec<Sample> = (0..60)
            .map(|i| match i < 40 {
                true => sample(i, 70, &[], 20.0, 4000),
                false => sample(i, 88, &["thermal"], 20.0, 4000),
            })
            .collect();
        for (i, s) in samples.iter_mut().enumerate() {
            let in_game = i < 40;
            s.front = if in_game {
                front("Game.exe", true)
            } else {
                None
            };
            s.fps = Some(crate::sensors::presentmon::FpsSample {
                app: "Game.exe".into(),
                fps: if in_game { 100.0 } else { 10.0 },
                frame_hist: vec![(
                    if in_game { 20 } else { 200 },
                    if in_game { 100 } else { 10 },
                )],
            });
        }
        let mut s = session(samples);
        s.meta.tracks_front = true;
        let summary = analyze(&s).unwrap();
        assert_eq!(summary.game.as_deref(), Some("Game.exe"));
        assert!(summary.game_listed);
        assert_eq!(summary.away_secs, 20);
        let throttle = summary.gpu.as_ref().unwrap().throttle.as_ref().unwrap();
        assert!(throttle.is_empty(), "{:?}", throttle.len());
        assert!((summary.fps.as_ref().unwrap().avg_fps - 100.0).abs() < 1.0);
        assert!(slowdowns::find(&s, &summary).is_empty());
        let (_, lines) = verdict_lines(&summary);
        assert!(
            lines
                .iter()
                .any(|l| l.contains("Left out 20 seconds while you were alt-tabbed out of Game")),
            "{lines:?}"
        );

        // The same file from before heatlog tracked the front: nothing left out.
        s.meta.tracks_front = false;
        let old = analyze(&s).unwrap();
        assert_eq!(old.away_secs, 0);
        assert_eq!(slowdowns::find(&s, &old).len(), 1);
    }

    /// No listed game: a program fullscreen for most of the session is
    /// taken for the game, and marked as not listed; less than half is not.
    #[test]
    fn a_fullscreen_program_names_the_session_only_when_it_was_mostly_in_front() {
        let make = |fullscreen_secs: i64| {
            let mut s = session(
                (0..60)
                    .map(|i| {
                        let mut s = sample(i, 70, &[], 20.0, 4000);
                        s.front = (i < fullscreen_secs)
                            .then(|| front("Odd.exe", false))
                            .flatten();
                        s
                    })
                    .collect(),
            );
            s.meta.tracks_front = true;
            s
        };
        assert_eq!(game_of(&make(40)), Some(("Odd.exe".to_string(), false)));
        assert_eq!(game_of(&make(30)), None);
        assert_eq!(analyze(&make(30)).unwrap().away_secs, 0);
    }

    #[test]
    fn empty_session_is_an_error() {
        assert!(analyze(&session(vec![])).is_err());
    }

    #[test]
    fn duration_covers_last_sample() {
        let s = session((0..60).map(|i| sample(i, 70, &[], 20.0, 4000)).collect());
        let summary = analyze(&s).unwrap();
        assert_eq!(summary.duration_secs, 60);
        assert_eq!(summary.sample_count, 60);
    }

    #[test]
    fn gpu_peak_temperature_and_time() {
        let mut samples: Vec<Sample> = (0..100).map(|i| sample(i, 75, &[], 20.0, 4000)).collect();
        samples[42] = sample(42, 87, &[], 20.0, 4000);
        let summary = analyze(&session(samples)).unwrap();
        let gpu = summary.gpu.unwrap();
        let temp = gpu.temp_c.unwrap();
        assert_eq!(temp.peak, 87.0);
        assert_eq!(temp.peak_at_secs, 42);
    }

    #[test]
    fn throttle_episodes_are_grouped_and_timed() {
        let thermal = "thermal limit (hardware)";
        let samples: Vec<Sample> = (0..40)
            .map(|i| {
                let reasons: &[&str] = if (10..15).contains(&i) || (30..32).contains(&i) {
                    &[thermal]
                } else {
                    &[]
                };
                sample(i, 80, reasons, 50.0, 4000)
            })
            .collect();
        let summary = analyze(&session(samples)).unwrap();
        let throttle = summary.gpu.unwrap().throttle.unwrap();
        assert_eq!(throttle.len(), 1);
        assert_eq!(throttle[0].reason, thermal);
        assert_eq!(throttle[0].episodes, 2);
        assert_eq!(throttle[0].seconds, 7);
        assert_eq!(throttle[0].longest_at_secs, 10);
    }

    #[test]
    fn cpu_clock_drop_under_load_is_flagged() {
        let samples: Vec<Sample> = (0..100)
            .map(|i| {
                let mhz = if (50..56).contains(&i) { 2500 } else { 4000 };
                sample(i, 70, &[], 90.0, mhz)
            })
            .collect();
        let summary = analyze(&session(samples)).unwrap();
        let throttle = summary.cpu.throttle.unwrap();
        assert_eq!(throttle.baseline_mhz, 4000);
        assert_eq!(throttle.episodes, 1);
        assert_eq!(throttle.seconds, 6);
        assert_eq!(throttle.longest_at_secs, 50);
    }

    #[test]
    fn idle_clock_drops_are_not_throttling() {
        // Clocks drop while usage is low: power saving, not throttling.
        let samples: Vec<Sample> = (0..100)
            .map(|i| {
                let (usage, mhz) = if i < 50 { (90.0, 4000) } else { (5.0, 1200) };
                sample(i, 70, &[], usage, mhz)
            })
            .collect();
        let summary = analyze(&session(samples)).unwrap();
        assert_eq!(summary.cpu.throttle.unwrap().episodes, 0);
    }

    #[test]
    fn verdict_levels() {
        assert_eq!(verdict_level(1, 0, 0, Some(70.0), true, true), "bad");
        assert_eq!(verdict_level(0, 2, 0, Some(70.0), true, true), "warn");
        assert_eq!(verdict_level(0, 0, 1, None, true, true), "warn");
        assert_eq!(verdict_level(0, 0, 0, Some(86.0), false, true), "warn");
        assert_eq!(verdict_level(0, 0, 0, Some(70.0), true, true), "good");
        assert_eq!(verdict_level(0, 0, 0, None, true, true), "good");
    }

    #[test]
    fn a_gpu_that_cannot_report_throttling_is_never_called_clean() {
        // The quiet session on an integrated GPU: the CPU check ran and
        // found nothing, but the GPU cannot say whether it slowed down, so
        // the verdict must not read "no throttling detected".
        assert_eq!(verdict_level(0, 0, 0, None, true, false), "na");
        assert_eq!(verdict_level(0, 0, 0, Some(70.0), true, false), "na");
        // What it *can* see is still reported.
        assert_eq!(verdict_level(0, 0, 1, None, true, false), "warn");
        assert_eq!(verdict_level(0, 0, 0, Some(86.0), true, false), "warn");

        let summary = quiet_summary(None);
        let (class, text) = verdict(&summary);
        assert_eq!(class, "na");
        assert!(text.contains("does not tell Windows"), "{text}");
        assert!(!text.contains("no throttling"), "{text}");

        // The same session on a GPU that does report throttling, and
        // reported none, is allowed to say so. (It still reports no
        // temperature, so the wording is about slowdowns, not heat.)
        let summary = quiet_summary(Some(Vec::new()));
        let (class, text) = verdict(&summary);
        assert_eq!(class, "good");
        assert_eq!(text, "No slowdowns detected.");
    }

    /// A calm session whose GPU either can or cannot report throttling.
    #[test]
    fn a_game_that_loads_only_the_gpu_is_still_checked() {
        // Siege: GPU flat out and reporting no slowdowns, the CPU at a
        // third, too light for the CPU check. That is a clean session,
        // not "not enough load".
        let mut s = quiet_summary(Some(Vec::new()));
        s.cpu.throttle = None;
        s.gpu.as_mut().unwrap().util_pct.avg = 96.0;
        assert_eq!(verdict(&s).0, "good");
        // An idle GPU still is not.
        s.gpu.as_mut().unwrap().util_pct.avg = 20.0;
        assert_eq!(verdict(&s).0, "na");
    }

    fn quiet_summary(throttle: Option<Vec<Throttle>>) -> Summary {
        let series = |v: f64| Series {
            avg: v,
            peak: v,
            peak_at_secs: 0,
        };
        Summary {
            started: chrono::Local::now(),
            game: None,
            game_listed: false,
            away_secs: 0,
            interval_secs: 1,
            duration_secs: 600,
            sample_count: 600,
            gpu_name: Some("Intel(R) Iris(R) Xe Graphics".into()),
            cpu_name: "c".into(),
            gpu: Some(GpuSummary {
                temp_c: None,
                core_mhz: None,
                power_w: None,
                util_pct: series(40.0),
                mem_used_mib: series(1000.0),
                throttle,
            }),
            gpu_source: Some("Windows".into()),
            gpu2: None,
            cpu: CpuSummary {
                usage_pct: series(50.0),
                max_core_mhz: series(4000.0),
                throttle: Some(CpuThrottle {
                    baseline_mhz: 4000,
                    seconds: 0,
                    episodes: 0,
                    longest_at_secs: 0,
                }),
            },
            cpu_temp: None,
            cpu_temp_source: None,
            ram_peak_mib: 1000,
            ram_total_mib: None,
            fan_rpm: None,
            cooling: Cooling::Unknown,
            power: None,
            fps: None,
        }
    }

    #[test]
    fn verdict_names_when_the_slowdowns_started_as_the_pattern_does() {
        let series = |v: f64| Series {
            avg: v,
            peak: v,
            peak_at_secs: 0,
        };
        let summary = Summary {
            started: chrono::Local::now(),
            game: None,
            game_listed: false,
            away_secs: 0,
            interval_secs: 1,
            duration_secs: 3600,
            sample_count: 3600,
            gpu_name: Some("g".into()),
            cpu_name: "c".into(),
            gpu: Some(GpuSummary {
                temp_c: Some(series(80.0)),
                core_mhz: Some(series(2000.0)),
                power_w: Some(series(100.0)),
                util_pct: series(95.0),
                mem_used_mib: series(5000.0),
                throttle: Some(vec![
                    // Most of the throttle time, but it started later.
                    Throttle {
                        reason: "thermal limit (hardware)".into(),
                        seconds: 600,
                        episodes: 3,
                        first_at_secs: 290,
                        longest_at_secs: 300,
                    },
                    // Little time, but the first slowdown of the session.
                    Throttle {
                        reason: "thermal limit (software)".into(),
                        seconds: 60,
                        episodes: 1,
                        first_at_secs: 170,
                        longest_at_secs: 2400,
                    },
                ]),
            }),
            gpu_source: None,
            gpu2: None,
            cpu: CpuSummary {
                usage_pct: series(50.0),
                max_core_mhz: series(4000.0),
                throttle: None,
            },
            cpu_temp: None,
            cpu_temp_source: None,
            ram_peak_mib: 1000,
            ram_total_mib: None,
            fan_rpm: None,
            cooling: Cooling::Unknown,
            power: None,
            fps: None,
        };
        let (class, text) = verdict(&summary);
        assert_eq!(class, "bad");
        // Rounded the way the pattern rounds: 170 s is "about 3 minutes".
        assert!(text.contains("first after about 3 minutes"), "{text}");
    }

    #[test]
    fn quiet_session_is_not_declared_clean() {
        // An idle session gives the CPU check nothing to evaluate; that is
        // "could not check", not "all clear".
        assert_eq!(verdict_level(0, 0, 0, None, false, true), "na");
        assert_eq!(verdict_level(0, 0, 0, Some(55.0), false, true), "na");
    }

    #[test]
    fn episodes_handles_runs_at_the_end() {
        assert_eq!(
            episodes(&[false, true, true, false, true]),
            vec![(1, 2), (4, 1)]
        );
        assert!(episodes(&[false, false]).is_empty());
    }
}
