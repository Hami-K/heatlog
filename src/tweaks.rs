//! Windows settings heatlog changes for the user, and how to put each one
//! back exactly. Every change goes through `reg` with arguments, never a
//! shell, and its previous value (or its absence) is kept in tweaks.json
//! until it is undone. Nothing here runs in the background or at a game's
//! start: Windows applies the values itself.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::update::{reg, reg_value};

/// Where Windows keeps each program's graphics preference: what
/// Settings > System > Display > Graphics writes.
pub const GPU_KEY: &str = r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences";
/// Per-program compatibility flags: what a program's Properties >
/// Compatibility tab writes.
pub const LAYERS_KEY: &str =
    r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
const NO_FSO: &str = "DISABLEDXMAXIMIZEDWINDOWEDMODE";

/// One value heatlog changed, and what it was before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub key: String,
    pub name: String,
    /// None: the value did not exist, so undoing deletes it.
    pub old: Option<String>,
}

fn log_path() -> Result<PathBuf> {
    Ok(crate::config::data_dir()?.join("tweaks.json"))
}

pub fn changes() -> Vec<Change> {
    log_path()
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save(changes: &[Change]) -> Result<()> {
    let path = log_path()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(changes)?)?;
    Ok(())
}

/// Writes a string value, remembering the first value it replaced.
fn write(key: &str, name: &str, value: &str) -> Result<()> {
    let mut log = changes();
    if !log
        .iter()
        .any(|c| c.key == key && c.name.eq_ignore_ascii_case(name))
    {
        log.push(Change {
            key: key.into(),
            name: name.into(),
            old: reg_value(key, name),
        });
        // Logged before the write: a crash in between leaves an undo for a
        // change that never happened, which restores what is already there.
        save(&log)?;
    }
    if reg(&["add", key, "/v", name, "/t", "REG_SZ", "/d", value, "/f"]).is_none() {
        bail!("Windows would not save the setting");
    }
    Ok(())
}

/// Puts a value back as it was before heatlog first changed it. A value
/// heatlog never changed is left to `fallback`, which works out the value
/// without heatlog's part (None deletes it).
fn restore(key: &str, name: &str, fallback: Option<String>) -> Result<()> {
    let mut log = changes();
    let old = match log
        .iter()
        .position(|c| c.key == key && c.name.eq_ignore_ascii_case(name))
    {
        Some(i) => log.remove(i).old,
        None => fallback,
    };
    let done = match &old {
        Some(v) => reg(&["add", key, "/v", name, "/t", "REG_SZ", "/d", v, "/f"]),
        // Deleting a value that is already gone fails, which is fine.
        None => reg(&["delete", key, "/v", name, "/f"]).or(Some(String::new())),
    };
    if done.is_none() {
        bail!("Windows would not restore the setting");
    }
    save(&log)
}

// ------------------------------------------------- the high-performance GPU

/// "GpuPreference=2;" among a value's other settings, which are kept.
fn with_gpu_pref(old: Option<&str>, pref: Option<u8>) -> Option<String> {
    let mut parts: Vec<&str> = old
        .unwrap_or_default()
        .split(';')
        .filter(|p| !p.is_empty() && !p.starts_with("GpuPreference="))
        .collect();
    let owned = pref.map(|p| format!("GpuPreference={p}"));
    if let Some(o) = &owned {
        parts.push(o);
    }
    (!parts.is_empty()).then(|| parts.iter().map(|p| format!("{p};")).collect())
}

pub fn on_fast_gpu(exe: &Path) -> bool {
    reg_value(GPU_KEY, &exe.to_string_lossy()).is_some_and(|v| v.contains("GpuPreference=2;"))
}

pub fn set_fast_gpu(exe: &Path, on: bool) -> Result<()> {
    let name = exe.to_string_lossy();
    let now = reg_value(GPU_KEY, &name);
    match on {
        true => write(
            GPU_KEY,
            &name,
            &with_gpu_pref(now.as_deref(), Some(2)).unwrap_or_default(),
        ),
        false => restore(GPU_KEY, &name, with_gpu_pref(now.as_deref(), None)),
    }
}

// ------------------------------------------------- fullscreen optimisations

/// The flags string with DISABLEDXMAXIMIZEDWINDOWEDMODE added or removed,
/// keeping every other flag: "~ RUNASADMIN HIGHDPIAWARE" stays as it was.
fn with_no_fso(old: Option<&str>, on: bool) -> Option<String> {
    let mut flags: Vec<&str> = old
        .unwrap_or_default()
        .split_whitespace()
        .filter(|f| *f != "~" && !f.eq_ignore_ascii_case(NO_FSO))
        .collect();
    if on {
        flags.push(NO_FSO);
    }
    (!flags.is_empty()).then(|| format!("~ {}", flags.join(" ")))
}

pub fn fso_off(exe: &Path) -> bool {
    reg_value(LAYERS_KEY, &exe.to_string_lossy())
        .is_some_and(|v| v.to_ascii_uppercase().contains(NO_FSO))
}

pub fn set_fso_off(exe: &Path, on: bool) -> Result<()> {
    let name = exe.to_string_lossy();
    let now = reg_value(LAYERS_KEY, &name);
    match on {
        true => write(
            LAYERS_KEY,
            &name,
            &with_no_fso(now.as_deref(), true).unwrap_or_default(),
        ),
        false => restore(LAYERS_KEY, &name, with_no_fso(now.as_deref(), false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes real HKCU values for a made-up exe and checks both are gone
    /// afterwards. Run with APPDATA pointed at a scratch folder:
    /// `cargo test --lib tweaks -- --ignored`
    #[test]
    #[ignore]
    fn tweaks_round_trip_on_this_pc() {
        let exe = Path::new(r"C:\heatlog-test\NotARealGame.exe");
        let name = exe.to_string_lossy();
        // A flag set by someone else must survive.
        reg(&[
            "add",
            LAYERS_KEY,
            "/v",
            &name,
            "/t",
            "REG_SZ",
            "/d",
            "~ HIGHDPIAWARE",
            "/f",
        ])
        .unwrap();
        set_fso_off(exe, true).unwrap();
        set_fast_gpu(exe, true).unwrap();
        assert!(fso_off(exe) && on_fast_gpu(exe));
        set_fso_off(exe, false).unwrap();
        set_fast_gpu(exe, false).unwrap();
        assert_eq!(
            reg_value(LAYERS_KEY, &name).as_deref(),
            Some("~ HIGHDPIAWARE")
        );
        assert_eq!(reg_value(GPU_KEY, &name), None);
        assert!(changes().is_empty());
        reg(&["delete", LAYERS_KEY, "/v", &name, "/f"]).unwrap();
        assert_eq!(reg_value(LAYERS_KEY, &name), None);
    }

    #[test]
    fn a_gpu_preference_keeps_the_values_other_settings() {
        assert_eq!(with_gpu_pref(None, Some(2)).unwrap(), "GpuPreference=2;");
        assert_eq!(
            with_gpu_pref(Some("SwapEffectUpgradeEnable=1;GpuPreference=1;"), Some(2)).unwrap(),
            "SwapEffectUpgradeEnable=1;GpuPreference=2;"
        );
        assert_eq!(
            with_gpu_pref(Some("SwapEffectUpgradeEnable=1;GpuPreference=2;"), None).unwrap(),
            "SwapEffectUpgradeEnable=1;"
        );
        assert!(with_gpu_pref(Some("GpuPreference=2;"), None).is_none());
    }

    #[test]
    fn fullscreen_optimisations_keep_other_compatibility_flags() {
        assert_eq!(
            with_no_fso(None, true).unwrap(),
            "~ DISABLEDXMAXIMIZEDWINDOWEDMODE"
        );
        assert_eq!(
            with_no_fso(Some("~ RUNASADMIN HIGHDPIAWARE"), true).unwrap(),
            "~ RUNASADMIN HIGHDPIAWARE DISABLEDXMAXIMIZEDWINDOWEDMODE"
        );
        assert_eq!(
            with_no_fso(Some("~ RUNASADMIN DISABLEDXMAXIMIZEDWINDOWEDMODE"), false).unwrap(),
            "~ RUNASADMIN"
        );
        assert!(with_no_fso(Some("~ DISABLEDXMAXIMIZEDWINDOWEDMODE"), false).is_none());
    }
}
