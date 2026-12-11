//! What might explain the slow moments in a session. These are
//! suggestions read off the recording, never certainties: the tool can
//! see that a program was busy while the GPU throttled, not that it was
//! to blame.

use std::collections::HashMap;

use super::{Cooling, Summary};
use crate::session::Session;

pub struct Cause {
    /// A few words naming the suspect.
    pub headline: String,
    /// One sentence a non-technical reader can act on.
    pub detail: String,
}

impl Cause {
    /// Optimise cards that address this cause, best first ("What you can
    /// do"). Most causes have none: no Windows setting cools a GPU.
    pub fn fixes(&self) -> &'static [&'static str] {
        match self.headline.as_str() {
            "Power limit" => &["power"],
            h if h.starts_with("Windows power mode") => &["power"],
            // Game Mode holds back Windows Update's work while a game runs.
            "Windows Update" => &["game-mode"],
            _ => &[],
        }
    }
}

/// Samples where something was holding performance back. One rule, in
/// `slowdowns`, so the causes and the slowdown list can never disagree
/// about which moments were slow.
/// The busiest programs during the slow moments, loudest first, excluding
/// the game itself: it is supposed to be busy.
fn busiest_during(session: &Session, slow: &[bool], game: Option<&str>) -> Vec<(String, f32)> {
    let mut totals: HashMap<&str, (f32, u32)> = HashMap::new();
    for (sample, _) in session.samples.iter().zip(slow).filter(|(_, s)| **s) {
        for process in &sample.top_procs {
            let entry = totals.entry(process.name.as_str()).or_insert((0.0, 0));
            entry.0 += process.cpu_pct;
            entry.1 += 1;
        }
    }
    let mut busiest: Vec<(String, f32)> = totals
        .into_iter()
        .filter(|(name, _)| !game.is_some_and(|game| game.eq_ignore_ascii_case(name)))
        .map(|(name, (total, count))| (name.to_string(), total / count.max(1) as f32))
        .collect();
    busiest.sort_by(|a, b| b.1.total_cmp(&a.1));
    busiest
}

/// A Windows background job worth naming. An exe name means nothing to
/// most people; "Windows Update was installing updates" does.
pub struct Known {
    pub label: &'static str,
    pub advice: &'static str,
}

/// Programs that are famously busy at the worst moment. Matched on the
/// executable name, lower-cased, so it does not matter how Windows
/// capitalises it that week.
const KNOWN: [(&str, Known); 14] = [
    (
        "tiworker.exe",
        Known {
            label: "Windows Update",
            advice: "Windows was installing updates in the background. It finishes on its own; \
                     pausing updates in Settings before you play avoids it.",
        },
    ),
    (
        "trustedinstaller.exe",
        Known {
            label: "Windows Update",
            advice: "Windows was installing updates in the background. It finishes on its own; \
                     pausing updates in Settings before you play avoids it.",
        },
    ),
    (
        "mousocoreworker.exe",
        Known {
            label: "Windows Update",
            advice: "Windows was checking for or preparing updates. Pausing updates in \
                     Settings before you play avoids it.",
        },
    ),
    (
        "usoclient.exe",
        Known {
            label: "Windows Update",
            advice: "Windows was checking for or preparing updates. Pausing updates in \
                     Settings before you play avoids it.",
        },
    ),
    (
        "wuauclt.exe",
        Known {
            label: "Windows Update",
            advice: "Windows was checking for or preparing updates. Pausing updates in \
                     Settings before you play avoids it.",
        },
    ),
    (
        "msmpeng.exe",
        Known {
            label: "Microsoft Defender",
            advice: "Defender was scanning files, which uses the processor and the disk \
                     heavily. A scheduled scan can be moved to a time you are not playing.",
        },
    ),
    (
        "mpcmdrun.exe",
        Known {
            label: "Microsoft Defender",
            advice: "A Defender scan was running. A scheduled scan can be moved to a time you \
                     are not playing.",
        },
    ),
    (
        "searchindexer.exe",
        Known {
            label: "Windows Search indexing",
            advice: "Windows was indexing files for search. It settles down once it has caught \
                     up, usually after new files were added or copied.",
        },
    ),
    (
        "compattelrunner.exe",
        Known {
            label: "Windows telemetry",
            advice: "Windows' compatibility telemetry task was running. It is scheduled, \
                     finishes by itself, and can be disabled in Task Scheduler.",
        },
    ),
    (
        "onedrive.exe",
        Known {
            label: "OneDrive sync",
            advice: "OneDrive was syncing files, which competes for the disk as well as the \
                     processor. Pausing syncing while you play is one click in its tray icon.",
        },
    ),
    (
        "dropbox.exe",
        Known {
            label: "Dropbox sync",
            advice: "Dropbox was syncing files, which competes for the disk as well as the \
                     processor. Pausing syncing while you play is one click in its tray icon.",
        },
    ),
    (
        "googledrivefs.exe",
        Known {
            label: "Google Drive sync",
            advice: "Google Drive was syncing files, which competes for the disk as well as \
                     the processor. Pausing syncing while you play is one click in its tray \
                     icon.",
        },
    ),
    (
        "icloudservices.exe",
        Known {
            label: "iCloud sync",
            advice: "iCloud was syncing files, which competes for the disk as well as the \
                     processor. Pausing syncing while you play is one click in its tray icon.",
        },
    ),
    (
        "backgroundtransferhost.exe",
        Known {
            label: "Microsoft Store download",
            advice: "The Microsoft Store was downloading or installing something in the \
                     background. It finishes on its own.",
        },
    ),
];

/// The friendly name for a background program, when heatlog knows one.
pub fn known_background(exe: &str) -> Option<&'static Known> {
    let exe = exe.trim().to_ascii_lowercase();
    KNOWN
        .iter()
        .find(|(name, _)| *name == exe)
        .map(|(_, known)| known)
}

/// A named background job is worth mentioning at a lower bar than an
/// unknown one: a sync client at 4% of the processor is also hammering
/// the disk, which is what actually stutters.
const KNOWN_PCT: f32 = 3.0;
const UNKNOWN_PCT: f32 = 10.0;

/// Reads the session for things that plausibly explain its slow moments.
/// An empty list means nothing stood out, not that nothing happened.
pub fn causes(session: &Session, summary: &Summary) -> Vec<Cause> {
    let slow = super::slowdowns::slow_flags(session);
    if !slow.iter().any(|&s| s) {
        return Vec::new();
    }
    let mut causes = Vec::new();

    // Heat and power limits come straight from the driver.
    if let Some(gpu) = &summary.gpu {
        let thermal: u64 = gpu
            .throttle
            .iter()
            .flatten()
            .filter(|t| t.reason.contains("thermal") || t.reason.contains("slowdown"))
            .map(|t| t.seconds)
            .sum();
        if thermal > 0 {
            causes.push(Cause {
                headline: "Heat".to_string(),
                detail: format!(
                    "The graphics chip reached its temperature limit and slowed down to \
                     protect itself, for {} in total. Peak {:.0} °C.",
                    super::fmt_time(thermal),
                    gpu.temp_c.as_ref().map_or(0.0, |t| t.peak)
                ),
            });
        }
        let power: u64 = gpu
            .throttle
            .iter()
            .flatten()
            .filter(|t| t.reason.contains("power"))
            .map(|t| t.seconds)
            .sum();
        if power > 0 {
            causes.push(Cause {
                headline: "Power limit".to_string(),
                detail: format!(
                    "The graphics chip was held back by its power limit for {}. This is \
                     normal on a laptop, and a higher performance mode may raise it.",
                    super::fmt_time(power)
                ),
            });
        }
    }

    if summary.cooling == Cooling::AtLimit {
        causes.push(Cause {
            headline: "Cooling limit".to_string(),
            detail: "The fans were already at full speed, so the machine was cooling as hard \
                     as it can. Clearing dust or raising the laptop can help a little; \
                     nothing else will."
                .to_string(),
        });
    } else if summary.cooling == Cooling::FansHeldBack {
        causes.push(Cause {
            headline: "Fans held back".to_string(),
            detail: "Things slowed down while the fans still had room to spin faster. A fan \
                     curve or power plan may be limiting them - the laptop maker's utility \
                     is where to look."
                .to_string(),
        });
    }

    // A background program that was busy while things were slow. Ones
    // heatlog can name are reported as what they are, not as an exe.
    for (name, cpu_pct) in busiest_during(session, &slow, summary.game.as_deref())
        .into_iter()
        .filter(|(name, cpu_pct)| match known_background(name) {
            Some(_) => *cpu_pct >= KNOWN_PCT,
            None => *cpu_pct >= UNKNOWN_PCT,
        })
        .take(3)
    {
        match known_background(&name) {
            Some(known) => causes.push(Cause {
                headline: known.label.to_string(),
                detail: format!(
                    "{} ({name}) was using about {cpu_pct:.0}% of the processor during the \
                     slow moments. {}",
                    known.label, known.advice
                ),
            }),
            None => causes.push(Cause {
                headline: format!("Background app: {name}"),
                detail: format!(
                    "{name} was using about {cpu_pct:.0}% of the processor during the slow \
                     moments. Closing it before playing may help."
                ),
            }),
        }
    }

    causes.extend(power_causes(session, &slow, summary));

    if let Some(total) = summary.ram_total_mib.filter(|total| *total > 0) {
        let share = summary.ram_peak_mib as f64 / total as f64;
        if share >= 0.9 {
            causes.push(Cause {
                headline: "Memory nearly full".to_string(),
                detail: format!(
                    "Memory use peaked at {:.0}% of what the machine has. When it runs out, \
                     Windows starts using the disk instead, which stutters.",
                    share * 100.0
                ),
            });
        }
    }
    causes
}

/// Running on battery, or in a power-saving mode, is a slowdown cause
/// that no temperature shows: Windows and the firmware simply give the
/// hardware less to spend.
fn power_causes(session: &Session, slow: &[bool], summary: &Summary) -> Vec<Cause> {
    let Some(power) = &summary.power else {
        return Vec::new();
    };
    let mut causes = Vec::new();

    // Only blame the battery if it was actually on battery while things
    // were slow - a session that started unplugged and got plugged in
    // before the trouble is not this.
    let slow_on_battery = session
        .samples
        .iter()
        .zip(slow)
        .filter(|(_, &is_slow)| is_slow)
        .filter_map(|(sample, _)| sample.power.as_ref())
        .filter(|power| power.on_battery)
        .count();
    if slow_on_battery > 0 {
        let when = match power
            .source_changes
            .iter()
            .find(|(_, to_battery)| *to_battery)
        {
            Some((at, _)) => format!(" The charger came out at {}.", super::fmt_time(*at)),
            None => String::new(),
        };
        causes.push(Cause {
            headline: "Running on battery".to_string(),
            detail: format!(
                "The machine was on battery during the slow moments.{when} On battery a laptop \
                 gives its processor and graphics chip far less power than it does plugged in, \
                 so this alone can explain a slow session. Plugging in is the fix."
            ),
        });
    }

    // An efficiency power mode does the same thing more quietly.
    if let Some(mode) = power.mode().filter(|mode| saves_power(mode)) {
        causes.push(Cause {
            headline: format!("Windows power mode: {mode}"),
            detail: format!(
                "Windows was set to \"{mode}\", which deliberately holds the processor back to \
                 save energy. Settings > System > Power has the slider; \"Balanced\" or \"Best \
                 performance\" gives the hardware its full range."
            ),
        });
    }
    causes
}

/// The Windows power modes and plans that trade speed for battery life.
/// Balanced is not one of them, so it is never blamed.
fn saves_power(mode: &str) -> bool {
    let mode = mode.to_ascii_lowercase();
    mode.contains("efficiency") || mode.contains("saver")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report;
    use crate::session::{CpuSample, GpuSample, ProcSample, Sample, SessionMeta};

    fn sample(i: i64, throttle: &[&str], procs: &[(&str, f32)], ram_mib: u64) -> Sample {
        Sample {
            t_ms: i * 1000,
            cpu: CpuSample {
                usage_pct: 50.0,
                per_core_mhz: vec![4000],
                per_core_usage: vec![50.0],
            },
            gpu: Some(GpuSample {
                temp_c: Some(86),
                core_mhz: Some(2400),
                mem_mhz: Some(8000),
                util_pct: 98,
                mem_util_pct: Some(60),
                power_w: Some(110.0),
                vram_used_mib: 6000,
                throttle: Some(throttle.iter().map(|t| t.to_string()).collect()),
                ..Default::default()
            }),
            gpu2: None,
            cpu_temp_c: Some(75.0),
            ram_used_mib: ram_mib,
            fans: vec![crate::session::Fan {
                name: "CPU Fan".into(),
                rpm: 5000,
            }],
            power: None,
            fps: None,
            front: None,
            top_procs: procs
                .iter()
                .map(|(name, cpu_pct)| ProcSample {
                    name: (*name).to_string(),
                    cpu_pct: *cpu_pct,
                    ram_mib: 500,
                })
                .collect(),
        }
    }

    /// The same sample, recorded on battery in a given Windows mode.
    fn powered(mut sample: Sample, on_battery: bool, mode: &str) -> Sample {
        sample.power = Some(crate::session::PowerSample {
            on_battery,
            battery_pct: Some(62),
            mode: Some(mode.to_string()),
        });
        sample
    }

    fn session(samples: Vec<Sample>) -> Session {
        Session {
            meta: SessionMeta {
                started: chrono::Local::now(),
                interval_secs: 1,
                cpu_name: "test".into(),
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
    fn a_busy_background_app_during_a_slowdown_is_suggested() {
        let samples = (0..40)
            .map(|i| {
                let throttling: &[&str] = if (10..20).contains(&i) {
                    &["thermal limit (hardware)"]
                } else {
                    &[]
                };
                // The game is always busy; the browser only during the
                // throttled stretch.
                let procs: &[(&str, f32)] = if (10..20).contains(&i) {
                    &[("Game.exe", 60.0), ("chrome.exe", 32.0)]
                } else {
                    &[("Game.exe", 60.0)]
                };
                sample(i, throttling, procs, 8_000)
            })
            .collect();
        let session = session(samples);
        let summary = report::analyze(&session).unwrap();
        let found = causes(&session, &summary);
        let headlines: Vec<&str> = found.iter().map(|c| c.headline.as_str()).collect();

        assert!(headlines.contains(&"Heat"), "{headlines:?}");
        assert!(
            headlines.iter().any(|h| h.contains("chrome.exe")),
            "{headlines:?}"
        );
        // The game itself is never blamed for being busy.
        assert!(
            !headlines.iter().any(|h| h.contains("Game.exe")),
            "{headlines:?}"
        );
    }

    #[test]
    fn windows_update_is_named_instead_of_its_exe() {
        let samples = (0..40)
            .map(|i| {
                let throttling: &[&str] = if (10..30).contains(&i) {
                    &["power limit (software)"]
                } else {
                    &[]
                };
                let procs: &[(&str, f32)] = if (10..30).contains(&i) {
                    &[("Game.exe", 55.0), ("TiWorker.exe", 24.0)]
                } else {
                    &[("Game.exe", 55.0)]
                };
                sample(i, throttling, procs, 8_000)
            })
            .collect();
        let session = session(samples);
        let summary = report::analyze(&session).unwrap();
        let found = causes(&session, &summary);

        let update = found
            .iter()
            .find(|c| c.headline == "Windows Update" && c.fixes() == ["game-mode"])
            .unwrap_or_else(|| {
                panic!(
                    "{:?}",
                    found.iter().map(|c| &c.headline).collect::<Vec<_>>()
                )
            });
        // The exe is still there for anyone who wants it, but the
        // headline is what the thing actually is.
        assert!(update.detail.contains("TiWorker.exe"), "{}", update.detail);
        assert!(
            update.detail.contains("pausing updates"),
            "{}",
            update.detail
        );
    }

    #[test]
    fn a_quiet_sync_client_still_counts_but_a_quiet_stranger_does_not() {
        // 4% of the processor: under the bar for an unknown program,
        // over it for a sync client, which is also busy on the disk.
        assert!(known_background("OneDrive.exe").is_some());
        assert!(known_background("onedrive.exe").is_some());
        assert!(known_background("somegame.exe").is_none());
        const { assert!(KNOWN_PCT < UNKNOWN_PCT) };

        let samples = (0..40)
            .map(|i| {
                let throttling: &[&str] = if i >= 10 {
                    &["thermal limit (hardware)"]
                } else {
                    &[]
                };
                let procs: &[(&str, f32)] = &[
                    ("Game.exe", 60.0),
                    ("OneDrive.exe", 4.0),
                    ("mystery.exe", 4.0),
                ];
                sample(i, throttling, procs, 8_000)
            })
            .collect();
        let session = session(samples);
        let summary = report::analyze(&session).unwrap();
        let headlines: Vec<String> = causes(&session, &summary)
            .into_iter()
            .map(|c| c.headline)
            .collect();
        assert!(
            headlines.iter().any(|h| h == "OneDrive sync"),
            "{headlines:?}"
        );
        assert!(
            !headlines.iter().any(|h| h.contains("mystery.exe")),
            "{headlines:?}"
        );
    }

    #[test]
    fn a_session_that_ran_on_battery_says_so() {
        let samples = (0..40)
            .map(|i| {
                let throttling: &[&str] = if i >= 20 {
                    &["power limit (software)"]
                } else {
                    &[]
                };
                let base = sample(i, throttling, &[("Game.exe", 60.0)], 8_000);
                // Plugged in for the first half, unplugged for the rest,
                // which is when things got slow.
                powered(base, i >= 15, "Best power efficiency")
            })
            .collect();
        let session = session(samples);
        let summary = report::analyze(&session).unwrap();

        let power = summary.power.as_ref().expect("power recorded");
        assert_eq!(power.source_changes, vec![(15, true)]);
        assert_eq!(power.on_battery_secs, 25);
        assert!(!power.always_on_battery());

        let found = causes(&session, &summary);
        let battery = found
            .iter()
            .find(|c| c.headline == "Running on battery")
            .unwrap_or_else(|| {
                panic!(
                    "{:?}",
                    found.iter().map(|c| &c.headline).collect::<Vec<_>>()
                )
            });
        assert!(battery.detail.contains("0:15"), "{}", battery.detail);
        assert!(
            found
                .iter()
                .any(|c| c.headline.contains("Best power efficiency")),
            "{:?}",
            found.iter().map(|c| &c.headline).collect::<Vec<_>>()
        );
    }

    #[test]
    fn being_plugged_in_on_balanced_is_never_blamed() {
        let samples = (0..40)
            .map(|i| {
                let throttling: &[&str] = if i >= 20 {
                    &["thermal limit (hardware)"]
                } else {
                    &[]
                };
                powered(
                    sample(i, throttling, &[("Game.exe", 60.0)], 8_000),
                    false,
                    "Balanced",
                )
            })
            .collect();
        let session = session(samples);
        let summary = report::analyze(&session).unwrap();
        let headlines: Vec<String> = causes(&session, &summary)
            .into_iter()
            .map(|c| c.headline)
            .collect();
        assert!(
            !headlines.iter().any(|h| h.contains("battery")),
            "{headlines:?}"
        );
        assert!(
            !headlines.iter().any(|h| h.contains("power mode")),
            "{headlines:?}"
        );
        // Balanced is a normal setting, not a fault; a saving one is.
        assert!(!saves_power("Balanced"));
        assert!(saves_power("Best power efficiency"));
        assert!(saves_power("Power saver"));
    }

    #[test]
    fn a_quiet_session_suggests_nothing() {
        let samples = (0..30)
            .map(|i| sample(i, &[], &[("Game.exe", 40.0)], 8_000))
            .collect();
        let session = session(samples);
        let summary = report::analyze(&session).unwrap();
        assert!(causes(&session, &summary).is_empty());
    }

    #[test]
    fn full_memory_is_called_out() {
        let samples = (0..30)
            .map(|i| {
                let throttling: &[&str] = if i > 5 {
                    &["power limit (software)"]
                } else {
                    &[]
                };
                sample(i, throttling, &[("Game.exe", 40.0)], 15_000)
            })
            .collect();
        let session = session(samples);
        let summary = report::analyze(&session).unwrap();
        let headlines: Vec<String> = causes(&session, &summary)
            .into_iter()
            .map(|c| c.headline)
            .collect();
        assert!(
            headlines.iter().any(|h| h == "Power limit"),
            "{headlines:?}"
        );
        assert!(
            headlines.iter().any(|h| h == "Memory nearly full"),
            "{headlines:?}"
        );
    }

    #[test]
    fn every_fix_names_an_optimise_card() {
        for headline in [
            "Power limit",
            "Windows power mode: Best power efficiency",
            "Windows Update",
        ] {
            let cause = Cause {
                headline: headline.into(),
                detail: String::new(),
            };
            assert!(!cause.fixes().is_empty(), "{headline}");
            for id in cause.fixes() {
                assert!(crate::optimise::find(id).is_some(), "{id}");
            }
        }
    }
}
