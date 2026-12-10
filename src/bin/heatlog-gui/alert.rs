//! A Windows notification while recording, when the CPU or GPU runs at
//! its heat limit for a while: once, then quiet for [`COOLDOWN`].

use std::sync::atomic::AtomicIsize;
use std::time::{Duration, Instant};

/// heatlog's window, which notifications come from; 0 until it exists.
pub static WINDOW: AtomicIsize = AtomicIsize::new(0);

use heatlog::session::Sample;

/// How long it must stay hot: a one-second spike is not worth a ping.
pub const HOLD: Duration = Duration::from_secs(10);
/// No second alert within this long of the first.
pub const COOLDOWN: Duration = Duration::from_secs(10 * 60);
/// "Near" the limit: within this many °C of it.
const MARGIN: f32 = 3.0;

/// What is too hot right now, in a sentence, or None.
pub fn hot(sample: &Sample, cpu_limit: Option<u32>, gpu_limit: Option<u32>) -> Option<String> {
    let gpu = sample.gpu.as_ref();
    let gpu_temp = gpu.and_then(|g| g.temp_c);
    let heat_slowdown = gpu
        .and_then(|g| g.throttle.as_ref())
        .is_some_and(|r| r.iter().any(|r| r.contains("thermal")));
    if heat_slowdown {
        return Some(match gpu_temp {
            Some(t) => format!("The GPU is slowing down to cool off, at {t} °C."),
            None => "The GPU is slowing down to cool off.".to_string(),
        });
    }
    if let (Some(t), Some(limit)) = (gpu_temp, gpu_limit) {
        if t as f32 >= limit as f32 - MARGIN {
            return Some(format!(
                "The GPU is at {t} °C, close to the {limit} °C where it slows down."
            ));
        }
    }
    if let (Some(t), Some(limit)) = (sample.cpu_temp_c, cpu_limit) {
        if t >= limit as f32 - MARGIN {
            return Some(format!(
                "The CPU is at {t:.0} °C, close to the {limit} °C where it slows down."
            ));
        }
    }
    None
}

#[derive(Default)]
pub struct Alerter {
    hot_since: Option<Instant>,
    last: Option<Instant>,
}

impl Alerter {
    /// The alert to show now, if any: hot for [`HOLD`], and none in the
    /// last [`COOLDOWN`].
    pub fn check(&mut self, hot: Option<String>, at: Instant) -> Option<String> {
        let Some(text) = hot else {
            self.hot_since = None;
            return None;
        };
        let since = *self.hot_since.get_or_insert(at);
        let quiet = self.last.is_none_or(|last| at - last >= COOLDOWN);
        (at - since >= HOLD && quiet).then(|| {
            self.last = Some(at);
            text
        })
    }
}

/// Shows `text` as a Windows notification from heatlog's window.
/// shortcut: a tray-icon balloon, which Windows 10 and 11 show as a toast;
/// a real toast needs an app identity registered by the installer.
pub fn notify(hwnd: isize, title: &str, text: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_MODIFY,
        NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{LoadIconW, IDI_APPLICATION};

    fn put<const N: usize>(into: &mut [u16; N], text: &str) {
        for (slot, c) in into.iter_mut().zip(text.encode_utf16().take(N - 1)) {
            *slot = c;
        }
    }
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(hwnd as _),
        uID: 1,
        uFlags: NIF_ICON | NIF_TIP | NIF_INFO,
        dwInfoFlags: NIIF_WARNING,
        ..Default::default()
    };
    // SAFETY: plain Win32 calls on a struct that lives through them.
    unsafe {
        let module = GetModuleHandleW(None).ok().map(|m| m.into());
        // The app icon is resource 1 (see build.rs).
        data.hIcon = LoadIconW(module, PCWSTR(1 as _))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default();
        put(&mut data.szTip, "heatlog");
        put(&mut data.szInfoTitle, title);
        put(&mut data.szInfo, text);
        // Modify when the icon is already there from an earlier alert.
        if !Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() {
            let _ = Shell_NotifyIconW(NIM_ADD, &data);
        }
    }
}

/// Takes the notification icon away, on exit.
pub fn clear(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIM_DELETE, NOTIFYICONDATAW};
    let data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(hwnd as _),
        uID: 1,
        ..Default::default()
    };
    // SAFETY: as above; deleting an icon that was never added is harmless.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatlog::sensors::cpu::CpuSample;
    use heatlog::session::GpuSample;

    fn sample(cpu: Option<f32>, gpu: Option<u32>, reasons: &[&str]) -> Sample {
        Sample {
            t_ms: 0,
            cpu: CpuSample {
                usage_pct: 80.0,
                per_core_mhz: vec![4000],
                per_core_usage: vec![80.0],
            },
            gpu: Some(GpuSample {
                util_pct: 99,
                temp_c: gpu,
                throttle: Some(reasons.iter().map(|r| r.to_string()).collect()),
                ..Default::default()
            }),
            cpu_temp_c: cpu,
            ram_used_mib: 1,
            gpu2: None,
            fans: Vec::new(),
            top_procs: Vec::new(),
            power: None,
            fps: None,
            front: None,
        }
    }

    #[test]
    fn hot_means_at_the_limit_or_slowing_for_heat() {
        assert_eq!(
            hot(&sample(Some(70.0), Some(70), &[]), Some(100), Some(91)),
            None
        );
        assert!(hot(&sample(Some(98.0), Some(70), &[]), Some(100), Some(91))
            .unwrap()
            .starts_with("The CPU is at 98 °C"));
        assert!(hot(&sample(None, Some(89), &[]), None, Some(91))
            .unwrap()
            .contains("close to the 91 °C"));
        assert!(hot(
            &sample(None, Some(80), &["thermal limit (software)"]),
            None,
            None
        )
        .unwrap()
        .contains("slowing down"));
        // A power limit is not heat, and no limit known means no alert.
        assert_eq!(
            hot(
                &sample(None, Some(80), &["power limit (software)"]),
                None,
                None
            ),
            None
        );
        assert_eq!(hot(&sample(Some(99.0), Some(95), &[]), None, None), None);
    }

    #[test]
    fn one_alert_after_staying_hot_then_quiet_for_the_cooldown() {
        let t0 = Instant::now();
        let s = |secs: u64| t0 + Duration::from_secs(secs);
        let hot = || Some("hot".to_string());
        let mut a = Alerter::default();
        assert_eq!(a.check(hot(), s(0)), None);
        assert_eq!(a.check(hot(), s(5)), None);
        // A cool second starts the wait again.
        assert_eq!(a.check(None, s(6)), None);
        assert_eq!(a.check(hot(), s(7)), None);
        assert_eq!(a.check(hot(), s(17)).as_deref(), Some("hot"));
        assert_eq!(a.check(hot(), s(30)), None);
        assert_eq!(a.check(hot(), s(17 + 600)).as_deref(), Some("hot"));
    }
}
