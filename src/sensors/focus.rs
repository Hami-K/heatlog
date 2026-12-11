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

/// Background parts of Windows that own visible windows but are never
/// what the user is playing.
const SHELL: &[&str] = &[
    "explorer.exe",
    "ApplicationFrameHost.exe",
    "TextInputHost.exe",
    "SystemSettings.exe",
    "ShellExperienceHost.exe",
    "StartMenuExperienceHost.exe",
    "SearchHost.exe",
    "LockApp.exe",
    "Widgets.exe",
    "PhoneExperienceHost.exe",
];

/// The programs with a visible, titled, top-level window right now, by
/// name with one of their windows, for "Pick from running". Names come
/// from the process list; no process is opened.
pub fn running_windows() -> Vec<(String, isize)> {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId,
        IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_TOOLWINDOW,
    };

    unsafe extern "system" fn each(window: HWND, pids: LPARAM) -> BOOL {
        // SAFETY: `pids` is the Vec passed below, alive for the whole
        // EnumWindows call; the rest are read-only window queries.
        unsafe {
            let pids = &mut *(pids.0 as *mut Vec<(u32, isize)>);
            let tool = GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            let owned = GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            if IsWindowVisible(window).as_bool()
                && GetWindowTextLengthW(window) > 0
                && !tool
                && !owned
            {
                let mut pid = 0;
                GetWindowThreadProcessId(window, Some(&mut pid));
                if pid != 0 && !pids.iter().any(|(p, _)| *p == pid) {
                    pids.push((pid, window.0 as isize));
                }
            }
        }
        true.into()
    }

    let mut found: Vec<(u32, isize)> = Vec::new();
    // SAFETY: the callback only touches `found` while EnumWindows runs.
    let _ = unsafe {
        EnumWindows(
            Some(each),
            LPARAM(&mut found as *mut Vec<(u32, isize)> as isize),
        )
    };
    let pids: Vec<Pid> = found.iter().map(|(p, _)| Pid::from_u32(*p)).collect();
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        sysinfo::ProcessRefreshKind::nothing(),
    );
    let mut names: Vec<(String, isize)> = found
        .iter()
        .filter_map(|(pid, window)| {
            let name = sys
                .process(Pid::from_u32(*pid))?
                .name()
                .to_string_lossy()
                .into_owned();
            Some((name, *window))
        })
        .filter(|(n, _)| {
            !super::presentmon::not_a_game(n) && !SHELL.iter().any(|s| s.eq_ignore_ascii_case(n))
        })
        .collect();
    names.sort_by_key(|(n, _)| n.to_lowercase());
    names.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
    names
}

#[cfg(test)]
mod tests {
    /// `cargo test -- --ignored --nocapture lists_running_windows`
    #[test]
    #[ignore]
    fn lists_running_windows() {
        println!("{:?}", super::running_windows());
    }
}
