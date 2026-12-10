//! Recording engine shared by frontends: sensor setup, per-tick sampling,
//! session writing and game watching. Frontends own the loop, the timing
//! and all display.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Result;
use chrono::{Local, Utc};
use sysinfo::{Pid, ProcessesToUpdate, System};

use crate::capabilities::Capabilities;
use crate::config::Config;
use crate::sensors::cpu::CpuSensor;
use crate::sensors::cpu_temp::{self, CpuTempSource, Throttle};
use crate::sensors::gpu::{self, GpuInfo, GpuSource};
use crate::sensors::presentmon::{FpsState, FpsWatch};
use crate::sensors::processes::ProcessWatch;
use crate::session::{Sample, SessionMeta, SessionWriter};

/// All sensors behind one handle, usable for live monitoring without
/// recording anything. Create and use it on one thread: the WMI handles
/// stay on it.
pub struct Sensors {
    /// Every GPU worth showing, the one a game runs on first. Usually one;
    /// two on a laptop with both an integrated and a dedicated GPU.
    gpus: Vec<Box<dyn GpuSource>>,
    cpu: CpuSensor,
    temp_source: Option<Box<dyn CpuTempSource>>,
    /// A second source, asked for fan speeds only when the temperature
    /// source reports none (laptops, where LibreHardwareMonitor sees no
    /// fan chip but HWiNFO reads the embedded controller).
    fan_source: Option<Box<dyn CpuTempSource>>,
    /// None when the user has turned process recording off.
    processes: Option<ProcessWatch>,
    cpu_name: String,
    ram_total_mib: u64,
    /// PresentMon, while it runs: only ever when heatlog is elevated.
    fps: Option<FpsWatch>,
    record_fps: bool,
    /// The configured games: the only programs, besides a fullscreen one in
    /// front, whose frames count as FPS.
    games: Vec<String>,
    front: crate::sensors::focus::FrontWatch,
    caps: Capabilities,
}

impl Sensors {
    /// The first init on a machine can take a few seconds (WMI/COM
    /// startup, temperature source probing).
    pub fn init(cfg: &Config, caps: &Capabilities) -> Self {
        let gpus = gpu::detect();
        let mut cpu = CpuSensor::new();
        let mut temp_source = cpu_temp::detect(cfg, caps);
        let fan_source = fan_source_for(&cfg.lhm_url, &mut temp_source);
        let first_read = cpu.read();
        let mut sensors = Self {
            gpus,
            cpu,
            temp_source,
            fan_source,
            processes: cfg.record_processes.then(ProcessWatch::new),
            cpu_name: first_read.name,
            ram_total_mib: first_read.ram_total_mib,
            fps: None,
            record_fps: cfg.record_fps,
            games: cfg.games.clone(),
            front: Default::default(),
            caps: caps.clone(),
        };
        sensors.start_fps();
        sensors
    }

    /// Starts PresentMon when it can run and is not running yet. Never
    /// asks for elevation: without it this simply does nothing.
    pub fn start_fps(&mut self) {
        if self.fps.is_none() && self.record_fps && self.caps.presentmon_usable() {
            self.fps = FpsWatch::start().ok();
        }
    }

    /// What this run can use changed: the safety check finished, or
    /// PresentMon arrived.
    pub fn set_capabilities(&mut self, caps: &Capabilities) {
        self.caps = caps.clone();
        self.start_fps();
    }

    /// Switches frame reading on or off, as Settings asks.
    pub fn set_record_fps(&mut self, on: bool) {
        self.record_fps = on;
        if on {
            self.start_fps();
        } else {
            self.fps = None;
        }
    }

    pub fn set_games(&mut self, games: &[String]) {
        self.games = games.to_vec();
    }

    /// Whether frames per second are being read, and if not, why not.
    pub fn fps_state(&self) -> FpsState {
        match (self.record_fps, self.caps.elevated) {
            (false, _) => FpsState::Off,
            (true, false) => FpsState::NeedsAdmin,
            _ if self.fps.is_some() => FpsState::Running,
            _ if !self.caps.presentmon_downloaded => FpsState::NotDownloaded,
            _ => FpsState::Stopped,
        }
    }

    pub fn gpu_available(&self) -> bool {
        !self.gpus.is_empty()
    }

    /// The main GPU: the dedicated one where there is a pair.
    pub fn gpu_info(&self) -> Option<&GpuInfo> {
        self.gpus.first().map(|gpu| gpu.info())
    }

    /// The second GPU, kept separate so its numbers are never mixed into
    /// the main one's.
    pub fn gpu2_info(&self) -> Option<&GpuInfo> {
        self.gpus.get(1).map(|gpu| gpu.info())
    }

    pub fn cpu_name(&self) -> &str {
        &self.cpu_name
    }

    pub fn ram_total_mib(&self) -> u64 {
        self.ram_total_mib
    }

    pub fn cpu_temp_source(&self) -> Option<&'static str> {
        self.temp_source.as_ref().map(|s| s.label())
    }

    /// Where the CPU starts slowing itself down, when the temperature
    /// source knows it.
    pub fn cpu_throttle(&self) -> Option<Throttle> {
        self.temp_source.as_ref().and_then(|s| s.throttle())
    }

    /// Looks for a temperature source again, after the user has started or
    /// configured one.
    pub fn reprobe_temp(&mut self, cfg: &Config) {
        self.temp_source = cpu_temp::detect(cfg, &self.caps);
        self.fan_source = fan_source_for(&cfg.lhm_url, &mut self.temp_source);
    }

    /// Which app the fan speeds come from, when it is not the temperature
    /// source.
    pub fn fan_source(&self) -> Option<&'static str> {
        self.fan_source.as_ref().map(|s| s.label())
    }

    /// Reads all sensors once. Call at the sampling interval; shorter gaps
    /// make the delta-based counters meaningless.
    pub fn read_sample(&mut self) -> Sample {
        let cpu_snap = self.cpu.read();
        let mut gpus = self.gpus.iter_mut().map(|gpu| gpu.read().ok());
        let gpu_snap = gpus.next().flatten();
        let gpu2_snap = gpus.next().flatten();
        let mut reading = self
            .temp_source
            .as_mut()
            .and_then(|source| source.read().ok())
            .unwrap_or_default();
        if reading.fans.is_empty() {
            if let Some(fans) = self.fan_source.as_mut().and_then(|s| s.read().ok()) {
                reading.fans = fans.fans;
            }
        }
        let top_procs = self
            .processes
            .as_mut()
            .map(|watch| watch.top(5))
            .unwrap_or_default();
        // Two unprivileged calls, and the only way a report can tell
        // "slow because it is on battery" from "slow because it is hot".
        let power = crate::sensors::power::read();
        if self.fps.as_mut().is_some_and(|watch| !watch.running()) {
            self.fps = None;
        }
        let mut sample = Sample::new(
            Utc::now(),
            cpu_snap,
            gpu_snap,
            gpu2_snap,
            reading,
            top_procs,
            power,
        );
        sample.fps = self.fps.as_mut().and_then(|watch| watch.take(&self.games));
        sample.front = self.front.read(&self.games);
        sample
    }

    pub fn session_meta(&self, interval_secs: u64, game: Option<String>) -> SessionMeta {
        SessionMeta {
            started: Local::now(),
            interval_secs,
            cpu_name: self.cpu_name.clone(),
            ram_total_mib: Some(self.ram_total_mib),
            gpu_name: self.gpu_info().map(|g| g.name.clone()),
            vram_total_mib: self.gpu_info().and_then(|g| g.vram_total_mib),
            gpu_source: self.gpu_info().map(|g| g.source.to_string()),
            gpu2_name: self.gpu2_info().map(|g| g.name.clone()),
            cpu_temp_source: self.cpu_temp_source().map(str::to_string),
            game,
            tracks_front: true,
        }
    }
}

/// A fan source is only worth probing when the temperature source has no
/// fans of its own: a second app is a second thing the user has to keep
/// running.
fn fan_source_for(
    lhm_url: &str,
    temp: &mut Option<Box<dyn CpuTempSource>>,
) -> Option<Box<dyn CpuTempSource>> {
    let label = temp.as_ref().map(|s| s.label());
    let temp_has_fans = temp
        .as_mut()
        .and_then(|source| source.read().ok())
        .is_some_and(|reading| !reading.fans.is_empty());
    if temp_has_fans {
        return None;
    }
    cpu_temp::detect_fans(lhm_url, label)
}

pub struct Recorder {
    sensors: Sensors,
    writer: SessionWriter,
    game: Option<(Pid, String)>,
    process_watch: System,
    count: u64,
}

pub struct Step {
    pub sample: Sample,
    /// The watched game's name when it has exited; stop after this step.
    pub game_exited: Option<String>,
}

impl Recorder {
    pub fn start(
        cfg: &Config,
        sessions_dir: &Path,
        interval_secs: u64,
        game: Option<(Pid, String)>,
    ) -> Result<Self> {
        let sensors = Sensors::init(cfg, &Capabilities::detect(cfg));
        let meta = sensors.session_meta(interval_secs, game.as_ref().map(|(_, n)| n.clone()));
        let writer = SessionWriter::create(sessions_dir, &meta)?;
        Ok(Self {
            sensors,
            writer,
            game,
            process_watch: System::new(),
            count: 0,
        })
    }

    pub fn gpu_available(&self) -> bool {
        self.sensors.gpu_available()
    }

    pub fn cpu_temp_source(&self) -> Option<&'static str> {
        self.sensors.cpu_temp_source()
    }

    pub fn path(&self) -> &Path {
        self.writer.path()
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    /// Reads all sensors once, appends the sample to the session file, and
    /// checks whether the watched game is still running.
    pub fn step(&mut self) -> Result<Step> {
        let sample = self.sensors.read_sample();
        self.writer.append(&sample)?;
        self.count += 1;

        let game_exited = match &self.game {
            Some((pid, name)) => {
                (!still_running(&mut self.process_watch, *pid)).then(|| name.clone())
            }
            None => None,
        };
        Ok(Step {
            sample,
            game_exited,
        })
    }
}

/// One pass over the process list: the first process whose name matches one
/// of `games`, case-insensitively.
/// Whether one process is still alive, asking Windows about it alone.
pub fn still_running(sys: &mut System, pid: Pid) -> bool {
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        sysinfo::ProcessRefreshKind::nothing(),
    );
    sys.process(pid).is_some()
}

pub fn scan_for_game(sys: &mut System, games: &[String]) -> Option<(Pid, String)> {
    // Names only: CPU and memory for every process cost a few % of a core.
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing(),
    );
    sys.processes().values().find_map(|process| {
        let name = process.name().to_string_lossy();
        games
            .iter()
            .any(|g| g.eq_ignore_ascii_case(&name))
            .then(|| (process.pid(), name.into_owned()))
    })
}

/// Polls the process list every two seconds until a matching process
/// appears, or the stop flag is set (returns None).
pub fn wait_for_game(games: &[String], stop: &AtomicBool) -> Option<(Pid, String)> {
    let mut sys = System::new();
    while !stop.load(Ordering::SeqCst) {
        if let Some(found) = scan_for_game(&mut sys, games) {
            return Some(found);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_that_exits_is_noticed() {
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "ping -n 3 127.0.0.1 >nul"])
            .spawn()
            .unwrap();
        let pid = Pid::from_u32(child.id());
        let mut sys = System::new();
        assert!(still_running(&mut sys, pid));
        child.wait().unwrap();
        assert!(!still_running(&mut sys, pid));
    }

    /// Smoke test: start, one sample, read the file back. Runs on any
    /// Windows machine or CI runner — no GPU needed (the GPU path degrades
    /// to None) and the LHM URL points at a closed port.
    #[test]
    fn records_meta_and_one_sample() {
        let dir = std::env::temp_dir().join(format!("heatlog-rec-test-{}", std::process::id()));
        // Pinned to LibreHardwareMonitor at a closed port: the test
        // must not go near a kernel driver or the network.
        let cfg = Config {
            lhm_url: "http://127.0.0.1:9/none".to_string(),
            temp_source: "librehardwaremonitor".to_string(),
            ..Config::default()
        };
        let mut rec = Recorder::start(&cfg, &dir, 1, None).unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        let step = rec.step().unwrap();
        assert!(step.game_exited.is_none());
        assert_eq!(rec.count(), 1);

        let session = crate::session::read(rec.path()).unwrap();
        assert_eq!(session.meta.interval_secs, 1);
        assert_eq!(session.samples.len(), 1);
        assert!(!session.samples[0].cpu.per_core_mhz.is_empty());
        // Process recording was on, and the first sample always carries
        // a list: the slower cadence only skips later ones.
        assert!(!session.samples[0].top_procs.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
