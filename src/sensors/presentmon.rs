//! Frames per second, from Intel's PresentMon.
//!
//! PresentMon watches the frames programs present through Event Tracing
//! for Windows (ETW): it reads events Windows already emits and never
//! touches the game's process, so there is nothing for an anti-cheat to
//! object to. Starting an ETW trace needs administrator rights, so this
//! only runs when heatlog itself is elevated - the same rule as PawnIO -
//! and heatlog never asks for elevation on its own.
//!
//! heatlog does not ship PresentMon. It downloads Intel's own release
//! (MIT-licensed) into its data folder once, and refuses any file that
//! does not match the checksum pinned below.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read as _};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

const VERSION: &str = "2.6.0";
const URL: &str =
    "https://github.com/GameTechDev/PresentMon/releases/download/v2.6.0/PresentMon-2.6.0-x64.exe";
const SHA256: &str = "b2a706bc6ad475749e3b7e3409263aa1e6906d45bdcf993f6dbc0f660188f1af";
/// Programs that present frames but are never the game: the desktop
/// compositor, and heatlog's own window.
const NOT_GAMES: [&str; 2] = ["dwm.exe", "heatlog-gui.exe"];

/// One second of frames from the busiest program.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FpsSample {
    /// The program the frames came from.
    pub app: String,
    pub fps: f32,
    /// Frame times in half-millisecond buckets, as (bucket, frames): a
    /// session's percentiles can then be worked out exactly to 0.5 ms
    /// without storing every frame.
    pub frame_hist: Vec<(u16, u32)>,
}

/// The figures gamers quote, worked out from any number of seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct FpsStats {
    pub avg_fps: f64,
    /// 1000 / the 99th-percentile frame time: how smooth the worst 1% of
    /// frames felt.
    pub low1_fps: f64,
    /// Frames that took at least 2.5 times the usual frame time.
    pub stutters: u64,
    pub frames: u64,
}

fn bucket(ms: f32) -> u16 {
    (ms * 2.0).round().clamp(0.0, f32::from(u16::MAX)) as u16
}

/// Merges per-second histograms into the session's figures. None when no
/// frames were seen at all.
pub fn stats<'a>(hists: impl IntoIterator<Item = &'a [(u16, u32)]>) -> Option<FpsStats> {
    let mut merged: BTreeMap<u16, u64> = BTreeMap::new();
    for hist in hists {
        for &(b, n) in hist {
            *merged.entry(b).or_default() += u64::from(n);
        }
    }
    let frames: u64 = merged.values().sum();
    let total_ms: f64 = merged
        .iter()
        .map(|(b, n)| f64::from(*b) / 2.0 * *n as f64)
        .sum();
    if frames == 0 || total_ms <= 0.0 {
        return None;
    }
    let percentile = |share: f64| -> f64 {
        // The first frame past the share: with 990 smooth frames and 10
        // slow ones, the worst 1% is the slow ones.
        let target = ((frames as f64 * share).floor() as u64 + 1).min(frames);
        let mut seen = 0;
        for (b, n) in &merged {
            seen += n;
            if seen >= target {
                return f64::from(*b) / 2.0;
            }
        }
        0.0
    };
    let median = percentile(0.5);
    let p99 = percentile(0.99).max(0.5);
    let stutters = merged
        .iter()
        .filter(|(b, _)| f64::from(**b) / 2.0 >= 2.5 * median)
        .map(|(_, n)| n)
        .sum();
    Some(FpsStats {
        avg_fps: frames as f64 / total_ms * 1000.0,
        low1_fps: 1000.0 / p99,
        stutters,
        frames,
    })
}

/// Where the downloaded PresentMon lives.
fn exe_path() -> Result<PathBuf> {
    Ok(crate::config::data_dir()?
        .join("presentmon")
        .join(format!("PresentMon-{VERSION}-x64.exe")))
}

pub fn is_downloaded() -> bool {
    exe_path().is_ok_and(|p| p.is_file())
}

/// Downloads PresentMon once. Called off the sampling path: an
/// unreachable GitHub must never hold up a reading. A file that does not
/// match the pinned checksum is never written, let alone run.
pub fn ensure() -> Result<()> {
    let path = exe_path()?;
    if path.is_file() {
        return Ok(());
    }
    let mut bytes = Vec::new();
    ureq::get(URL)
        .set("User-Agent", "heatlog")
        .timeout(std::time::Duration::from_secs(120))
        .call()
        .context("downloading PresentMon")?
        .into_reader()
        .read_to_end(&mut bytes)
        .context("reading PresentMon")?;
    if format!("{:x}", Sha256::digest(&bytes)) != SHA256 {
        bail!("the PresentMon download did not match its pinned checksum");
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    std::fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))
}

/// Why frames per second are, or are not, being read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpsState {
    Running,
    /// Switched off in Settings.
    Off,
    /// heatlog is not elevated, which an ETW trace needs.
    NeedsAdmin,
    /// PresentMon has not been downloaded yet.
    NotDownloaded,
    /// It was running, or should be, and is not.
    Stopped,
}

struct Frame {
    app: String,
    ms: f32,
}

/// A running PresentMon and the frames it has reported since the last
/// sample.
pub struct FpsWatch {
    child: Child,
    frames: Receiver<Frame>,
    /// Closing this kills PresentMon, so it cannot outlive heatlog - not
    /// even if heatlog is killed, because Windows closes the handle then.
    job: HANDLE,
}

impl FpsWatch {
    pub fn start() -> Result<Self> {
        let mut command = Command::new(exe_path()?);
        command
            .args([
                "--v1_metrics",
                "--output_stdout",
                "--no_console_stats",
                "--session_name",
                SESSION,
                // A session left by a heatlog that was killed outright.
                "--stop_existing_session",
                "--no_track_input",
                "--no_track_gpu",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        for name in NOT_GAMES {
            command.args(["--exclude", name]);
        }
        let mut child = command.spawn().context("starting PresentMon")?;
        let job = kill_with_heatlog(&child);
        let stdout = child.stdout.take().context("PresentMon has no output")?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut lines = std::iter::from_fn(move || {
                let mut raw = Vec::new();
                (reader.read_until(b'\n', &mut raw).ok()? > 0).then(|| clean(&raw))
            });
            let Some(columns) = lines.next().and_then(|header| Columns::find(&header)) else {
                return;
            };
            for line in lines {
                if let Some(frame) = columns.parse(&line) {
                    if tx.send(frame).is_err() {
                        return;
                    }
                }
            }
        });
        Ok(Self {
            child,
            frames: rx,
            job,
        })
    }

    /// False once PresentMon has exited, for whatever reason.
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// The frames since the last call, from whichever program presented
    /// the most of them: during a game, the game.
    pub fn take(&mut self) -> Option<FpsSample> {
        let mut by_app: BTreeMap<String, Vec<f32>> = BTreeMap::new();
        while let Ok(frame) = self.frames.try_recv() {
            by_app.entry(frame.app).or_default().push(frame.ms);
        }
        let (app, times) = by_app.into_iter().max_by_key(|(_, t)| t.len())?;
        sample(app, &times)
    }
}

/// The ETW session's name. A trace session belongs to Windows, not to the
/// process that started it, so it is named to be found and ended again.
const SESSION: &str = "heatlog";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Ends heatlog's trace session. Killing PresentMon leaves the session
/// running, and a leftover PresentMon session stops every new one from
/// starting - heatlog's next run, and other FPS tools - until it is ended.
pub fn end_session() {
    let Ok(exe) = exe_path() else {
        return;
    };
    if !exe.is_file() || !crate::elevate::is_elevated() {
        return;
    }
    let _ = Command::new(exe)
        .args(["--terminate_existing_session", "--session_name", SESSION])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

impl Drop for FpsWatch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        end_session();
        if !self.job.is_invalid() {
            // SAFETY: our own handle from CreateJobObjectW, closed once.
            unsafe {
                let _ = CloseHandle(self.job);
            }
        }
    }
}

/// Puts the child in a job that dies with heatlog. A failure only costs
/// that guarantee; `Drop` still kills the child on a normal exit.
fn kill_with_heatlog(child: &Child) -> HANDLE {
    // SAFETY: plain Win32 calls on a job we create and the child handle
    // std owns; the struct is fully initialised before it is passed.
    unsafe {
        let Ok(job) = CreateJobObjectW(None, None) else {
            return HANDLE::default();
        };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if set.is_err() || AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())).is_err() {
            let _ = CloseHandle(job);
            return HANDLE::default();
        }
        job
    }
}

fn sample(app: String, times: &[f32]) -> Option<FpsSample> {
    let total: f32 = times.iter().sum();
    if times.is_empty() || total <= 0.0 {
        return None;
    }
    let mut hist: BTreeMap<u16, u32> = BTreeMap::new();
    for &ms in times {
        *hist.entry(bucket(ms)).or_default() += 1;
    }
    Some(FpsSample {
        app,
        fps: times.len() as f32 / total * 1000.0,
        frame_hist: hist.into_iter().collect(),
    })
}

/// One line of PresentMon's output as text. Its console output is UTF-16
/// and a header can start with a byte-order mark; either would otherwise
/// make every column name miss, silently.
fn clean(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw)
        .chars()
        .filter(|c| !matches!(c, '\0' | '\u{feff}' | '\u{fffd}'))
        .collect()
}

/// Where the needed fields sit in PresentMon's CSV. Found by name, so a
/// reordering between versions does not silently misread a column.
struct Columns {
    app: usize,
    ms: usize,
}

impl Columns {
    fn find(header: &str) -> Option<Self> {
        let names: Vec<String> = header
            .split(',')
            .map(|c| c.trim().to_ascii_lowercase())
            .collect();
        let at = |want: &str| names.iter().position(|n| n == want);
        Some(Self {
            app: at("application")?,
            ms: at("msbetweenpresents").or_else(|| at("frametime"))?,
        })
    }

    fn parse(&self, line: &str) -> Option<Frame> {
        let cells: Vec<&str> = line.split(',').collect();
        let ms: f32 = cells.get(self.ms)?.trim().parse().ok()?;
        let app = cells.get(self.app)?.trim();
        // The first frame of a program has no previous one to measure from.
        (ms > 0.0 && ms.is_finite() && !app.is_empty() && app != "<unknown>").then(|| Frame {
            app: app.to_string(),
            ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_csv_is_read_by_column_name() {
        let columns = Columns::find(
            "Application,ProcessID,SwapChainAddress,Runtime,SyncInterval,PresentFlags,\
             AllowsTearing,PresentMode,Dropped,TimeInSeconds,msInPresentAPI,msBetweenPresents",
        )
        .unwrap();
        let frame = columns
            .parse("RainbowSix.exe,1234,0x1,DXGI,0,0,1,Hardware: Independent Flip,0,1.5,0.2,6.944")
            .unwrap();
        assert_eq!(frame.app, "RainbowSix.exe");
        assert!((frame.ms - 6.944).abs() < 1e-4);
        // No previous frame yet, and an unreadable process.
        assert!(columns
            .parse("Game.exe,1,0x1,DXGI,0,0,1,x,0,1.5,0.2,0")
            .is_none());
        assert!(columns
            .parse("<unknown>,1,0x1,DXGI,0,0,1,x,0,1.5,0.2,7")
            .is_none());
        assert!(Columns::find("Time,Other").is_none());
    }

    #[test]
    fn a_header_in_utf16_or_with_a_byte_order_mark_still_reads() {
        let utf16: Vec<u8> = "\u{feff}Application,msBetweenPresents\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(Columns::find(&clean(&utf16)).is_some());
        let bom = b"\xEF\xBB\xBFApplication,msBetweenPresents\n";
        assert!(Columns::find(&clean(bom)).is_some());
    }

    #[test]
    fn a_second_of_frames_becomes_fps_and_a_histogram() {
        let s = sample("Game.exe".into(), &[7.0, 7.0, 7.2, 14.0]).unwrap();
        assert!((s.fps - 4.0 / 35.2 * 1000.0).abs() < 0.01);
        assert_eq!(s.frame_hist, vec![(14, 3), (28, 1)]);
        assert!(sample("x".into(), &[]).is_none());
    }

    #[test]
    fn lows_and_stutters_come_from_every_frame_of_the_session() {
        // 990 smooth frames at 7 ms, 10 at 40 ms: the worst 1% is 40 ms.
        let smooth = [(14u16, 990u32)];
        let hitches = [(80u16, 10u32)];
        let s = stats([&smooth[..], &hitches[..]]).unwrap();
        assert_eq!(s.frames, 1000);
        assert!((s.low1_fps - 25.0).abs() < 1e-9);
        assert_eq!(s.stutters, 10);
        let avg = 1000.0 / ((990.0 * 7.0 + 10.0 * 40.0) / 1000.0);
        assert!((s.avg_fps - avg).abs() < 1e-9);
        assert!(stats([&[][..]]).is_none());
    }
}
