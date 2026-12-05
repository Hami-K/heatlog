//! Running heatlog as administrator, for the one feature that needs it.
//!
//! PawnIO's device is open to administrators only, so heatlog can read
//! the CPU's own temperature registers only when it happens to be
//! elevated. heatlog never forces that: this module is the user asking
//! for it, either once (restart now) or from then on (a Windows
//! compatibility flag on this executable, for this user).
//!
//! The flag is the same one the Compatibility tab in a file's
//! properties sets. It is per-user, needs no administrator rights to
//! set, and survives heatlog updating itself because the path does not
//! change.

use std::path::PathBuf;

use anyhow::{Context, Result};

const LAYERS_KEY: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
const RUN_AS_ADMIN: &str = "~ RUNASADMIN";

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

/// Whether Windows has been told to always start heatlog elevated.
pub fn always_elevated() -> bool {
    let Ok(path) = exe() else {
        return false;
    };
    crate::update::reg_value(LAYERS_KEY, &path.to_string_lossy())
        .is_some_and(|value| value.to_ascii_uppercase().contains("RUNASADMIN"))
}

/// Turns the "always run as administrator" flag on or off for this user
/// and this executable.
pub fn set_always_elevated(on: bool) -> Result<()> {
    let path = exe()?;
    let path = path.to_string_lossy().to_string();
    let args: Vec<&str> = match on {
        true => vec![
            "add",
            LAYERS_KEY,
            "/v",
            &path,
            "/t",
            "REG_SZ",
            "/d",
            RUN_AS_ADMIN,
            "/f",
        ],
        false => vec!["delete", LAYERS_KEY, "/v", &path, "/f"],
    };
    // Deleting a value that was never there fails, which is fine: the
    // end state is what was asked for.
    if crate::update::reg(&args).is_none() && on {
        anyhow::bail!("Windows would not record the setting");
    }
    Ok(())
}

/// Starts a fresh heatlog with administrator rights. The caller closes
/// this one; Windows shows the usual prompt, and declining it simply
/// leaves the current heatlog running.
pub fn restart_as_admin() -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let path = exe()?;
    std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("Start-Process -Verb RunAs -FilePath '{}'", path.display()),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .context("asking Windows to restart heatlog as administrator")?;
    Ok(())
}
