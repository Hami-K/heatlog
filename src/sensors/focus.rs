//! Which program is in front: how a report tells time in the game from
//! time spent alt-tabbed out of it.

use serde::{Deserialize, Serialize};
use sysinfo::{Pid, ProcessesToUpdate, System};

/// The program in front, recorded only when it is one of the user's
/// games or fills its whole monitor. Anything else is left unnamed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Front {
    pub app: String,
    /// One of the games in Settings, rather than just fullscreen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub listed: bool,
}

pub struct FrontWatch {
    sys: System,
}

impl Default for FrontWatch {
    fn default() -> Self {
        Self { sys: System::new() }
    }
}

impl FrontWatch {
    pub fn read(&mut self, games: &[String]) -> Option<Front> {
        let (pid, fullscreen) = foreground()?;
        let pid = Pid::from_u32(pid);
        // One process only, by id: this works for games whose process
        // anti-cheat protects from being opened.
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            sysinfo::ProcessRefreshKind::nothing(),
        );
        let app = self.sys.process(pid)?.name().to_string_lossy().into_owned();
        let listed = games.iter().any(|g| g.eq_ignore_ascii_case(&app));
        let fullscreen = fullscreen && !super::presentmon::not_a_game(&app);
        (listed || fullscreen).then_some(Front { app, listed })
    }
}

/// The foreground window's process, and whether that window covers its
/// whole monitor: a game in fullscreen or borderless fullscreen.
pub fn foreground() -> Option<(u32, bool)> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
    };
    // SAFETY: read-only queries about the foreground window, with
    // structs we own and initialise.
    unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let mut rect = RECT::default();
        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let fullscreen = GetWindowRect(window, &mut rect).is_ok()
            && GetMonitorInfoW(
                MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
            .as_bool()
            && {
                let m = monitor.rcMonitor;
                rect.left <= m.left
                    && rect.top <= m.top
                    && rect.right >= m.right
                    && rect.bottom >= m.bottom
            };
        Some((pid, fullscreen))
    }
}
