//! One heatlog per Windows user. A second start - from a shortcut, or at
//! sign-in while one is already in the tray - shows the one that is
//! running instead of piling up copies in the background.

use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

/// Per signed-in session, so two users on one PC each get their own.
const NAME: PCWSTR = w!("Local\\heatlog-gui");

/// Passed to a heatlog started to replace this one (as administrator, or
/// after an update). The old one keeps the slot until it exits, so no
/// other start can slip in while Windows asks for permission.
pub const HANDOVER_ARG: &str = "--handover";
/// How long a replacement waits for the old heatlog to exit.
const HANDOVER_WAIT: Duration = Duration::from_secs(10);

static HELD: AtomicIsize = AtomicIsize::new(0);

/// Claims the one heatlog slot. False when another heatlog has it.
pub fn claim() -> bool {
    match open(NAME) {
        Some(handle) => {
            HELD.store(handle.0 as isize, Ordering::SeqCst);
            true
        }
        None => false,
    }
}

/// For a replacement: waits for the heatlog it replaces to exit and
/// free the slot. False if it is still there after the wait.
pub fn claim_after_handover() -> bool {
    match wait_open(NAME, HANDOVER_WAIT) {
        Some(handle) => {
            HELD.store(handle.0 as isize, Ordering::SeqCst);
            true
        }
        None => false,
    }
}

fn wait_open(name: PCWSTR, wait: Duration) -> Option<HANDLE> {
    let start = Instant::now();
    loop {
        if let Some(handle) = open(name) {
            return Some(handle);
        }
        if start.elapsed() > wait {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The lock if nobody else holds it. An elevated heatlog's lock cannot
/// even be opened by a normal one, which also means "already running".
fn open(name: PCWSTR) -> Option<HANDLE> {
    // SAFETY: a named mutex with default security; the handle is closed
    // here or kept for the life of the process.
    unsafe {
        let handle = CreateMutexW(None, false, name).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return None;
        }
        Some(handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_heatlog_finds_the_first_and_the_slot_frees_on_release() {
        let name = w!("Local\\heatlog-gui-test-slot");
        let first = open(name).expect("the slot starts free");
        assert!(open(name).is_none(), "a second claim must fail");
        // SAFETY: the handle opened above.
        unsafe { CloseHandle(first).unwrap() };
        assert!(open(name).is_some(), "free again once released");
    }

    #[test]
    fn a_replacement_gets_the_slot_once_the_old_one_lets_go() {
        let name = w!("Local\\heatlog-gui-test-handover");
        let old = open(name).expect("the slot starts free").0 as isize;
        let exits = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            // SAFETY: the handle opened above, closed once.
            unsafe { CloseHandle(HANDLE(old as _)).unwrap() };
        });
        let started = Instant::now();
        assert!(
            wait_open(name, Duration::from_millis(50)).is_none(),
            "taken until it exits"
        );
        assert!(wait_open(name, HANDOVER_WAIT).is_some());
        assert!(started.elapsed() >= Duration::from_millis(250));
        exits.join().unwrap();
    }
}
