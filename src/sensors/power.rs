//! Where the machine's power is coming from, and how freely Windows is
//! letting it spend that power.
//!
//! Both matter for a slow session and neither is visible in a
//! temperature: a laptop on battery cuts processor and graphics power
//! hard, and Windows' own power mode does the same thing more quietly.
//! Reading them costs two unprivileged calls, so heatlog records them
//! with every sample and a report can say "this ran on battery" instead
//! of leaving the user to wonder.

use serde::{Deserialize, Serialize};
use windows::core::GUID;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

/// Windows 11's power mode (the slider in Settings), which sits on top of
/// the power plan. Only modes Windows actually names are reported; an
/// unknown one is left out rather than guessed at.
const OVERLAYS: [(GUID, &str); 4] = [
    (
        GUID::from_u128(0x0000_0000_0000_0000_0000_0000_0000_0000),
        "Balanced",
    ),
    (
        GUID::from_u128(0x961c_c777_2547_4f9d_8174_7d86_181b_8a7a),
        "Best power efficiency",
    ),
    (
        GUID::from_u128(0xded5_74b5_45a0_4f42_8737_4634_5c09_c238),
        "Best performance",
    ),
    (
        GUID::from_u128(0xe696_53ca_cf7f_4f05_aa73_cb83_3fa9_0ad4),
        "Maximum performance",
    ),
];

/// The power plan, for the older machines that have no power mode.
const SCHEMES: [(GUID, &str); 4] = [
    (
        GUID::from_u128(0x381b_4222_f694_41f0_9685_ff5b_b260_df2e),
        "Balanced",
    ),
    (
        GUID::from_u128(0x8c5e_7fda_e8bf_4a96_9a85_a6e2_3a8c_635c),
        "High performance",
    ),
    (
        GUID::from_u128(0xa184_1308_3541_4fab_bc81_f715_56f2_0b4a),
        "Power saver",
    ),
    (
        GUID::from_u128(0xe9a4_2b02_d5df_448d_aa00_03f1_4749_eb61),
        "Ultimate performance",
    ),
];

/// What the machine was running on when a sample was taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerSample {
    /// True when the machine is running off its battery.
    pub on_battery: bool,
    /// Charge left, when the battery reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery_pct: Option<u8>,
    /// Windows' power mode or plan, by the name Windows gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

/// Reads the power state. None on a machine that will not say - a
/// desktop with no battery still answers, so this is rare.
pub fn read() -> Option<PowerSample> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: a plain out parameter that the call fills in.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    // 0 is running on battery, 1 is plugged in, 255 is "no idea".
    let on_battery = match status.ACLineStatus {
        0 => true,
        1 => false,
        _ => return None,
    };
    Some(PowerSample {
        on_battery,
        // 255 means the battery did not say.
        battery_pct: (status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent),
        mode: mode(),
    })
}

/// The power mode's name, falling back to the power plan's on a machine
/// with no modes. None when Windows reports something this heatlog does
/// not have a name for.
fn mode() -> Option<String> {
    if let Some(name) = effective_overlay().and_then(|guid| name_of(&OVERLAYS, guid)) {
        return Some(name.to_string());
    }
    active_scheme()
        .and_then(|guid| name_of(&SCHEMES, guid))
        .map(str::to_string)
}

fn name_of(table: &[(GUID, &'static str)], guid: GUID) -> Option<&'static str> {
    table
        .iter()
        .find(|(known, _)| *known == guid)
        .map(|(_, name)| *name)
}

/// `PowerGetEffectiveOverlayScheme` is exported by powrprof.dll but is
/// in no SDK import library, so it is looked up once by name. A machine
/// without it simply has no power mode, and the power plan is used.
fn overlay_fn() -> Option<OverlayFn> {
    static FOUND: std::sync::OnceLock<Option<OverlayFn>> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| {
        let name = windows::core::w!("powrprof.dll");
        // SAFETY: a NUL-terminated library name; the handle is kept for
        // the life of the process, so the pointer stays valid.
        unsafe {
            let module = LoadLibraryW(name).ok()?;
            let address =
                GetProcAddress(module, windows::core::s!("PowerGetEffectiveOverlayScheme"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                OverlayFn,
            >(address))
        }
    })
}

fn effective_overlay() -> Option<GUID> {
    let overlay = overlay_fn()?;
    let mut guid = GUID::zeroed();
    // SAFETY: an out parameter the call fills in; a non-zero return means
    // it did not, and the value is discarded.
    let status = unsafe { overlay(&mut guid) };
    (status == 0).then_some(guid)
}

/// The power mode Windows is using right now, for the power source it is
/// on now.
pub fn overlay() -> Option<GUID> {
    effective_overlay()
}

/// "Best performance" in Settings > System > Power.
pub const BEST_PERFORMANCE: GUID = GUID::from_u128(0xded5_74b5_45a0_4f42_8737_4634_5c09_c238);

/// Sets the power mode for the power source the machine is on now, as
/// the Settings slider does. False when Windows has no power mode or
/// refused.
pub fn set_overlay(guid: GUID) -> bool {
    static FOUND: std::sync::OnceLock<Option<SetOverlayFn>> = std::sync::OnceLock::new();
    let set = *FOUND.get_or_init(|| {
        // SAFETY: as in overlay_fn: the module stays loaded for good.
        unsafe {
            let module = LoadLibraryW(windows::core::w!("powrprof.dll")).ok()?;
            let address = GetProcAddress(module, windows::core::s!("PowerSetActiveOverlayScheme"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                SetOverlayFn,
            >(address))
        }
    });
    // SAFETY: the GUID is passed by value, as PowerSetActiveScheme takes it.
    set.is_some_and(|set| unsafe { set(guid) } == 0)
}

type SetOverlayFn = unsafe extern "system" fn(GUID) -> u32;

/// Whether the machine is plugged in. A desktop with no battery is.
pub fn plugged_in() -> bool {
    read().is_none_or(|p| !p.on_battery)
}

/// Whether the active power plan is Balanced: Windows offers power modes
/// only on that plan.
pub fn on_balanced_plan() -> bool {
    active_scheme() == Some(SCHEMES[0].0)
}

fn active_scheme() -> Option<GUID> {
    let mut guid: *mut GUID = std::ptr::null_mut();
    // SAFETY: Windows allocates the GUID and we copy it out before
    // freeing it, exactly as PowerGetActiveScheme is documented.
    unsafe {
        if PowerGetActiveScheme(std::ptr::null(), &mut guid) != 0 || guid.is_null() {
            return None;
        }
        let copy = *guid;
        LocalFree(guid.cast());
        Some(copy)
    }
}

#[link(name = "kernel32")]
extern "system" {
    /// Frees what PowerGetActiveScheme allocated for us.
    fn LocalFree(mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

type OverlayFn = unsafe extern "system" fn(*mut GUID) -> u32;

#[link(name = "powrprof")]
extern "system" {
    /// The active power plan, which every Windows version has.
    fn PowerGetActiveScheme(user_root: *const std::ffi::c_void, guid: *mut *mut GUID) -> u32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_power_mode_is_named_only_when_windows_names_it() {
        let efficiency = GUID::from_u128(0x961c_c777_2547_4f9d_8174_7d86_181b_8a7a);
        assert_eq!(
            name_of(&OVERLAYS, efficiency),
            Some("Best power efficiency")
        );
        assert_eq!(name_of(&SCHEMES, efficiency), None);
        // Something heatlog has never heard of is left unnamed, not
        // reported as Balanced.
        let unknown = GUID::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888);
        assert_eq!(name_of(&OVERLAYS, unknown), None);
        assert_eq!(name_of(&SCHEMES, unknown), None);
    }

    #[test]
    fn this_machine_answers_about_its_power() {
        // Whatever it says, it must not panic, and a reported battery
        // charge has to be a real percentage.
        if let Some(power) = read() {
            assert!(power.battery_pct.is_none_or(|pct| pct <= 100));
        }
    }
}
