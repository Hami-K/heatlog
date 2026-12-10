//! Running heatlog as administrator, for the one feature that needs it.
//!
//! PawnIO's device is open to administrators only, so heatlog can read
//! the CPU's own temperature registers only when it happens to be
//! elevated. heatlog never forces that: this module is the user asking
//! for it, either once (restart now) or from then on (a setting).
//!
//! "From then on" is heatlog asking Windows itself at start-up, rather
//! than a compatibility flag on the exe: Windows silently skips a sign-in
//! program flagged that way, while heatlog asking works from sign-in too.
//! Never a scheduled task with highest privileges: heatlog lives in a
//! folder the user can write to, so that would hand administrator rights,
//! unasked, to whatever replaced the exe.

use std::path::PathBuf;

use anyhow::{Context, Result};

/// Where versions before 0.5.2 recorded "always run as administrator".
const LAYERS_KEY: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";

/// This program's own path.
pub fn exe() -> Result<PathBuf> {
    std::env::current_exe().context("finding heatlog's own path")
}

/// Whether this heatlog is running with administrator rights right now.
pub fn is_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token = HANDLE::default();
    // SAFETY: a token handle this function opens, queries and closes.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0u32;
        let read = GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        let _ = CloseHandle(token);
        read.is_ok() && elevation.TokenIsElevated != 0
    }
}

/// Whether the user asked for heatlog to always start elevated.
pub fn always_elevated() -> bool {
    crate::config::load_or_create().is_ok_and(|cfg| cfg.always_admin)
}

pub fn set_always_elevated(on: bool) -> Result<()> {
    let mut cfg = crate::config::load_or_create()?;
    cfg.always_admin = on;
    crate::config::save(&cfg)
}

/// Moves a compatibility flag set by an older heatlog into the setting,
/// once. Left in place, the flag would go on stopping heatlog from
/// starting with Windows.
pub fn migrate_compat_flag() {
    let Ok(path) = exe() else { return };
    let path = path.to_string_lossy().to_string();
    let flagged = crate::update::reg_value(LAYERS_KEY, &path)
        .is_some_and(|value| value.to_ascii_uppercase().contains("RUNASADMIN"));
    if flagged
        && crate::update::reg(&["delete", LAYERS_KEY, "/v", &path, "/f"]).is_some()
        && set_always_elevated(true).is_err()
    {
        // The flag is gone but the setting did not save: put it back.
        crate::update::reg(&[
            "add",
            LAYERS_KEY,
            "/v",
            &path,
            "/t",
            "REG_SZ",
            "/d",
            "~ RUNASADMIN",
            "/f",
        ]);
    }
}

/// Starts a fresh heatlog with administrator rights, passing it `params`
/// (heatlog's own flags). Windows asks first: `Ok(false)` when the user
/// says no, and this heatlog should carry on as it is.
pub fn restart_as_admin(params: &str) -> Result<bool> {
    crate::shell::run_as_admin(&exe()?, params)
}
