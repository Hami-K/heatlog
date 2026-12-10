//! Starting other programs safely. Nothing goes through cmd or PowerShell,
//! whose parsing turns a `&` or `'` in a path into a command, and Windows'
//! own tools are named by full path: a bare name is looked up next to
//! heatlog first, where anything could have been downloaded alongside it.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// A program in System32, by full path.
pub fn system32(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("System32")
        .join(name)
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn execute(verb: PCWSTR, file: &OsStr, params: &str) -> windows::core::Result<()> {
    let file = wide(file);
    let params = wide(OsStr::new(params));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: every pointer is to a NUL-terminated buffer that outlives
    // the call, and the struct's size is set as the API requires.
    unsafe { ShellExecuteExW(&mut info) }
}

/// Opens a file or web address with whatever the user has chosen for it.
pub fn open(target: impl AsRef<OsStr>) {
    let _ = execute(w!("open"), target.as_ref(), "");
}

/// Starts a program with administrator rights, Windows asking first.
/// `Ok(false)` when the user says no. `params` must be heatlog's own
/// fixed flags, never text from elsewhere: it is not quoted.
pub fn run_as_admin(file: &Path, params: &str) -> Result<bool> {
    match execute(w!("runas"), file.as_os_str(), params) {
        Ok(()) => Ok(true),
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(false),
        Err(e) => bail!("Windows would not start {}: {e}", file.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_tools_are_named_by_full_path() {
        let reg = system32("reg.exe");
        assert!(reg.is_absolute());
        assert!(reg.is_file(), "{}", reg.display());
    }
}
