//! One heatlog per Windows user. A second start - from a shortcut, or at
//! sign-in while one is already in the tray - shows the one that is
//! running instead of piling up copies in the background.

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

/// Per signed-in session, so two users on one PC each get their own.
const NAME: PCWSTR = w!("Local\\heatlog-gui");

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

/// Lets the slot go, for a heatlog about to start its own replacement.
pub fn release() {
    let held = HELD.swap(0, Ordering::SeqCst);
    if held != 0 {
        // SAFETY: a handle this module opened and nothing else closes.
        unsafe {
            let _ = CloseHandle(HANDLE(held as _));
        }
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
}
