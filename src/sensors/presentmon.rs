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
/// Programs that present frames but are never the game: Windows' own
/// shell, overlays, launchers, recorders and heatlog itself. Passed to
/// PresentMon and checked again here, case-insensitively.
const NOT_GAMES: &[&str] = &[
    // Windows
    "dwm.exe",
    "explorer.exe",
    "ShellExperienceHost.exe",
    "StartMenuExperienceHost.exe",
    "SearchHost.exe",
    "TextInputHost.exe",
    "ApplicationFrameHost.exe",
    "LockApp.exe",
    "GameBar.exe",
    "GameBarFTServer.exe",
    "msedgewebview2.exe",
    // Overlays and recorders
    "NVIDIA Overlay.exe",
    "NVIDIA Share.exe",
    "nvcontainer.exe",
    "RadeonSoftware.exe",
    "AMDRSServ.exe",
    "gameoverlayui.exe",
    "gameoverlayui64.exe",
    "Discord.exe",
    "RTSS.exe",
    "MSIAfterburner.exe",
    "obs64.exe",
    // Launchers
    "steam.exe",
    "steamwebhelper.exe",
    "EpicGamesLauncher.exe",
    "EpicWebHelper.exe",
    "Battle.net.exe",
    "EADesktop.exe",
    "upc.exe",
    "UplayWebCore.exe",
    "RiotClientServices.exe",
    "RiotClientUx.exe",
    "XboxPcApp.exe",
    // heatlog
    "heatlog-gui.exe",
    "heatlog.exe",
    "heatlog-cli.exe",
];

pub(crate) fn not_a_game(app: &str) -> bool {
    NOT_GAMES.iter().any(|n| n.eq_ignore_ascii_case(app))
}

/// Whose frames count, given each program's (name, process id, frames)
/// this second: a configured game if one presented any, otherwise the
/// program filling the screen in front, and never anything on
/// [`NOT_GAMES`]. None rather than whichever program was busiest: an
/// overlay or a launcher is not the game, however many frames it draws.
fn pick<'a>(
    apps: impl IntoIterator<Item = (&'a str, u32, usize)>,
    games: &[String],
    fullscreen_pid: Option<u32>,
) -> Option<&'a str> {
    let apps: Vec<_> = apps
        .into_iter()
        .filter(|(app, _, _)| !not_a_game(app))
        .collect();
    apps.iter()
        .filter(|(app, _, _)| games.iter().any(|g| g.eq_ignore_ascii_case(app)))
        .max_by_key(|(_, _, frames)| *frames)
        .or_else(|| apps.iter().find(|(_, pid, _)| Some(*pid) == fullscreen_pid))
        .map(|(app, _, _)| *app)
}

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
    /// Frames that took at least 2.5 times, and 8 ms more than, the usual
    /// frame time of the half minute around them: see `stutters_each_second`.
    pub stutters: u64,
    pub frames: u64,
}

fn bucket(ms: f32) -> u16 {
    (ms * 2.0).round().clamp(0.0, f32::from(u16::MAX)) as u16
}

/// Merges per-second histograms into the session's figures. None when no
/// frames were seen at all.
pub fn stats<'a>(hists: impl IntoIterator<Item = &'a [(u16, u32)]>) -> Option<FpsStats> {
    let hists: Vec<&[(u16, u32)]> = hists.into_iter().collect();
    let mut merged: BTreeMap<u16, u64> = BTreeMap::new();
    for hist in &hists {
        for &(b, n) in *hist {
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
    let p99 = percentile(0.99).max(0.5);
    let stutters = stutters_each_second(&hists).iter().sum();
    Some(FpsStats {
        avg_fps: frames as f64 / total_ms * 1000.0,
        low1_fps: 1000.0 / p99,
        stutters,
        frames,
    })
}

/// Seconds either side whose frames set "the usual" frame time.
const AROUND_SECS: usize = 15;

/// Stutters in each second: frames at least 2.5 times as long as the
/// median frame time of the ~30 seconds around them, and at least 8 ms
/// longer. The median is by time on screen, not frame count, so a stretch
/// at 140 fps does not outvote a stretch at 30 fps beside it. The local
/// median follows a game that changes scene or frame cap; the 8 ms keeps
/// tiny frame times (2 ms becoming 5 ms) from counting.
pub fn stutters_each_second(hists: &[&[(u16, u32)]]) -> Vec<u64> {
    // Half-milliseconds on screen per bucket, over the window.
    let mut window: BTreeMap<u16, u64> = BTreeMap::new();
    let mut in_window = 0u64;
    let mut change = |window: &mut BTreeMap<u16, u64>, hist: &[(u16, u32)], add: bool| {
        for &(b, n) in hist {
            let time = u64::from(b) * u64::from(n);
            let slot = window.entry(b).or_default();
            if add {
                *slot += time;
                in_window += time;
            } else {
                *slot -= time;
                in_window -= time;
            }
        }
        in_window
    };
    let mut total = 0;
    let mut added = 0;
    let mut out = Vec::with_capacity(hists.len());
    for i in 0..hists.len() {
        while added < hists.len() && added <= i + AROUND_SECS {
            total = change(&mut window, hists[added], true);
            added += 1;
        }
        if let Some(gone) = i.checked_sub(AROUND_SECS + 1) {
            total = change(&mut window, hists[gone], false);
        }
        let mut seen = 0;
        let median_ms = window
            .iter()
            .find(|(_, time)| {
                seen += **time;
                seen * 2 > total
            })
            .map_or(0.0, |(b, _)| f64::from(*b) / 2.0);
        out.push(
            hists[i]
                .iter()
                .filter(|(b, _)| {
                    let ms = f64::from(*b) / 2.0;
                    ms >= 2.5 * median_ms && ms >= median_ms + 8.0
                })
                .map(|(_, n)| u64::from(*n))
                .sum(),
        );
    }
    out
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
    if !matches_pin(&bytes) {
        bail!("the PresentMon download did not match its pinned checksum");
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    std::fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))
}

/// The downloaded PresentMon, held open so that nothing can change or
/// replace it until the handle is dropped, and checked against the pinned
/// checksum again. It sits in a folder any program the user runs can write
/// to, and heatlog starts it as administrator: checking only at download
/// would let a swapped file run elevated.
fn verified() -> Result<(PathBuf, std::fs::File)> {
    let path = exe_path()?;
    let (file, bytes) = hold(&path)?;
    // Refused, never deleted: an elevated heatlog deleting a path in a
    // folder others can redirect would delete whatever it points at.
    if !matches_pin(&bytes) {
        bail!("PresentMon had changed since it was downloaded, so it was not run");
    }
    Ok((path, file))
}

/// Opens a file so others may read it (Windows must, to start it) but
/// never write, rename or delete it, and reads it whole.
fn hold(path: &std::path::Path) -> Result<(std::fs::File, Vec<u8>)> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .with_context(|| format!("reading {}", path.display()))?;
    Ok((file, bytes))
}

fn matches_pin(bytes: &[u8]) -> bool {
    format!("{:x}", Sha256::digest(bytes)) == SHA256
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
    pid: u32,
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
        let (exe, _held) = verified()?;
        let mut command = Command::new(exe);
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

    /// The game's frames since the last call: one of `games`, or the
    /// fullscreen program in front (see [`pick`]). None when no game
    /// presented any.
    pub fn take(&mut self, games: &[String]) -> Option<FpsSample> {
        let mut by_app: BTreeMap<String, (u32, Vec<f32>)> = BTreeMap::new();
        while let Ok(frame) = self.frames.try_recv() {
            let entry = by_app.entry(frame.app).or_default();
            entry.0 = frame.pid;
            entry.1.push(frame.ms);
        }
        let chosen = pick(
            by_app
                .iter()
                .map(|(app, (pid, times))| (app.as_str(), *pid, times.len())),
            games,
            super::focus::foreground().and_then(|(pid, full)| full.then_some(pid)),
        )?
        .to_string();
        let (_, times) = by_app.remove(&chosen)?;
        sample(chosen, &times)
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
    if !is_downloaded() || !crate::elevate::is_elevated() {
        return;
    }
    let Ok((exe, _held)) = verified() else {
        return;
    };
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
    pid: usize,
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
            pid: at("processid")?,
            ms: at("msbetweenpresents").or_else(|| at("frametime"))?,
        })
    }

    fn parse(&self, line: &str) -> Option<Frame> {
        let cells: Vec<&str> = line.split(',').collect();
        let ms: f32 = cells.get(self.ms)?.trim().parse().ok()?;
        let app = cells.get(self.app)?.trim();
        let pid: u32 = cells.get(self.pid)?.trim().parse().ok()?;
        // The first frame of a program has no previous one to measure from.
        (ms > 0.0 && ms.is_finite() && !app.is_empty() && app != "<unknown>").then(|| Frame {
            app: app.to_string(),
            pid,
            ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checked_presentmon_cannot_be_swapped_before_it_starts() {
        let dir = std::env::temp_dir().join(format!("heatlog-hold-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("PresentMon.exe");
        std::fs::write(&exe, b"genuine").unwrap();
        let (held, bytes) = hold(&exe).unwrap();
        assert_eq!(bytes, b"genuine");
        assert!(!matches_pin(&bytes));
        assert!(std::fs::write(&exe, b"evil").is_err());
        assert!(std::fs::rename(&exe, dir.join("moved.exe")).is_err());
        assert!(std::fs::remove_file(&exe).is_err());
        // Windows itself can still read it to start it.
        assert_eq!(std::fs::read(&exe).unwrap(), b"genuine");
        drop(held);
        let tool = dir.join("tool.exe");
        std::fs::copy(crate::shell::system32("whoami.exe"), &tool).unwrap();
        let (_held, _) = hold(&tool).unwrap();
        let ran = Command::new(&tool).stdout(Stdio::null()).status().unwrap();
        assert!(ran.success());
        drop(_held);
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
        let utf16: Vec<u8> = "\u{feff}Application,ProcessID,msBetweenPresents\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(Columns::find(&clean(&utf16)).is_some());
        let bom = b"\xEF\xBB\xBFApplication,ProcessID,msBetweenPresents\n";
        assert!(Columns::find(&clean(bom)).is_some());
    }

    #[test]
    fn only_the_game_counts_never_an_overlay_or_launcher() {
        let games = vec!["RainbowSix.exe".to_string()];
        // The overlay draws more frames than the game, and is not it.
        let busy = [
            ("NVIDIA Overlay.exe", 10, 240),
            ("RainbowSix.exe", 20, 144),
            ("dwm.exe", 30, 300),
        ];
        assert_eq!(pick(busy, &games, None), Some("RainbowSix.exe"));
        // Configured names match whatever case PresentMon reports.
        assert_eq!(
            pick([("rainbowsix.exe", 20, 144)], &games, None),
            Some("rainbowsix.exe")
        );
        // No configured game: the fullscreen program in front counts...
        let other = [("Discord.exe", 40, 60), ("Hades.exe", 50, 120)];
        assert_eq!(pick(other, &[], Some(50)), Some("Hades.exe"));
        // ...unless it is on the exclude list, whatever the case.
        assert_eq!(pick([("Explorer.EXE", 60, 60)], &[], Some(60)), None);
        // And nothing at all when no game is presenting: never the busiest.
        assert_eq!(pick(other, &[], None), None);
        assert_eq!(pick(other, &[], Some(99)), None);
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

    #[test]
    fn a_stutter_is_slow_against_the_half_minute_around_it() {
        // A minute capped at 30 fps (33 ms), then a minute at 7 ms.
        let capped = [(66u16, 30u32)];
        let fast = [(14u16, 140u32)];
        let mut secs: Vec<Vec<(u16, u32)>> = (0..60).map(|_| capped.to_vec()).collect();
        secs.extend((0..60).map(|_| fast.to_vec()));
        // 45 ms among 33 ms frames is not a stutter; 40 ms among 7 ms is.
        secs[30].push((90, 1));
        secs[100].push((80, 1));
        let hists: Vec<&[(u16, u32)]> = secs.iter().map(Vec::as_slice).collect();
        let each = stutters_each_second(&hists);
        assert_eq!(each[30], 0);
        assert_eq!(each[100], 1);
        assert_eq!(each.iter().sum::<u64>(), 1);
        assert_eq!(stats(hists.iter().copied()).unwrap().stutters, 1);
    }

    #[test]
    fn a_stutter_is_also_at_least_8_ms_longer() {
        // At 2 ms a frame, 5.5 ms is 2.75 times as long but only 3.5 ms
        // more: nobody feels that. 10.5 ms is 8.5 ms more and counts.
        let mut secs: Vec<Vec<(u16, u32)>> = (0..40).map(|_| vec![(4u16, 500u32)]).collect();
        secs[10].push((11, 3));
        secs[20].push((21, 2));
        let hists: Vec<&[(u16, u32)]> = secs.iter().map(Vec::as_slice).collect();
        let each = stutters_each_second(&hists);
        assert_eq!((each[10], each[20]), (0, 2));
    }
}
