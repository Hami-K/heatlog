//! Background thread owning the sensors (WMI handles must stay on one
//! thread): samples every second for the live view, and doubles as the
//! recording engine when told to.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use eframe::egui;
use sysinfo::{Pid, System};

use heatlog::capabilities::Capabilities;
use heatlog::config::{self, Config};
use heatlog::recorder::{self, Sensors};
use heatlog::sensors::cpu_temp::{self, Availability, Throttle};
use heatlog::sensors::gpu::GpuInfo;
use heatlog::sensors::presentmon::{self, FpsState};
use heatlog::session::{Sample, SessionWriter};

pub enum Cmd {
    Record,
    Stop,
    SetAuto(bool),
    /// Re-run temperature-source detection (the setup page's Check again).
    Reprobe,
    /// A different PawnIO is installed: check it is safe again.
    CheckDriver,
    Settings {
        games: Vec<String>,
        interval_secs: u64,
    },
}

pub struct Info {
    pub cpu_name: String,
    /// The main GPU and, on a machine that has one, the second GPU beside
    /// it. Kept whole rather than reduced to a name: the page has to say
    /// where the numbers come from and what this GPU cannot report.
    pub gpu: Option<GpuInfo>,
    pub gpu2: Option<GpuInfo>,
    pub ram_total_mib: u64,
    pub cpu_temp_source: Option<&'static str>,
    /// Where this CPU starts slowing itself down, when the source knows.
    pub cpu_throttle: Option<Throttle>,
    /// Which app fan speeds come from, when not the temperature source.
    pub fan_source: Option<&'static str>,
    pub games: Vec<String>,
    pub interval_secs: u64,
    pub avail: Availability,
    /// Whether frames per second are being read, and if not, why not.
    pub fps: FpsState,
    /// Set when PresentMon could not be downloaded.
    pub fps_error: Option<String>,
    /// What this run can use: elevation, PawnIO, PresentMon.
    pub caps: Capabilities,
}

pub enum Event {
    Ready(Box<Info>),
    Tick(Box<Sample>),
    RecordingStarted {
        game: Option<String>,
        /// When it began: the window may only hear of it later, after
        /// sitting hidden in the tray.
        started: Instant,
    },
    RecordingStopped {
        path: PathBuf,
        samples: u64,
    },
    /// Stopped so soon that nothing was worth saving; the file is gone.
    RecordingDiscarded,
    Error(String),
    Hint(String),
    /// What the last hint was about has come right, or is being looked at
    /// again; it should not stay on screen.
    HintResolved,
}

pub fn spawn(ctx: egui::Context) -> (Sender<Cmd>, Receiver<Event>) {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (event_tx, event_rx) = mpsc::channel();
    std::thread::spawn(move || run(ctx, cmd_rx, event_tx));
    (cmd_tx, event_rx)
}

/// A recording this short is a mis-click or a crash-landed game launch,
/// not a session worth keeping: two samples is the minimum any chart or
/// verdict can be built from.
const MIN_SAMPLES: u64 = 2;
const MIN_DURATION: Duration = Duration::from_secs(10);

fn too_short(samples: u64, elapsed: Duration) -> bool {
    samples < MIN_SAMPLES || elapsed < MIN_DURATION
}

struct Recording {
    writer: SessionWriter,
    started: Instant,
    samples: u64,
    game: Option<(Pid, String)>,
    /// Ticks since the last appended sample: the live view always samples
    /// every second, but the session keeps the configured interval.
    since_append: u64,
}

fn run(ctx: egui::Context, cmds: Receiver<Cmd>, events: Sender<Event>) {
    let send = |event: Event| {
        let _ = events.send(event);
        ctx.request_repaint();
    };

    let mut cfg = match config::load_or_create() {
        Ok(cfg) => cfg,
        Err(e) => {
            send(Event::Error(format!("config: {e:#}")));
            Config::default()
        }
    };
    let sessions_dir = cfg
        .sessions_dir()
        .unwrap_or_else(|_| PathBuf::from("sessions"));

    // Checks published advisories and heatlog's own blocked-version
    // list for the installed PawnIO driver. On the network, so never on
    // the way to the first sample: whatever the last check decided is
    // what this run starts with.
    let mut safety = heatlog::driver_safety::refresh_in_background(&cfg);
    let mut caps = Capabilities::detect(&cfg);
    let mut sensors = Sensors::init(&cfg, &caps);
    let mut waiting = cpu_temp::Waiting::default();
    let info = |sensors: &Sensors,
                cfg: &Config,
                caps: &Capabilities,
                fps_error: &Option<String>,
                waiting: &mut cpu_temp::Waiting| {
            Event::Ready(Box::new(Info {
                cpu_name: sensors.cpu_name().to_string(),
                gpu: sensors.gpu_info().cloned(),
                gpu2: sensors.gpu2_info().cloned(),
                ram_total_mib: sensors.ram_total_mib(),
                cpu_temp_source: sensors.cpu_temp_source(),
                cpu_throttle: sensors.cpu_throttle(),
                fan_source: sensors.fan_source(),
                games: cfg.games.clone(),
                interval_secs: cfg.interval_secs.max(1),
                avail: cpu_temp::availability(cfg, caps, waiting),
                fps: sensors.fps_state(),
                fps_error: fps_error.clone(),
                caps: caps.clone(),
            }))
        };
    // PresentMon is fetched off this thread, and only when it could run:
    // a download that cannot be used would be wasted.
    let (fps_tx, fps_rx) = mpsc::channel();
    let fetch_presentmon = |cfg: &Config, caps: &Capabilities| {
        if cfg.record_fps && caps.elevated && !caps.presentmon_downloaded {
            let tx = fps_tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(presentmon::ensure().map_err(|e| format!("{e:#}")));
            });
        }
    };
    fetch_presentmon(&cfg, &caps);
    let mut fps_error: Option<String> = None;
    send(info(&sensors, &cfg, &caps, &fps_error, &mut waiting));

    let mut auto = false;
    let mut sys = System::new();
    let mut recording: Option<Recording> = None;
    let mut temp_worked = false;
    let mut hinted = false;
    let mut throttle = sensors.cpu_throttle();
    let mut alerter = crate::alert::Alerter::default();
    let started = Instant::now();
    let mut tick: u32 = 1;

    loop {
        // Absolute schedule, like the CLI: read time must not stretch the
        // interval.
        let mut target = started + Duration::from_secs(1) * tick;
        let now = Instant::now();
        while target <= now {
            tick += 1;
            target = started + Duration::from_secs(1) * tick;
        }
        std::thread::sleep(target - now);
        tick += 1;

        loop {
            match cmds.try_recv() {
                Ok(Cmd::Record) => start_recording(
                    &mut recording,
                    &sensors,
                    &sessions_dir,
                    cfg.interval_secs.max(1),
                    None,
                    &send,
                ),
                Ok(Cmd::Stop) => stop_recording(&mut recording, &send),
                Ok(Cmd::SetAuto(enabled)) => auto = enabled,
                Ok(Cmd::Reprobe) => {
                    // Settings may have just changed which source to
                    // use, or which to leave alone.
                    if let Ok(fresh) = heatlog::config::load_or_create() {
                        cfg = fresh;
                    }
                    // The safety check may have been switched on or off.
                    caps = Capabilities::detect(&cfg);
                    sensors.set_capabilities(&caps);
                    sensors.reprobe_temp(&cfg);
                    sensors.set_record_fps(cfg.record_fps);
                    sensors.set_games(&cfg.games);
                    fetch_presentmon(&cfg, &caps);
                    temp_worked = false;
                    if hinted {
                        hinted = false;
                        send(Event::HintResolved);
                    }
                    send(info(&sensors, &cfg, &caps, &fps_error, &mut waiting));
                }
                Ok(Cmd::CheckDriver) => {
                    safety = heatlog::driver_safety::refresh_in_background(&cfg);
                }
                Ok(Cmd::Settings {
                    games,
                    interval_secs,
                }) => {
                    cfg.games = games;
                    cfg.interval_secs = interval_secs;
                    sensors.set_games(&cfg.games);
                    send(info(&sensors, &cfg, &caps, &fps_error, &mut waiting));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return, // UI closed
            }
        }

        // Someone starting HWiNFO or LibreHardwareMonitor should not have
        // to come back and press a button: look again now and then until a
        // source turns up. The same applies to the driver-safety check
        // that runs in the background at start-up: when it clears PawnIO,
        // heatlog moves to the better source on its own.
        if let Ok(status) = safety.try_recv() {
            caps.pawnio = status;
            sensors.set_capabilities(&caps);
        }
        let sample = sensors.read_sample();
        match sample.cpu_temp_c {
            Some(_) => {
                temp_worked = true;
                if hinted {
                    hinted = false;
                    send(Event::HintResolved);
                }
            }
            None if temp_worked && !hinted => {
                hinted = true;
                // HWiNFO's free version switches shared memory off after
                // 12 hours of use, which otherwise just looks broken.
                send(Event::Hint(match sensors.cpu_temp_source() {
                    Some("HWiNFO") => "HWiNFO stopped sharing sensors. Re-enable Shared Memory \
                         Support in HWiNFO's settings (the free version turns it off after 12 \
                         hours), then use Check again on the Settings page."
                        .to_string(),
                    _ => "The CPU temperature source stopped responding.".to_string(),
                }));
            }
            None => {}
        }

        if recording.is_some() && cfg.heat_alerts {
            let hot = crate::alert::hot(
                &sample,
                sensors.cpu_throttle().map(|t| t.celsius),
                sensors.gpu_info().and_then(|g| g.slowdown_c),
            );
            let hwnd = crate::alert::WINDOW.load(Ordering::SeqCst);
            if let Some(text) = alerter.check(hot, Instant::now()) {
                if hwnd != 0 {
                    crate::alert::notify(hwnd, "heatlog: running hot", &text);
                }
            }
        }
        if let Some(rec) = &mut recording {
            rec.since_append += 1;
            let due = rec.since_append >= cfg.interval_secs.max(1);
            if due {
                rec.since_append = 0;
                if let Err(e) = rec.writer.append(&sample) {
                    send(Event::Error(format!("recording failed: {e:#}")));
                    stop_recording(&mut recording, &send);
                } else {
                    rec.samples += 1;
                }
            }
            if let Some(rec) = &recording {
                let game_gone = rec
                    .game
                    .as_ref()
                    .is_some_and(|(pid, _)| !heatlog::recorder::still_running(&mut sys, *pid));
                if game_gone {
                    stop_recording(&mut recording, &send);
                }
            }
        } else if auto && !cfg.games.is_empty() {
            if let Some(found) = recorder::scan_for_game(&mut sys, &cfg.games) {
                start_recording(
                    &mut recording,
                    &sensors,
                    &sessions_dir,
                    cfg.interval_secs.max(1),
                    Some(found),
                    &send,
                );
            }
        }
        // A hidden window draws nothing and so would never take these:
        // they would pile up for as long as heatlog sat in the tray.
        if !crate::tray::HIDDEN.load(Ordering::SeqCst) {
            send(Event::Tick(Box::new(sample)));
        }

        // After the sample is out, so a slow look for a source is absorbed
        // by the wait for the next tick instead of delaying a reading.
        let pinned = cfg.temp_source.trim().to_ascii_lowercase();
        let could_do_better = sensors.cpu_temp_source().is_none()
            || (sensors.cpu_temp_source() != Some("PawnIO")
                && matches!(pinned.as_str(), "" | "auto" | "pawnio")
                && caps.pawnio_usable());
        // PresentMon arriving, or stopping: start it (again) when it can
        // run, and tell the window either way.
        if let Ok(result) = fps_rx.try_recv() {
            caps.presentmon_downloaded |= result.is_ok();
            fps_error = result.err();
            sensors.set_capabilities(&caps);
            send(info(&sensors, &cfg, &caps, &fps_error, &mut waiting));
        } else if sensors.fps_state() == FpsState::Stopped && tick.is_multiple_of(15) {
            sensors.start_fps();
            send(info(&sensors, &cfg, &caps, &fps_error, &mut waiting));
        }

        // A source that is still starting is looked at every few seconds,
        // and the window hears each time, so it moves from "Starting" to
        // the source or to the real problem without a restart.
        let starting = waiting.told().is_some();
        let every = if starting { 3 } else { 15 };
        if could_do_better && tick.is_multiple_of(every) {
            sensors.reprobe_temp(&cfg);
            if sensors.cpu_temp_source().is_some() || starting {
                send(info(&sensors, &cfg, &caps, &fps_error, &mut waiting));
            }
        } else if tick.is_multiple_of(15) {
            // A limit changed in a tool like Legion Toolkit, mid-run.
            let now = sensors.cpu_throttle();
            if now != throttle {
                throttle = now;
                send(info(&sensors, &cfg, &caps, &fps_error, &mut waiting));
            }
        }
    }
}

fn start_recording(
    recording: &mut Option<Recording>,
    sensors: &Sensors,
    sessions_dir: &std::path::Path,
    interval_secs: u64,
    game: Option<(Pid, String)>,
    send: &impl Fn(Event),
) {
    if recording.is_some() {
        return;
    }
    let game_name = game.as_ref().map(|(_, name)| name.clone());
    let meta = sensors.session_meta(interval_secs, game_name.clone());
    match SessionWriter::create(sessions_dir, &meta) {
        Ok(writer) => {
            *recording = Some(Recording {
                writer,
                started: Instant::now(),
                samples: 0,
                game,
                since_append: interval_secs.saturating_sub(1), // record promptly
            });
            crate::tray::RECORDING.store(true, std::sync::atomic::Ordering::SeqCst);
            send(Event::RecordingStarted {
                game: game_name,
                started: Instant::now(),
            });
        }
        Err(e) => send(Event::Error(format!("could not start recording: {e:#}"))),
    }
}

fn stop_recording(recording: &mut Option<Recording>, send: &impl Fn(Event)) {
    let Some(rec) = recording.take() else {
        return;
    };
    let path = rec.writer.path().to_path_buf();
    let (samples, elapsed) = (rec.samples, rec.started.elapsed());
    crate::tray::RECORDING.store(false, std::sync::atomic::Ordering::SeqCst);
    // Dropping the writer first closes the file, so it can be deleted.
    drop(rec);
    if too_short(samples, elapsed) {
        heatlog::session::discard(&path);
        send(Event::RecordingDiscarded);
        return;
    }
    send(Event::RecordingStopped { path, samples });
}

#[cfg(test)]
mod tests {
    use super::{too_short, Duration};

    #[test]
    fn only_a_real_session_is_kept() {
        // A mis-click: stopped after a second or two.
        assert!(too_short(1, Duration::from_secs(1)));
        assert!(too_short(2, Duration::from_secs(4)));
        // Long enough, but the recording interval was slower than it.
        assert!(too_short(1, Duration::from_secs(30)));
        // The shortest session worth keeping.
        assert!(!too_short(2, Duration::from_secs(10)));
        assert!(!too_short(120, Duration::from_secs(120)));
    }
}
