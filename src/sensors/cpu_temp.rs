use std::fs;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sysinfo::{ProcessesToUpdate, System};

use super::hwinfo::HwInfoShm;
use super::pawnio::{self, OpenError};
use crate::capabilities::Capabilities;
use crate::config::Config;

/// One fan, as the monitoring app names it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fan {
    pub name: String,
    pub rpm: u32,
}

/// What a monitoring app can tell us that Windows will not: the CPU
/// package temperature, and how hard the fans are working.
#[derive(Debug, Default)]
pub struct Reading {
    pub cpu_temp_c: Option<f32>,
    /// Per-core temperatures, hottest last, when the source reads the
    /// cores one by one (PawnIO does; the monitoring apps hand over one
    /// package figure). Not recorded into sessions - they are a live
    /// detail, and a session file should not grow by a column per core.
    pub cores: Vec<f32>,
    pub fans: Vec<Fan>,
}

impl Reading {
    pub fn fastest_fan(&self) -> Option<u32> {
        self.fans.iter().map(|fan| fan.rpm).max()
    }
}

/// Windows gives no unprivileged API for CPU temperature or fan speed, so
/// heatlog borrows them from a monitoring app that already has a signed
/// driver. Sources are probed in order and the whole feature degrades to
/// "unavailable" rather than failing.
pub trait CpuTempSource {
    fn label(&self) -> &'static str;
    fn read(&mut self) -> Result<Reading>;
    /// Where the CPU starts slowing itself down, when the source can read
    /// it off the CPU rather than guess.
    fn throttle(&self) -> Option<Throttle> {
        None
    }
}

/// Where a CPU starts slowing itself down, as its own registers put it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Throttle {
    /// TjMax, less any lower limit set on this PC (the TCC offset).
    pub celsius: u32,
    /// The CPU's own maximum.
    pub tjmax: u32,
}

impl Throttle {
    /// True when a lower limit was set in the CPU itself, so `celsius` is
    /// where it will act. At plain TjMax the laptop's firmware may still
    /// slow it down sooner, through a limit no register shows.
    pub fn set_on_this_pc(&self) -> bool {
        self.celsius < self.tjmax
    }
}

/// Returns the first source that produces a plausible reading right now.
///
/// PawnIO leads: it reads the CPU's own temperature register instead of
/// borrowing another app's reading, so nothing else has to be running.
/// It is only ever used when heatlog happens to be running as
/// administrator and the driver-safety check has cleared the installed
/// driver; otherwise this falls through to LibreHardwareMonitor and then
/// HWiNFO, exactly as before. A source named in the config is the only
/// one tried.
pub fn detect(cfg: &Config, caps: &Capabilities) -> Option<Box<dyn CpuTempSource>> {
    let wanted = |name: &str| wanted(cfg, name);

    if wanted("pawnio") && caps.pawnio_usable() {
        if let Ok(source) = pawnio::detect() {
            return Some(Box::new(source));
        }
    }
    if wanted("librehardwaremonitor") {
        let mut lhm = LhmWebServer {
            url: cfg.lhm_url.clone(),
        };
        if lhm.read().is_ok_and(|reading| reading.cpu_temp_c.is_some()) {
            return Some(Box::new(lhm));
        }
    }
    if wanted("hwinfo") && HwInfoShm::available() {
        return Some(Box::new(HwInfoShm));
    }
    None
}

/// Whether the config lets heatlog try this source (lower-case name).
fn wanted(cfg: &Config, name: &str) -> bool {
    let pinned = cfg.temp_source.trim().to_ascii_lowercase();
    pinned == "auto" || pinned.is_empty() || pinned == name
}

/// How long a source that is there but not answering yet counts as
/// starting. After sign-in PawnIO's driver, LibreHardwareMonitor's web
/// server and HWiNFO's shared memory can each take a while; past this,
/// the real problem is shown.
pub const START_PATIENCE: Duration = Duration::from_secs(45);

/// The sources that can be slow to start, in the order they are preferred.
const STARTING_ORDER: [&str; 3] = ["PawnIO", "LibreHardwareMonitor", "HWiNFO"];

/// Remembers since when each source has been there but silent.
#[derive(Debug, Default)]
pub struct Waiting {
    since: [Option<Instant>; 3],
    told: Option<&'static str>,
}

impl Waiting {
    /// Takes which sources are there but silent right now, in
    /// `STARTING_ORDER`, and returns the first one still within its
    /// patience. A source that answers, or goes away, starts over.
    pub fn update(&mut self, silent: [bool; 3], now: Instant) -> Option<&'static str> {
        for (since, silent) in self.since.iter_mut().zip(silent) {
            if !silent {
                *since = None;
            } else if since.is_none() {
                *since = Some(now);
            }
        }
        self.told = self.pending(now);
        self.told
    }

    /// What the last `update` said, so the caller keeps looking until the
    /// window has heard that the wait is over.
    pub fn told(&self) -> Option<&'static str> {
        self.told
    }

    /// The first source still starting, without looking again.
    pub fn pending(&self, now: Instant) -> Option<&'static str> {
        STARTING_ORDER
            .into_iter()
            .zip(self.since)
            .find(|(_, since)| since.is_some_and(|t| now.duration_since(t) < START_PATIENCE))
            .map(|(name, _)| name)
    }
}

/// Returns a source for fan speeds alone, for when the temperature source
/// reports no fans. Laptops are the common case: LibreHardwareMonitor
/// reads fans off a Super I/O chip that laptops do not have, while HWiNFO
/// asks the embedded controller the way the laptop maker's own app does.
/// `temp_label` is skipped, having already been asked.
pub fn detect_fans(lhm_url: &str, temp_label: Option<&str>) -> Option<Box<dyn CpuTempSource>> {
    if temp_label != Some("HWiNFO") && HwInfoShm.read_all().is_ok_and(|r| !r.fans.is_empty()) {
        return Some(Box::new(HwInfoShm));
    }
    if temp_label != Some("LibreHardwareMonitor") {
        let mut lhm = LhmWebServer {
            url: lhm_url.to_string(),
        };
        if lhm.read().is_ok_and(|r| !r.fans.is_empty()) {
            return Some(Box::new(lhm));
        }
    }
    None
}

/// What the setup page needs to tell the user where they stand.
pub struct Availability {
    pub source: Option<&'static str>,
    pub hwinfo_running: bool,
    pub hwinfo_sharing: bool,
    pub lhm_running: bool,
    pub lhm_web: bool,
    /// Where LibreHardwareMonitor is installed, if heatlog can find it.
    /// Its winget package is portable, so there is no Start menu entry to
    /// point the user at.
    pub lhm_path: Option<PathBuf>,
    /// Where HWiNFO is installed, so a fresh install is noticed without a
    /// restart.
    pub hwinfo_path: Option<PathBuf>,
    /// The installed PawnIO driver's version, when it is installed.
    pub pawnio_version: Option<String>,
    pub pawnio: PawnIo,
    /// A newer PawnIO than the installed one, when the check found one.
    pub pawnio_update: Option<String>,
    /// A source that is there but not answering yet, e.g. "PawnIO", while
    /// it is within `START_PATIENCE`. Its own state below is what it will
    /// be called if it never answers.
    pub starting: Option<&'static str>,
}

/// What the setup page needs to say about PawnIO, in the order the user
/// can do something about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PawnIo {
    NotInstalled,
    /// Installed, but heatlog is not elevated, so the driver's
    /// administrators-only device refuses it.
    NeedsAdmin,
    /// Reachable, but heatlog will not use it, and why.
    Blocked(String),
    /// Cleared for use.
    Ready,
}

/// Where PawnIO stands right now: whether it is installed, whether this
/// heatlog can open it, and whether the safety check cleared it.
pub fn pawnio_state(caps: &Capabilities) -> PawnIo {
    if pawnio::installed_version().is_none() {
        return PawnIo::NotInstalled;
    }
    if let Err(e) = pawnio::probe() {
        return match e {
            OpenError::NotInstalled => PawnIo::NotInstalled,
            OpenError::NeedsAdmin => PawnIo::NeedsAdmin,
            other => PawnIo::Blocked(other.to_string()),
        };
    }
    let status = &caps.pawnio;
    match &status.reason {
        Some(reason) if !status.usable => PawnIo::Blocked(reason.clone()),
        _ if !status.usable => PawnIo::Blocked(
            "heatlog has not finished checking whether this driver is safe.".to_string(),
        ),
        _ => PawnIo::Ready,
    }
}

pub fn availability(cfg: &Config, caps: &Capabilities, waiting: &mut Waiting) -> Availability {
    let lhm_url = &cfg.lhm_url;
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let running = |needle: &str| {
        sys.processes().values().any(|process| {
            process
                .name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains(needle)
        })
    };
    let hwinfo_sharing = HwInfoShm::available();
    let lhm_web = LhmWebServer {
        url: lhm_url.to_string(),
    }
    .read()
    .is_ok_and(|reading| reading.cpu_temp_c.is_some());
    let hwinfo_running = running("hwinfo");
    let lhm_running = running("librehardwaremonitor");
    let pawnio = pawnio_state(caps);
    // Installed and elevated, but the driver's device is not there yet:
    // what PawnIO looks like while Windows is still loading it.
    let pawnio_silent = caps.elevated
        && matches!(&pawnio, PawnIo::Blocked(why) if *why == OpenError::DriverRefused.to_string());
    let starting = waiting.update(
        [
            wanted(cfg, "pawnio") && pawnio_silent,
            wanted(cfg, "librehardwaremonitor") && lhm_running && !lhm_web,
            wanted(cfg, "hwinfo") && hwinfo_running && !hwinfo_sharing,
        ],
        Instant::now(),
    );
    Availability {
        source: if lhm_web {
            Some("LibreHardwareMonitor")
        } else if hwinfo_sharing {
            Some("HWiNFO")
        } else {
            None
        },
        hwinfo_running,
        hwinfo_sharing,
        lhm_running,
        lhm_web,
        lhm_path: find_lhm(&sys),
        hwinfo_path: find_hwinfo(&sys),
        pawnio_version: pawnio::installed_version(),
        pawnio,
        pawnio_update: caps.pawnio.update_to.clone(),
        starting,
    }
}

/// Looks for HWiNFO the same way: a running copy knows its own path, and
/// its installer puts it in Program Files under a name that depends on the
/// bitness.
fn find_hwinfo(sys: &System) -> Option<PathBuf> {
    if let Some(running) = running_exe(sys, "hwinfo") {
        return Some(running);
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        let Some(dir) = std::env::var_os(var) else {
            continue;
        };
        for folder in ["HWiNFO64", "HWiNFO32", "HWiNFO"] {
            for exe in ["HWiNFO64.exe", "HWiNFO32.exe"] {
                let path = PathBuf::from(&dir).join(folder).join(exe);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    None
}

/// The path of a running process whose name starts with `prefix`.
fn running_exe(sys: &System, prefix: &str) -> Option<PathBuf> {
    sys.processes()
        .values()
        .find(|process| {
            process
                .name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(prefix)
        })
        .and_then(|process| process.exe().map(Path::to_path_buf))
}

/// Looks for LibreHardwareMonitor: first by asking a running copy where it
/// came from, then in the places its installers put it (the winget package
/// is portable and lands in a versioned folder).
fn find_lhm(sys: &System) -> Option<PathBuf> {
    if let Some(running) = running_exe(sys, "librehardwaremonitor") {
        return Some(running);
    }

    let mut roots = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(
            PathBuf::from(&local)
                .join("Programs")
                .join("LibreHardwareMonitor"),
        );
        let packages = PathBuf::from(&local)
            .join("Microsoft")
            .join("WinGet")
            .join("Packages");
        if let Ok(entries) = fs::read_dir(packages) {
            roots.extend(entries.flatten().map(|e| e.path()).filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().contains("LibreHardwareMonitor"))
            }));
        }
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(dir) = std::env::var_os(var) {
            roots.push(PathBuf::from(dir).join("LibreHardwareMonitor"));
        }
    }
    roots.iter().find_map(|root| find_exe(root, 2))
}

fn find_exe(dir: &Path, depth: usize) -> Option<PathBuf> {
    let direct = dir.join("LibreHardwareMonitor.exe");
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .find_map(|path| find_exe(&path, depth - 1))
}

struct LhmWebServer {
    url: String,
}

impl CpuTempSource for LhmWebServer {
    fn label(&self) -> &'static str {
        "LibreHardwareMonitor"
    }

    fn read(&mut self) -> Result<Reading> {
        let body = http_get(&self.url)?;
        let tree: Value = serde_json::from_str(&body).context("parsing LHM JSON")?;
        Ok(parse_lhm(&tree))
    }
}

/// Pulls the CPU temperature and every fan out of LHM's sensor tree.
pub fn parse_lhm(root: &Value) -> Reading {
    let mut best: Option<(bool, f32)> = None;
    let mut fans = Vec::new();
    walk(root, &mut Vec::new(), &mut best, &mut fans);
    Reading {
        cpu_temp_c: best.map(|(_, temp)| temp),
        cores: Vec::new(),
        fans,
    }
}

/// Walks LHM's sensor tree picking the best CPU temperature - a
/// package-level sensor ("CPU Package", AMD "Tctl") if present, otherwise
/// the hottest CPU-related sensor - and collecting the fans on the way.
fn walk(node: &Value, path: &mut Vec<String>, best: &mut Option<(bool, f32)>, fans: &mut Vec<Fan>) {
    let text = node.get("Text").and_then(Value::as_str).unwrap_or("");
    path.push(text.to_string());

    if let Some(celsius) = node
        .get("Value")
        .and_then(Value::as_str)
        .and_then(parse_celsius)
    {
        let cpu_related = path
            .iter()
            .any(|p| p.contains("CPU") || p.contains("Tctl") || p.contains("Tdie"));
        if cpu_related {
            let package = text.contains("Package") || text.contains("Tctl");
            let better = match best {
                None => true,
                Some((best_pkg, best_temp)) => {
                    (package && !*best_pkg) || (package == *best_pkg && celsius > *best_temp)
                }
            };
            if better {
                *best = Some((package, celsius));
            }
        }
    }

    if let Some(rpm) = node
        .get("Value")
        .and_then(Value::as_str)
        .and_then(parse_rpm)
    {
        fans.push(Fan {
            name: if text.is_empty() {
                "Fan".to_string()
            } else {
                text.to_string()
            },
            rpm,
        });
    }

    if let Some(children) = node.get("Children").and_then(Value::as_array) {
        for child in children {
            walk(child, path, best, fans);
        }
    }
    path.pop();
}

/// LHM writes fan speeds like "2400 RPM"; percentages of maximum are a
/// different sensor and are left alone.
fn parse_rpm(value: &str) -> Option<u32> {
    let number = value.strip_suffix("RPM")?.trim().replace(',', ".");
    let rpm = number.parse::<f32>().ok()?;
    (1.0..=20_000.0).contains(&rpm).then_some(rpm as u32)
}

/// LHM formats values like "67.5 °C", with a locale-dependent decimal
/// separator.
fn parse_celsius(value: &str) -> Option<f32> {
    let number = value.strip_suffix("°C")?.trim();
    number.replace(',', ".").parse().ok()
}

/// Minimal HTTP/1.0 GET, enough for LHM's plain-HTTP localhost endpoint.
/// 1.0 is deliberate: the server then sends an unchunked body and closes the
/// connection, so no HTTP client dependency is needed.
fn http_get(url: &str) -> Result<String> {
    let rest = url
        .strip_prefix("http://")
        .context("only http:// URLs are supported")?;
    let (host, path) = match rest.split_once('/') {
        Some((host, path)) => (host, format!("/{path}")),
        None => (rest, "/".to_string()),
    };

    // connect_timeout, because a plain connect to a configured non-local
    // host that is down can block for the ~20s OS SYN timeout per sample.
    let addr = host
        .to_socket_addrs()
        .with_context(|| format!("resolving {host}"))?
        .next()
        .with_context(|| format!("no address for {host}"))?;
    // Windows retries a refused connect for about 2s, even on this
    // machine; a local server that is up accepts in well under a
    // millisecond, so a closed local port is given up on quickly.
    let connect = if addr.ip().is_loopback() {
        Duration::from_millis(250)
    } else {
        Duration::from_secs(2)
    };
    let mut stream = TcpStream::connect_timeout(&addr, connect)
        .with_context(|| format!("connecting to {host}"))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    write!(stream, "GET {path} HTTP/1.0\r\nHost: {host}\r\n\r\n")?;

    let response = read_reply(&mut stream, Duration::from_secs(3))?;
    let (header, body) = response
        .split_once("\r\n\r\n")
        .context("malformed HTTP response")?;
    let status = header.lines().next().unwrap_or("");
    if !status.contains(" 200 ") {
        bail!("unexpected HTTP status: {status}");
    }
    Ok(body.to_string())
}

/// LibreHardwareMonitor's whole reply is a few hundred kilobytes. Whatever
/// answers on that port need not be it, so a reply that runs past this, or
/// trickles in past `within`, is given up on rather than holding up
/// sampling or filling memory.
const MAX_REPLY: usize = 8 << 20;

fn read_reply(stream: &mut impl Read, within: Duration) -> Result<String> {
    let deadline = std::time::Instant::now() + within;
    let mut reply = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        reply.extend_from_slice(&chunk[..read]);
        ensure!(reply.len() <= MAX_REPLY, "the sensor reply is too large");
        ensure!(
            std::time::Instant::now() < deadline,
            "the sensor reply took too long"
        );
    }
    String::from_utf8(reply).context("the sensor reply is not text")
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [bool; 3] = [false; 3];
    const PAWNIO: [bool; 3] = [true, false, false];

    #[test]
    fn a_source_that_is_not_there_is_never_starting() {
        let (mut w, t) = (Waiting::default(), Instant::now());
        assert_eq!(w.update(NONE, t), None);
    }

    #[test]
    fn a_silent_source_is_starting_until_its_patience_runs_out() {
        let (mut w, t) = (Waiting::default(), Instant::now());
        assert_eq!(w.update(PAWNIO, t), Some("PawnIO"));
        // Still silent, but the clock runs from when it was first seen.
        let almost = t + START_PATIENCE - Duration::from_secs(1);
        assert_eq!(w.update(PAWNIO, almost), Some("PawnIO"));
        assert_eq!(w.update(PAWNIO, t + START_PATIENCE), None);
        assert_eq!(w.pending(t + START_PATIENCE * 2), None);
    }

    #[test]
    fn a_source_that_answers_stops_starting_and_starts_over_if_silent_again() {
        let (mut w, t) = (Waiting::default(), Instant::now());
        w.update(PAWNIO, t);
        assert_eq!(w.update(NONE, t + Duration::from_secs(5)), None);
        let later = t + START_PATIENCE * 3;
        assert_eq!(w.update(PAWNIO, later), Some("PawnIO"));
    }

    #[test]
    fn the_preferred_source_is_named_first() {
        let (mut w, t) = (Waiting::default(), Instant::now());
        assert_eq!(
            w.update([false, true, true], t),
            Some("LibreHardwareMonitor")
        );
        // LibreHardwareMonitor ran out of patience first: HWiNFO, seen
        // later, is still starting.
        w.update([false, true, false], t);
        let mid = t + START_PATIENCE;
        assert_eq!(w.update([false, true, true], mid), Some("HWiNFO"));
    }

    /// Something else answering on LibreHardwareMonitor's port.
    struct Endless;
    impl Read for Endless {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            buf.fill(b'x');
            Ok(buf.len())
        }
    }

    struct Trickle;
    impl Read for Trickle {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            std::thread::sleep(Duration::from_millis(20));
            buf[0] = b'x';
            Ok(1)
        }
    }

    #[test]
    fn a_sensor_reply_that_never_ends_is_given_up_on() {
        let reply = b"HTTP/1.0 200 OK\r\n\r\n{}".as_slice();
        assert!(read_reply(&mut { reply }, Duration::from_secs(1)).is_ok());
        assert!(read_reply(&mut Endless, Duration::from_secs(60)).is_err());
        let started = std::time::Instant::now();
        assert!(read_reply(&mut Trickle, Duration::from_millis(200)).is_err());
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
