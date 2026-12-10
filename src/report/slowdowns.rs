//! Each stretch where the machine held performance back, and what was
//! happening at the worst moment of it.
//!
//! The charts already shade these stretches. This turns them into things
//! that can be listed, picked and explained: when it started, how long it
//! lasted, what the hardware said first, how far the clocks fell, how
//! fast the temperature was climbing into it, and what the machine looked
//! like then compared with half a minute earlier.
//!
//! Everything here is read off the recording. Where a figure cannot be
//! worked out - no clock readings, no temperature - it is None, and the
//! display leaves the row out rather than printing a zero.

use super::{cpu_throttle_flags, episodes, fmt_time, Summary};
use crate::session::{Sample, Session};

/// How far back a moment snapshot looks for its "before" column.
pub const LOOKBACK_SECS: u64 = 30;

/// Which part of the machine reported the slowdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The graphics driver said so itself.
    Gpu,
    /// Estimated from the processor's clocks falling under load.
    CpuEstimated,
}

/// One continuous stretch of slow samples.
#[derive(Debug, Clone)]
pub struct Slowdown {
    pub start_secs: u64,
    pub end_secs: u64,
    pub seconds: u64,
    pub source: Source,
    /// What the hardware reported first, in its own words.
    pub first_reason: String,
    /// A power limit was among the reasons.
    pub power_limited: bool,
    /// How far the clock fell below the session's best, as a percentage.
    pub clock_drop_pct: Option<f64>,
    /// How fast the temperature was rising into this stretch, in degrees
    /// per minute, measured over the half minute before it began.
    pub temp_ramp_c_per_min: Option<f64>,
    /// The worst moment: the lowest clock, or failing that the start.
    pub worst_at_secs: u64,
    /// Average frames per second over the half minute before, and during
    /// the stretch, when PresentMon was running for both.
    pub fps: Option<(f64, f64)>,
}

impl Slowdown {
    /// "2:14 - 2:41 (27s)", for a list the user scans.
    pub fn when(&self) -> String {
        format!(
            "{} - {} ({})",
            fmt_time(self.start_secs),
            fmt_time(self.end_secs),
            fmt_time(self.seconds)
        )
    }
}

/// Every sample where something was holding performance back: the GPU
/// said so, or the CPU clock-drop estimate fired.
/// Never while the game was not in front.
pub fn slow_flags(session: &Session) -> Vec<bool> {
    let away = super::away_flags(session);
    let cpu_flags = cpu_throttle_flags(&session.samples, &away)
        .map(|(_, flags)| flags)
        .unwrap_or_default();
    session
        .samples
        .iter()
        .enumerate()
        .map(|(i, sample)| {
            !away[i]
                && (gpu_reasons(sample).is_some_and(|reasons| !reasons.is_empty())
                    || cpu_flags.get(i).copied().unwrap_or(false))
        })
        .collect()
}

fn gpu_reasons(sample: &Sample) -> Option<&Vec<String>> {
    sample.gpu.as_ref()?.throttle.as_ref()
}

/// Groups the slow samples into stretches and works out what can be said
/// about each one.
pub fn find(session: &Session, summary: &Summary) -> Vec<Slowdown> {
    let samples = &session.samples;
    if samples.is_empty() {
        return Vec::new();
    }
    let interval = summary.interval_secs.max(1);
    let t0 = samples[0].t_ms;
    let at = |i: usize| ((samples[i].t_ms - t0).max(0) / 1000) as u64;

    // The best clock the session ever managed is the yardstick for how
    // far it fell: a drop is only meaningful against what this machine
    // was doing when nothing held it back.
    let best_gpu_mhz = samples
        .iter()
        .filter_map(|s| s.gpu.as_ref()?.core_mhz.map(u64::from))
        .max();
    let baseline_cpu_mhz = summary.cpu.throttle.as_ref().map(|t| t.baseline_mhz);

    episodes(&slow_flags(session))
        .into_iter()
        .map(|(start, len)| {
            let end = start + len - 1;
            let window = &samples[start..=end];
            let reasons: Vec<&String> = window.iter().filter_map(gpu_reasons).flatten().collect();
            let source = match reasons.is_empty() {
                true => Source::CpuEstimated,
                false => Source::Gpu,
            };
            let lowest_gpu = window
                .iter()
                .filter_map(|s| s.gpu.as_ref()?.core_mhz.map(u64::from))
                .min();
            let lowest_cpu = window
                .iter()
                .filter_map(|s| s.cpu.per_core_mhz.iter().copied().max())
                .min();
            Slowdown {
                start_secs: at(start),
                end_secs: at(end) + interval,
                seconds: len as u64 * interval,
                source,
                first_reason: match source {
                    Source::Gpu => reasons[0].clone(),
                    Source::CpuEstimated => {
                        "processor clocks fell under load (estimated)".to_string()
                    }
                },
                power_limited: reasons.iter().any(|r| r.contains("power")),
                clock_drop_pct: match source {
                    Source::Gpu => drop_pct(best_gpu_mhz, lowest_gpu),
                    Source::CpuEstimated => drop_pct(baseline_cpu_mhz, lowest_cpu),
                },
                temp_ramp_c_per_min: temp_ramp(samples, start, at(start)),
                worst_at_secs: worst_moment(window, at(start)).unwrap_or_else(|| at(start)),
                fps: fps_change(
                    samples,
                    start,
                    end,
                    (LOOKBACK_SECS / interval).max(1) as usize,
                ),
            }
        })
        .collect()
}

/// Average FPS over `lookback` samples before the stretch, and over the
/// stretch itself.
fn fps_change(samples: &[Sample], start: usize, end: usize, lookback: usize) -> Option<(f64, f64)> {
    let mean = |window: &[Sample]| -> Option<f64> {
        let fps: Vec<f64> = window
            .iter()
            .filter_map(|s| s.fps.as_ref().map(|f| f64::from(f.fps)))
            .collect();
        (!fps.is_empty()).then(|| fps.iter().sum::<f64>() / fps.len() as f64)
    };
    let before = mean(&samples[start.saturating_sub(lookback)..start])?;
    Some((before, mean(&samples[start..=end])?))
}

/// How far `low` sits below `best`, as a percentage. None unless both are
/// real readings.
fn drop_pct(best: Option<u64>, low: Option<u64>) -> Option<f64> {
    let (best, low) = (best?, low?);
    if best == 0 || low >= best {
        return None;
    }
    Some((1.0 - low as f64 / best as f64) * 100.0)
}

/// The second within the stretch with the lowest clock, which is the
/// moment worth looking at.
fn worst_moment(window: &[Sample], start_secs: u64) -> Option<u64> {
    let t0 = window.first()?.t_ms;
    window
        .iter()
        .filter_map(|s| {
            let mhz = s
                .gpu
                .as_ref()
                .and_then(|g| g.core_mhz)
                .map(u64::from)
                .or_else(|| s.cpu.per_core_mhz.iter().copied().max())?;
            Some((mhz, ((s.t_ms - t0).max(0) / 1000) as u64 + start_secs))
        })
        .min_by_key(|(mhz, _)| *mhz)
        .map(|(_, at)| at)
}

/// Degrees per minute over the half minute before the stretch began. The
/// GPU's own temperature when it has one, otherwise the processor's.
fn temp_ramp(samples: &[Sample], start: usize, _start_secs: u64) -> Option<f64> {
    let temp = |s: &Sample| -> Option<f64> {
        s.gpu
            .as_ref()
            .and_then(|g| g.temp_c)
            .map(f64::from)
            .or_else(|| s.cpu_temp_c.map(f64::from))
    };
    let now = temp(samples.get(start)?)?;
    let t_now = samples[start].t_ms;
    // The sample closest to half a minute earlier that still has a
    // temperature; without one there is no ramp to report.
    let (then, t_then) = samples[..start]
        .iter()
        .rev()
        .find_map(|s| temp(s).map(|t| (t, s.t_ms)))
        .filter(|_| start > 0)?;
    let minutes = (t_now - t_then) as f64 / 60_000.0;
    if minutes <= 0.0 {
        return None;
    }
    Some((now - then) / minutes)
}

/// One line of a moment snapshot: a reading now, and what it was before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub label: &'static str,
    pub before: String,
    pub now: String,
}

/// A program that was busy at either moment.
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub name: String,
    pub before_pct: f32,
    pub now_pct: f32,
}

/// What the machine looked like at one second, beside what it looked
/// like half a minute earlier.
#[derive(Debug, Clone)]
pub struct Moment {
    pub at_secs: u64,
    pub before_secs: u64,
    pub rows: Vec<Row>,
    pub apps: Vec<App>,
}

/// Builds the snapshot for one second of the session.
pub fn moment(session: &Session, at_secs: u64, lookback: u64) -> Option<Moment> {
    let samples = &session.samples;
    let t0 = samples.first()?.t_ms;
    let nearest = |target: u64| -> Option<&Sample> {
        samples.iter().min_by_key(|s| {
            let at = (s.t_ms - t0).max(0) / 1000;
            (at - target as i64).abs()
        })
    };
    let now = nearest(at_secs)?;
    let before_secs = at_secs.saturating_sub(lookback);
    let before = nearest(before_secs)?;

    let mut rows = Vec::new();
    let mut add = |label, a: Option<String>, b: Option<String>| {
        if let (Some(before), Some(now)) = (a, b) {
            rows.push(Row { label, before, now });
        }
    };
    let temp = |s: &Sample| s.gpu.as_ref()?.temp_c.map(|t| format!("{t} °C"));
    let clock = |s: &Sample| s.gpu.as_ref()?.core_mhz.map(|m| format!("{m} MHz"));
    let power = |s: &Sample| s.gpu.as_ref()?.power_w.map(|w| format!("{w:.0} W"));
    let usage = |s: &Sample| s.gpu.as_ref().map(|g| format!("{}%", g.util_pct));
    add("GPU temperature", temp(before), temp(now));
    add("GPU clock", clock(before), clock(now));
    add("GPU power", power(before), power(now));
    add("GPU usage", usage(before), usage(now));
    add(
        "CPU temperature",
        before.cpu_temp_c.map(|t| format!("{t:.0} °C")),
        now.cpu_temp_c.map(|t| format!("{t:.0} °C")),
    );
    let cpu_clock = |s: &Sample| {
        s.cpu
            .per_core_mhz
            .iter()
            .copied()
            .max()
            .map(|m| format!("{:.2} GHz", m as f64 / 1000.0))
    };
    add(
        "CPU clock (fastest core)",
        cpu_clock(before),
        cpu_clock(now),
    );
    add(
        "CPU usage",
        Some(format!("{:.0}%", before.cpu.usage_pct)),
        Some(format!("{:.0}%", now.cpu.usage_pct)),
    );
    add(
        "Fan speed",
        before.fastest_fan().map(|r| format!("{r} rpm")),
        now.fastest_fan().map(|r| format!("{r} rpm")),
    );
    add(
        "Power source",
        before.power.as_ref().map(source_name),
        now.power.as_ref().map(source_name),
    );

    // Programs busy at either moment, loudest now first, so a newcomer
    // is visible beside something that was already running.
    let mut apps: Vec<App> = Vec::new();
    for sample in [before, now] {
        for proc in &sample.top_procs {
            if !apps.iter().any(|app| app.name == proc.name) {
                apps.push(App {
                    name: proc.name.clone(),
                    before_pct: share(before, &proc.name),
                    now_pct: share(now, &proc.name),
                });
            }
        }
    }
    apps.sort_by(|a, b| b.now_pct.total_cmp(&a.now_pct));
    apps.truncate(5);

    Some(Moment {
        at_secs,
        before_secs,
        rows,
        apps,
    })
}

fn source_name(power: &crate::session::PowerSample) -> String {
    match power.on_battery {
        true => "battery".to_string(),
        false => "plugged in".to_string(),
    }
}

fn share(sample: &Sample, name: &str) -> f32 {
    sample
        .top_procs
        .iter()
        .find(|proc| proc.name == name)
        .map(|proc| proc.cpu_pct)
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report;
    use crate::session::{CpuSample, GpuSample, ProcSample, SessionMeta};

    /// A session that runs cool, heats up, then throttles for ten
    /// seconds with its clocks down.
    fn session() -> Session {
        let samples = (0..40i64)
            .map(|i| {
                let throttling = (20..30).contains(&i);
                Sample {
                    t_ms: i * 1000,
                    cpu: CpuSample {
                        usage_pct: 60.0,
                        per_core_mhz: vec![4000],
                        per_core_usage: vec![60.0],
                    },
                    gpu: Some(GpuSample {
                        // 60 °C, climbing a degree a second into the
                        // slowdown, then held at the limit.
                        temp_c: Some(60 + (i.clamp(10, 20) - 10) as u32),
                        core_mhz: Some(if throttling { 1800 } else { 2400 }),
                        power_w: Some(if throttling { 80.0 } else { 115.0 }),
                        util_pct: 99,
                        vram_used_mib: 4000,
                        throttle: Some(match throttling {
                            true => vec![
                                "thermal limit (hardware)".to_string(),
                                "power limit (software)".to_string(),
                            ],
                            false => Vec::new(),
                        }),
                        ..Default::default()
                    }),
                    gpu2: None,
                    cpu_temp_c: Some(70.0),
                    ram_used_mib: 8000,
                    fans: Vec::new(),
                    power: None,
                    fps: None,
                    front: None,
                    top_procs: match throttling {
                        true => vec![
                            ProcSample {
                                name: "Game.exe".into(),
                                cpu_pct: 55.0,
                                ram_mib: 4000,
                            },
                            ProcSample {
                                name: "TiWorker.exe".into(),
                                cpu_pct: 22.0,
                                ram_mib: 300,
                            },
                        ],
                        false => vec![ProcSample {
                            name: "Game.exe".into(),
                            cpu_pct: 55.0,
                            ram_mib: 4000,
                        }],
                    },
                }
            })
            .collect();
        Session {
            meta: SessionMeta {
                started: chrono::Local::now(),
                interval_secs: 1,
                cpu_name: "test cpu".into(),
                ram_total_mib: Some(16_000),
                gpu_name: Some("test gpu".into()),
                vram_total_mib: Some(8192),
                gpu_source: None,
                gpu2_name: None,
                cpu_temp_source: Some("test".into()),
                game: Some("Game.exe".into()),
                tracks_front: false,
            },
            samples,
        }
    }

    #[test]
    fn a_throttled_stretch_becomes_one_slowdown_with_its_details() {
        let session = session();
        let summary = report::analyze(&session).unwrap();
        let found = find(&session, &summary);

        assert_eq!(found.len(), 1, "{found:#?}");
        let slow = &found[0];
        assert_eq!(slow.start_secs, 20);
        assert_eq!(slow.end_secs, 30);
        assert_eq!(slow.seconds, 10);
        assert_eq!(slow.source, Source::Gpu);
        assert_eq!(slow.first_reason, "thermal limit (hardware)");
        assert!(slow.power_limited);
        // 2400 MHz at its best, 1800 while throttled: a quarter down.
        assert_eq!(slow.clock_drop_pct.map(|p| p.round()), Some(25.0));
        // The temperature climbed 10 °C over the ten seconds before it,
        // which is 60 degrees a minute.
        assert_eq!(slow.temp_ramp_c_per_min.map(|r| r.round()), Some(60.0));
        assert_eq!(slow.when(), "0:20 - 0:30 (0:10)");
    }

    #[test]
    fn a_slowdown_says_what_happened_to_the_frame_rate() {
        let mut session = session();
        // No frames recorded: nothing to compare.
        let summary = report::analyze(&session).unwrap();
        assert_eq!(find(&session, &summary)[0].fps, None);

        // 144 fps until the throttling, 70 during it.
        for (i, sample) in session.samples.iter_mut().enumerate() {
            let fps = if (20..30).contains(&i) { 70.0 } else { 144.0 };
            sample.fps = Some(crate::session::FpsSample {
                app: "Game.exe".into(),
                fps,
                frame_hist: vec![((2000.0 / fps).round() as u16, fps as u32)],
            });
        }
        let summary = report::analyze(&session).unwrap();
        assert_eq!(find(&session, &summary)[0].fps, Some((144.0, 70.0)));
        let fps = summary.fps.expect("an FPS summary");
        assert_eq!(fps.app, "Game.exe");
        assert!(fps.low1_fps < 75.0 && fps.avg_fps > 100.0, "{fps:?}");
    }

    #[test]
    fn a_moment_is_shown_beside_the_half_minute_before_it() {
        let session = session();
        let moment = moment(&session, 25, LOOKBACK_SECS).expect("a moment");

        assert_eq!(moment.at_secs, 25);
        assert_eq!(moment.before_secs, 0);
        let clock = moment
            .rows
            .iter()
            .find(|row| row.label == "GPU clock")
            .expect("a clock row");
        assert_eq!(clock.before, "2400 MHz");
        assert_eq!(clock.now, "1800 MHz");

        // The background job that appeared during the slowdown is listed
        // with both readings, so "it only started now" is visible.
        let update = moment
            .apps
            .iter()
            .find(|app| app.name == "TiWorker.exe")
            .expect("the update job");
        assert_eq!(update.before_pct, 0.0);
        assert_eq!(update.now_pct, 22.0);
    }

    #[test]
    fn a_calm_session_has_no_slowdowns_and_invents_none() {
        let mut session = session();
        for sample in &mut session.samples {
            if let Some(gpu) = &mut sample.gpu {
                gpu.throttle = Some(Vec::new());
                gpu.core_mhz = Some(2400);
            }
        }
        let summary = report::analyze(&session).unwrap();
        assert!(find(&session, &summary).is_empty());
    }

    #[test]
    fn a_drop_is_only_reported_when_both_clocks_are_known() {
        assert_eq!(
            drop_pct(Some(2400), Some(1800)).map(|p| p.round()),
            Some(25.0)
        );
        assert_eq!(drop_pct(None, Some(1800)), None);
        assert_eq!(drop_pct(Some(2400), None), None);
        // A clock that did not fall is not a drop.
        assert_eq!(drop_pct(Some(2400), Some(2400)), None);
        assert_eq!(drop_pct(Some(0), Some(0)), None);
    }
}
