//! Windows settings heatlog changes for the user, and how to put each one
//! back exactly. Registry changes go through `reg` with arguments, never a
//! shell; the rest through the Windows call Settings itself uses. The
//! previous value (or its absence) is kept in tweaks.json until undone. Nothing here runs in the background or at a game's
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
    /// The registry type; None is REG_SZ, as before 0.6.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ty: Option<String>,
    /// When heatlog made the change, for "Did it help?".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<chrono::DateTime<chrono::Local>>,
}

/// Not registry keys: a Windows setting read and written through its own
/// call (see `optimise`), logged the same way.
pub const SPI: &str = "spi";
pub const POWER: &str = "power";

/// A value as it is now, whichever store it lives in.
pub(crate) fn current(key: &str, name: &str) -> Option<String> {
    match key {
        SPI => crate::optimise::spi_get(name),
        POWER => crate::optimise::power_get(),
        _ => read(key, name),
    }
}

/// A registry value of any of the types heatlog writes; DWORDs as
/// decimal, as `reg add /d` takes them.
pub(crate) fn read(key: &str, name: &str) -> Option<String> {
    let output = reg(&["query", key, "/v", name])?;
    let line = output.lines().find(|l| l.trim_start().starts_with(name))?;
    let rest = line.trim_start()[name.len()..].trim_start();
    let (ty, value) = rest.split_once(char::is_whitespace)?;
    let value = value.trim();
    match ty {
        "REG_DWORD" => u32::from_str_radix(value.trim_start_matches("0x"), 16)
            .ok()
            .map(|v| v.to_string()),
        _ => (!value.is_empty()).then(|| value.to_string()),
    }
}

/// Sets a value (None deletes it). False when Windows refused.
fn put(key: &str, name: &str, ty: &str, value: Option<&str>) -> bool {
    match (key, value) {
        (SPI, Some(v)) => crate::optimise::spi_set(name, v),
        (POWER, Some(v)) => crate::optimise::power_set(v),
        (SPI | POWER, None) => true,
        (_, Some(v)) => {
            let done = reg(&["add", key, "/v", name, "/t", ty, "/d", v, "/f"]).is_some();
            if done && name == "EnableTransparency" {
                crate::optimise::announce_colours();
            }
            done
        }
        // Deleting a value that is already gone fails, which is fine.
        (_, None) => {
            reg(&["delete", key, "/v", name, "/f"]);
            true
        }
    }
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

/// Writes a value, remembering the first value it replaced.
pub(crate) fn write(key: &str, name: &str, ty: &str, value: &str) -> Result<()> {
    let mut log = changes();
    if !log
        .iter()
        .any(|c| c.key == key && c.name.eq_ignore_ascii_case(name))
    {
        log.push(Change {
            key: key.into(),
            name: name.into(),
            old: current(key, name),
            ty: (ty != "REG_SZ").then(|| ty.to_string()),
            at: Some(chrono::Local::now()),
        });
        // Logged before the write: a crash in between leaves an undo for a
        // change that never happened, which restores what is already there.
        save(&log)?;
    }
    if !put(key, name, ty, Some(value)) {
        bail!("Windows would not save the setting");
    }
    Ok(())
}

/// Puts a value back as it was before heatlog first changed it. A value
/// heatlog never changed is left to `fallback`, which works out the value
/// without heatlog's part (None deletes it).
pub(crate) fn restore(key: &str, name: &str, fallback: Option<String>) -> Result<()> {
    let mut log = changes();
    let (old, ty) = match log
        .iter()
        .position(|c| c.key == key && c.name.eq_ignore_ascii_case(name))
    {
        Some(i) => {
            let c = log.remove(i);
            (c.old, c.ty)
        }
        None => (fallback, None),
    };
    if !put(key, name, ty.as_deref().unwrap_or("REG_SZ"), old.as_deref()) {
        bail!("Windows would not restore the setting");
    }
    save(&log)
}

/// Puts back everything heatlog changed, per-game and global. Carries on
/// past a setting that will not go back, and says which ones did not.
pub fn undo_all() -> Result<()> {
    let failed: Vec<String> = changes()
        .into_iter()
        .filter(|c| restore(&c.key, &c.name, None).is_err())
        .map(|c| c.name)
        .collect();
    if !failed.is_empty() {
        bail!("Could not put back: {}", failed.join(", "));
    }
    Ok(())
}

// ------------------------------------------------- the high-performance GPU

/// "GpuPreference=2;" among a value's other settings, which are kept.
fn with_gpu_pref(old: Option<&str>, pref: Option<u8>) -> Option<String> {
    with_part(old, "GpuPreference", pref.map(|p| p.to_string()).as_deref())
}

/// One "Name=value;" setting in a DirectX preferences string set or
/// removed, keeping the others.
pub(crate) fn with_part(old: Option<&str>, part: &str, value: Option<&str>) -> Option<String> {
    let prefix = format!("{part}=");
    let mut parts: Vec<String> = old
        .unwrap_or_default()
        .split(';')
        .filter(|p| !p.is_empty() && !p.starts_with(&prefix))
        .map(str::to_string)
        .collect();
    if let Some(v) = value {
        parts.push(format!("{prefix}{v}"));
    }
    (!parts.is_empty()).then(|| parts.iter().map(|p| format!("{p};")).collect())
}

/// A setting's value in a DirectX preferences string.
pub(crate) fn part_of<'a>(value: &'a str, part: &str) -> Option<&'a str> {
    value
        .split(';')
        .find_map(|p| p.strip_prefix(part)?.strip_prefix('='))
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
            "REG_SZ",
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
            "REG_SZ",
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
        assert_eq!(
            part_of(
                "SwapEffectUpgradeEnable=1;VRROptimizeEnable=0;",
                "VRROptimizeEnable"
            ),
            Some("0")
        );
        assert_eq!(part_of("GpuPreference=2;", "Gpu"), None);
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
