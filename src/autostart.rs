//! Starting heatlog with Windows, minimised to the tray. The per-user Run
//! key is the setting itself, so it needs no administrator rights and
//! there is nothing in heatlog's config to fall out of step with it.

use anyhow::Result;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "heatlog";
/// The argument the Run entry passes: start in the tray, no window.
pub const TRAY_ARG: &str = "--tray";

/// Whether heatlog starts when the user signs in.
pub fn enabled() -> bool {
    crate::update::reg_value(RUN_KEY, NAME).is_some()
}

/// Points an existing Run entry at this exe, so "Start with Windows"
/// survives v0.6.0's rename (heatlog-gui.exe became heatlog.exe) or a
/// moved copy. Call once at start-up.
pub fn follow_exe() {
    let Ok(exe) = crate::elevate::exe() else {
        return;
    };
    let here = exe.to_string_lossy().to_ascii_lowercase();
    if crate::update::reg_value(RUN_KEY, NAME)
        .is_some_and(|v| !v.to_ascii_lowercase().contains(&here))
    {
        let _ = set(true);
    }
}

/// Adds or removes the Run entry for this executable.
pub fn set(on: bool) -> Result<()> {
    let command = format!("\"{}\" {TRAY_ARG}", crate::elevate::exe()?.display());
    let args: Vec<&str> = match on {
        true => vec![
            "add", RUN_KEY, "/v", NAME, "/t", "REG_SZ", "/d", &command, "/f",
        ],
        false => vec!["delete", RUN_KEY, "/v", NAME, "/f"],
    };
    // Deleting a value that was never there fails, which is fine.
    if crate::update::reg(&args).is_none() && on {
        anyhow::bail!("Windows would not record the setting");
    }
    Ok(())
}
