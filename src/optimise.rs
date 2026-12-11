//! The Optimise tab's cards: Windows settings that can help games, each
//! one change, all off until the user turns one on. A card changes the
//! setting once, through `tweaks`, which keeps the old value; nothing runs
//! at a game's start or in the background.
//!
//! Left out on purpose: RAM cleaners, turning off Defender, Memory
//! Integrity, Secure Boot or Windows Update (anti-cheat needs them), core
//! parking, timer resolution, network hacks, the Ultimate Performance
//! plan, disabling services, bcdedit, MMCSS keys and MSI mode.

use anyhow::{bail, Result};

use crate::sensors::power;
use crate::tweaks::{self, POWER, SPI};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    Recommended,
    Optional,
    Situational,
}

impl Badge {
    pub fn label(self) -> &'static str {
        match self {
            Badge::Recommended => "Recommended",
            Badge::Optional => "Optional",
            Badge::Situational => "Situational",
        }
    }
}

pub enum Kind {
    /// A registry value. `missing` is what Windows does when it is absent.
    Reg {
        key: &'static str,
        name: &'static str,
        ty: &'static str,
        on: &'static str,
        missing: &'static str,
    },
    /// One "Name=value;" part of a DirectX preferences string.
    Part {
        key: &'static str,
        name: &'static str,
        part: &'static str,
        on: &'static str,
    },
    /// A setting read and written with SystemParametersInfo.
    Spi {
        name: &'static str,
        on: &'static str,
    },
    /// Windows' power mode for the plugged-in power source.
    Power,
    /// No switch heatlog can safely flip: the card opens Settings.
    Link(&'static str),
}

pub struct Tweak {
    pub id: &'static str,
    pub name: &'static str,
    /// One line under the name.
    pub line: &'static str,
    pub badge: Badge,
    /// Small / Noticeable / Big / Varies, said honestly.
    pub impact: &'static str,
    pub admin: bool,
    pub restart: bool,
    /// What exactly it does, in plain words.
    pub what: &'static str,
    pub not_if: &'static str,
    pub kind: Kind,
}

const DX: &str = r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences";

pub const ALL: [Tweak; 13] = [
    Tweak {
        id: "power",
        name: "Power mode: Best performance",
        line: "Lets the processor run at full speed when plugged in.",
        badge: Badge::Recommended,
        impact: "Noticeable",
        admin: false,
        restart: false,
        what: "Sets Windows' power mode to Best performance, the same as Settings > System > \
               Power > Power mode. Only the plugged-in mode changes; on battery stays as it is.",
        not_if: "you want a quieter, cooler laptop on the desk more than extra speed.",
        kind: Kind::Power,
    },
    Tweak {
        id: "game-mode",
        name: "Game Mode on",
        line: "Windows puts the game first and holds back updates while you play.",
        badge: Badge::Recommended,
        impact: "Small, varies",
        admin: false,
        restart: false,
        what: "Turns on Game Mode, the same as Settings > Gaming > Game Mode. It is on unless \
               someone turned it off.",
        not_if: "a game you play behaves worse with it; some older games do.",
        kind: Kind::Reg {
            key: r"HKCU\Software\Microsoft\GameBar",
            name: "AutoGameModeEnabled",
            ty: "REG_DWORD",
            on: "1",
            missing: "1",
        },
    },
    Tweak {
        id: "game-bar-recording",
        name: "Game Bar background recording off",
        line: "Stops Windows recording the last minutes of every game.",
        badge: Badge::Recommended,
        impact: "Small to noticeable",
        admin: false,
        restart: false,
        what: "Turns off \"Record what happened\" in Settings > Gaming > Captures. Recording a \
               clip on demand still works.",
        not_if: "you save clips of what just happened with Win+Alt+G.",
        kind: Kind::Reg {
            key: r"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR",
            name: "HistoricalCaptureEnabled",
            ty: "REG_DWORD",
            on: "0",
            missing: "0",
        },
    },
    Tweak {
        id: "sticky-keys",
        name: "Sticky Keys shortcut off",
        line: "Pressing Shift five times no longer pops up a box over the game.",
        badge: Badge::Recommended,
        impact: "Stops interruptions",
        admin: false,
        restart: false,
        what: "Turns off the keyboard shortcut for Sticky Keys, the same as Settings > \
               Accessibility > Keyboard. Sticky Keys itself stays available.",
        not_if: "you use the shortcut to turn Sticky Keys on.",
        kind: Kind::Spi {
            name: "StickyKeysShortcut",
            on: "0",
        },
    },
    Tweak {
        id: "filter-keys",
        name: "Filter Keys shortcut off",
        line: "Holding right Shift for eight seconds no longer turns on Filter Keys.",
        badge: Badge::Recommended,
        impact: "Stops interruptions",
        admin: false,
        restart: false,
        what: "Turns off the keyboard shortcut for Filter Keys, the same as Settings > \
               Accessibility > Keyboard. Filter Keys itself stays available.",
        not_if: "you use the shortcut to turn Filter Keys on.",
        kind: Kind::Spi {
            name: "FilterKeysShortcut",
            on: "0",
        },
    },
    Tweak {
        id: "toggle-keys",
        name: "Toggle Keys shortcut off",
        line: "Holding Num Lock for five seconds no longer turns on Toggle Keys.",
        badge: Badge::Recommended,
        impact: "Stops interruptions",
        admin: false,
        restart: false,
        what: "Turns off the keyboard shortcut for Toggle Keys, the same as Settings > \
               Accessibility > Keyboard. Toggle Keys itself stays available.",
        not_if: "you use the shortcut to turn Toggle Keys on.",
        kind: Kind::Spi {
            name: "ToggleKeysShortcut",
            on: "0",
        },
    },
    Tweak {
        id: "windowed-optimisations",
        name: "Optimisations for windowed games",
        line: "Lets games in a window or borderless window present frames like fullscreen ones.",
        badge: Badge::Optional,
        impact: "Varies",
        admin: false,
        restart: false,
        what: "Turns on Settings > System > Display > Graphics > Optimisations for windowed \
               games. Applies from a game's next start.",
        not_if: "a game starts flickering or showing a black screen; turn it off again.",
        kind: Kind::Part {
            key: DX,
            name: "DirectXUserGlobalSettings",
            part: "SwapEffectUpgradeEnable",
            on: "1",
        },
    },
    Tweak {
        id: "hags",
        name: "Hardware-accelerated GPU scheduling",
        line: "Lets the graphics card schedule its own work.",
        badge: Badge::Situational,
        impact: "Varies",
        admin: true,
        restart: true,
        what: "Turns on Settings > System > Display > Graphics > Hardware-accelerated GPU \
               scheduling. Needs a restart, and a graphics card and driver that support it.",
        not_if: "you have seen stutter with it on. Note that NVIDIA DLSS Frame Generation \
                 needs it on, so turning it off again stops Frame Generation.",
        kind: Kind::Reg {
            key: r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
            name: "HwSchMode",
            ty: "REG_DWORD",
            on: "2",
            // Absent means the driver decides; `is_on` asks it.
            missing: "",
        },
    },
    Tweak {
        id: "mouse-acceleration",
        name: "Mouse acceleration off",
        line: "The pointer moves the same distance however fast you move the mouse.",
        badge: Badge::Optional,
        impact: "Aim consistency, not FPS",
        admin: false,
        restart: false,
        what: "Turns off Enhance pointer precision, the same as Settings > Bluetooth & \
               devices > Mouse > Additional mouse settings.",
        not_if: "you like the pointer speeding up with fast movements, or on a touchpad.",
        kind: Kind::Spi {
            name: "MouseAcceleration",
            on: "0",
        },
    },
    Tweak {
        id: "key-repeat",
        name: "Shortest key repeat delay",
        line: "A held key starts repeating sooner.",
        badge: Badge::Optional,
        impact: "Small, held keys only",
        admin: false,
        restart: false,
        what: "Sets the repeat delay to the shortest, the same as Control Panel > Keyboard > \
               Repeat delay. The repeat rate is left as it is.",
        not_if: "you find keys repeating when you only meant to press once.",
        kind: Kind::Spi {
            name: "KeyboardDelay",
            on: "0",
        },
    },
    Tweak {
        id: "delivery-optimisation",
        name: "Don't share updates with other PCs",
        line: "Stops Windows uploading updates to other computers while you play.",
        badge: Badge::Optional,
        impact: "Bandwidth only",
        admin: true,
        restart: false,
        what: "Turns off Allow downloads from other PCs in Settings > Windows Update > \
               Advanced options > Delivery Optimization. Updates still download.",
        not_if: "several PCs at home share updates to save on a capped connection.",
        kind: Kind::Reg {
            key: r"HKU\S-1-5-20\Software\Microsoft\Windows\CurrentVersion\DeliveryOptimization\Settings",
            name: "DownloadMode",
            ty: "REG_DWORD",
            on: "0",
            missing: "1",
        },
    },
    Tweak {
        id: "animations",
        name: "Animation effects off",
        line: "Windows opens and closes things without animating them.",
        badge: Badge::Optional,
        impact: "Desktop only",
        admin: false,
        restart: false,
        what: "Turns off Windows' animation effects, the switch in Settings > Accessibility > \
               Visual effects. Games are not affected; the desktop feels snappier.",
        not_if: "you like the animations.",
        kind: Kind::Spi {
            name: "AnimationEffects",
            on: "0",
        },
    },
    Tweak {
        id: "transparency",
        name: "Transparency effects off",
        line: "The taskbar and Start menu go solid instead of see-through.",
        badge: Badge::Optional,
        impact: "Desktop only",
        admin: false,
        restart: false,
        what: "Turns off Settings > Personalization > Colors > Transparency effects. Games are \
               not affected.",
        not_if: "you like the see-through look.",
        kind: Kind::Reg {
            key: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            name: "EnableTransparency",
            ty: "REG_DWORD",
            on: "0",
            missing: "1",
        },
    },
];

/// Do Not Disturb has no documented home in the registry, so it is a link
/// to Settings, not a switch.
pub const DO_NOT_DISTURB: Tweak = Tweak {
    id: "do-not-disturb",
    name: "Do not disturb while gaming",
    line: "Hides notifications while a game is in fullscreen.",
    badge: Badge::Optional,
    impact: "Stops interruptions",
    admin: false,
    restart: false,
    what: "Windows keeps this switch where heatlog cannot change it safely, so this opens \
           Settings > System > Notifications. Turn on \"When playing a game\" under \"Turn on \
           do not disturb automatically\".",
    not_if: "you want to see messages while you play.",
    kind: Kind::Link("ms-settings:notifications"),
};

pub fn find(id: &str) -> Option<&'static Tweak> {
    ALL.iter().find(|t| t.id == id)
}

/// The card a logged change belongs to; None for per-game changes.
pub fn of_change(change: &tweaks::Change) -> Option<&'static Tweak> {
    ALL.iter().find(|t| {
        t.slot()
            .is_some_and(|(key, name)| key == change.key && name.eq_ignore_ascii_case(&change.name))
    })
}

impl Tweak {
    /// Where the setting lives, as tweaks.json logs it.
    fn slot(&self) -> Option<(&'static str, &'static str)> {
        match &self.kind {
            Kind::Reg { key, name, .. } | Kind::Part { key, name, .. } => Some((key, name)),
            Kind::Spi { name, .. } => Some((SPI, name)),
            Kind::Power => Some((POWER, "Power mode")),
            Kind::Link(_) => None,
        }
    }

    /// Whether the setting is the way this card sets it, whoever set it.
    pub fn is_on(&self) -> bool {
        match &self.kind {
            Kind::Reg {
                key,
                name,
                on,
                missing,
                ..
            } => {
                let now = tweaks::read(key, name).or_else(|| match *name {
                    // Not set: the driver's own choice, which it reports.
                    "HwSchMode" => crate::sensors::wddm::hardware_scheduling()
                        .map(|on| if on { "2" } else { "1" }.to_string()),
                    _ => None,
                });
                now.as_deref().unwrap_or(missing) == *on
            }
            Kind::Part {
                key,
                name,
                part,
                on,
            } => tweaks::read(key, name).is_some_and(|v| tweaks::part_of(&v, part) == Some(on)),
            Kind::Spi { name, on } => spi_get(name).as_deref() == Some(*on),
            Kind::Power => power::overlay() == Some(power::BEST_PERFORMANCE),
            Kind::Link(_) => false,
        }
    }

    /// Whether heatlog made this change, so turning it off puts back the
    /// old value. A setting that was already this way is not heatlog's
    /// to undo.
    pub fn by_heatlog(&self) -> bool {
        self.slot().is_some_and(|(key, name)| {
            tweaks::changes()
                .iter()
                .any(|c| c.key == key && c.name.eq_ignore_ascii_case(name))
        })
    }

    /// Why this card cannot be changed right now, if it cannot.
    pub fn blocked(&self, elevated: bool) -> Option<&'static str> {
        if let Kind::Power = self.kind {
            if !power::on_balanced_plan() {
                return Some(
                    "Windows offers power modes only on the Balanced power plan, and this PC \
                     uses another one.",
                );
            }
            if !power::plugged_in() {
                return Some("Plug in first: this changes the plugged-in power mode.");
            }
        }
        (self.admin && !elevated).then_some("Needs heatlog running as administrator.")
    }

    /// The exact change, setting by setting: "old -> new".
    pub fn exact(&self) -> String {
        let shown = |v: Option<String>| v.unwrap_or_else(|| "(not set)".into());
        match &self.kind {
            Kind::Reg { key, name, on, .. } => {
                format!("{key}\\{name}: {} -> {on}", shown(tweaks::read(key, name)))
            }
            Kind::Part {
                key,
                name,
                part,
                on,
            } => {
                let now = tweaks::read(key, name);
                let part_now = now
                    .as_deref()
                    .and_then(|v| tweaks::part_of(v, part))
                    .map(str::to_string);
                format!("{key}\\{name}: {part}={} -> {part}={on}", shown(part_now))
            }
            Kind::Spi { name, on } => {
                format!(
                    "SystemParametersInfo {name}: {} -> {on}",
                    shown(spi_get(name))
                )
            }
            Kind::Power => format!(
                "Power mode (plugged in): {} -> Best performance",
                power::read()
                    .and_then(|p| p.mode)
                    .unwrap_or_else(|| "(unknown)".into())
            ),
            Kind::Link(uri) => format!("Opens {uri}; changes nothing itself."),
        }
    }

    /// Turns the card on or off. If heatlog changed the setting, either
    /// way puts back exactly what was there; otherwise it writes the
    /// card's value (on) or the opposite (off, for a setting Windows
    /// already had on), keeping the old value for later.
    pub fn set(&self, on: bool) -> Result<()> {
        let Some((key, name)) = self.slot() else {
            bail!("This card only opens Settings");
        };
        if self.by_heatlog() {
            return tweaks::restore(key, name, None);
        }
        // The opposite of each card's value: every one is a switch.
        let pick = |v: &'static str| match (on, v) {
            (true, v) => v,
            (false, "0") => "1",
            (false, "2") => "1", // HAGS: 2 on, 1 off
            (false, _) => "0",
        };
        match &self.kind {
            Kind::Reg { ty, on, .. } => tweaks::write(key, name, ty, pick(on)),
            Kind::Part { part, on, .. } => {
                let new =
                    tweaks::with_part(tweaks::read(key, name).as_deref(), part, Some(pick(on)))
                        .unwrap_or_default();
                tweaks::write(key, name, "REG_SZ", &new)
            }
            Kind::Spi { on, .. } => tweaks::write(key, name, "", pick(on)),
            Kind::Power => {
                // Off: the Balanced mode, whose overlay is the zero GUID.
                let mode = if on {
                    power::BEST_PERFORMANCE.to_u128()
                } else {
                    0
                };
                tweaks::write(key, name, "", &format!("{mode:032x}"))
            }
            Kind::Link(_) => unreachable!(),
        }
    }
}

/// The cards in the Recommended preset.
pub fn recommended() -> impl Iterator<Item = &'static Tweak> {
    ALL.iter().filter(|t| t.badge == Badge::Recommended)
}

// --------------------------------------------------------- the power mode

pub(crate) fn power_get() -> Option<String> {
    power::overlay().map(|g| format!("{:032x}", g.to_u128()))
}

pub(crate) fn power_set(value: &str) -> bool {
    // Windows sets the mode for the power source in use, so on battery
    // this would change the wrong one.
    power::plugged_in()
        && u128::from_str_radix(value, 16)
            .is_ok_and(|v| power::set_overlay(windows::core::GUID::from_u128(v)))
}

// ------------------------------------------------- SystemParametersInfo

/// Each setting as a short string: "0"/"1" for a switch, the number for
/// the repeat delay.
pub(crate) fn spi_get(name: &str) -> Option<String> {
    use windows::Win32::UI::Accessibility::{FILTERKEYS, STICKYKEYS, TOGGLEKEYS};
    use windows::Win32::UI::WindowsAndMessaging::*;
    const HOTKEY: u32 = 4; // SKF_, FKF_ and TKF_HOTKEYACTIVE alike
    let flag = |on: bool| if on { "1" } else { "0" }.to_string();
    // SAFETY: each call fills a structure or integer of the size it is given.
    unsafe {
        let none = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        match name {
            "MouseAcceleration" => {
                let mut v = [0i32; 3];
                SystemParametersInfoW(SPI_GETMOUSE, 0, Some(v.as_mut_ptr().cast()), none).ok()?;
                Some(flag(v[2] != 0))
            }
            "KeyboardDelay" => {
                let mut v = 0i32;
                SystemParametersInfoW(
                    SPI_GETKEYBOARDDELAY,
                    0,
                    Some((&mut v as *mut i32).cast()),
                    none,
                )
                .ok()?;
                Some(v.to_string())
            }
            "AnimationEffects" => {
                // "1" all on, "0" all off, else each in ANIMATION_EFFECTS order.
                let each: Option<String> = ANIMATION_EFFECTS
                    .iter()
                    .map(|&(get, _)| effect_get(get).map(|on| if on { '1' } else { '0' }))
                    .collect();
                let each = each?;
                Some(match each.chars().all(|c| c == '1') {
                    true => "1".into(),
                    false if each.chars().all(|c| c == '0') => "0".into(),
                    false => each,
                })
            }
            "StickyKeysShortcut" => {
                let mut v = STICKYKEYS {
                    cbSize: size_of::<STICKYKEYS>() as u32,
                    ..Default::default()
                };
                SystemParametersInfoW(
                    SPI_GETSTICKYKEYS,
                    v.cbSize,
                    Some((&mut v as *mut STICKYKEYS).cast()),
                    none,
                )
                .ok()?;
                Some(flag(v.dwFlags.0 & HOTKEY != 0))
            }
            "FilterKeysShortcut" => {
                let mut v = FILTERKEYS {
                    cbSize: size_of::<FILTERKEYS>() as u32,
                    ..Default::default()
                };
                SystemParametersInfoW(
                    SPI_GETFILTERKEYS,
                    v.cbSize,
                    Some((&mut v as *mut FILTERKEYS).cast()),
                    none,
                )
                .ok()?;
                Some(flag(v.dwFlags & HOTKEY != 0))
            }
            "ToggleKeysShortcut" => {
                let mut v = TOGGLEKEYS {
                    cbSize: size_of::<TOGGLEKEYS>() as u32,
                    ..Default::default()
                };
                SystemParametersInfoW(
                    SPI_GETTOGGLEKEYS,
                    v.cbSize,
                    Some((&mut v as *mut TOGGLEKEYS).cast()),
                    none,
                )
                .ok()?;
                Some(flag(v.dwFlags & HOTKEY != 0))
            }
            _ => None,
        }
    }
}

/// What Settings > Accessibility > Visual effects > Animation effects
/// switches, as (get, set) SystemParametersInfo actions: the animation
/// of controls in windows, menus, combo boxes, list boxes, menu fade,
/// selection fade, tooltips and tooltip fade, then minimising and
/// maximising windows (0x48, which takes an ANIMATIONINFO).
const ANIMATION_EFFECTS: [(u32, u32); 9] = [
    (0x1042, 0x1043),
    (0x1002, 0x1003),
    (0x1004, 0x1005),
    (0x1006, 0x1007),
    (0x1012, 0x1013),
    (0x1014, 0x1015),
    (0x1016, 0x1017),
    (0x1018, 0x1019),
    (0x0048, 0x0049),
];

fn effect_get(action: u32) -> Option<bool> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let none = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: each action fills a BOOL, or the ANIMATIONINFO it is given.
    unsafe {
        if action == 0x48 {
            let mut info = ANIMATIONINFO {
                cbSize: size_of::<ANIMATIONINFO>() as u32,
                iMinAnimate: 0,
            };
            SystemParametersInfoW(
                SPI_GETANIMATION,
                info.cbSize,
                Some((&mut info as *mut ANIMATIONINFO).cast()),
                none,
            )
            .ok()?;
            return Some(info.iMinAnimate != 0);
        }
        let mut v = windows::Win32::Foundation::BOOL(0);
        SystemParametersInfoW(
            SYSTEM_PARAMETERS_INFO_ACTION(action),
            0,
            Some((&mut v as *mut windows::Win32::Foundation::BOOL).cast()),
            none,
        )
        .ok()?;
        Some(v.as_bool())
    }
}

fn effect_set(action: u32, on: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let save = SPIF_UPDATEINIFILE | SPIF_SENDCHANGE;
    // SAFETY: as in effect_get; these take the new value in place of a
    // pointer, the last an ANIMATIONINFO.
    unsafe {
        if action == 0x49 {
            let mut info = ANIMATIONINFO {
                cbSize: size_of::<ANIMATIONINFO>() as u32,
                iMinAnimate: on as i32,
            };
            return SystemParametersInfoW(
                SPI_SETANIMATION,
                info.cbSize,
                Some((&mut info as *mut ANIMATIONINFO).cast()),
                save,
            )
            .is_ok();
        }
        SystemParametersInfoW(
            SYSTEM_PARAMETERS_INFO_ACTION(action),
            0,
            Some(on as usize as *mut _),
            save,
        )
        .is_ok()
    }
}

/// Sets one of `spi_get`'s settings, saved for the next sign-in and
/// announced to running programs, as Settings does.
pub(crate) fn spi_set(name: &str, value: &str) -> bool {
    use windows::Win32::UI::Accessibility::{FILTERKEYS, STICKYKEYS, STICKYKEYS_FLAGS, TOGGLEKEYS};
    use windows::Win32::UI::WindowsAndMessaging::*;
    const HOTKEY: u32 = 4;
    let Ok(n) = value.parse::<u32>() else {
        return false;
    };
    let bit = |flags: u32| {
        if n != 0 {
            flags | HOTKEY
        } else {
            flags & !HOTKEY
        }
    };
    let save = SPIF_UPDATEINIFILE | SPIF_SENDCHANGE;
    let none = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: as in spi_get; a set passes the same structure back.
    unsafe {
        match name {
            "MouseAcceleration" => {
                let mut v = [0i32; 3];
                if SystemParametersInfoW(SPI_GETMOUSE, 0, Some(v.as_mut_ptr().cast()), none)
                    .is_err()
                {
                    return false;
                }
                v[2] = n as i32;
                // Windows' own thresholds when acceleration is turned on.
                if n != 0 && v[0] == 0 && v[1] == 0 {
                    v = [6, 10, 1];
                }
                SystemParametersInfoW(SPI_SETMOUSE, 0, Some(v.as_mut_ptr().cast()), save).is_ok()
            }
            "KeyboardDelay" => SystemParametersInfoW(SPI_SETKEYBOARDDELAY, n, None, save).is_ok(),
            "AnimationEffects" => ANIMATION_EFFECTS.iter().enumerate().all(|(i, &(_, set))| {
                // One digit for all of them, or one each.
                let on = match value.len() {
                    1 => n != 0,
                    _ => value.as_bytes().get(i) == Some(&b'1'),
                };
                effect_set(set, on)
            }),
            "StickyKeysShortcut" => {
                let mut v = STICKYKEYS {
                    cbSize: size_of::<STICKYKEYS>() as u32,
                    ..Default::default()
                };
                let p = Some((&mut v as *mut STICKYKEYS).cast());
                SystemParametersInfoW(SPI_GETSTICKYKEYS, v.cbSize, p, none).is_ok() && {
                    v.dwFlags = STICKYKEYS_FLAGS(bit(v.dwFlags.0));
                    SystemParametersInfoW(SPI_SETSTICKYKEYS, v.cbSize, p, save).is_ok()
                }
            }
            "FilterKeysShortcut" => {
                let mut v = FILTERKEYS {
                    cbSize: size_of::<FILTERKEYS>() as u32,
                    ..Default::default()
                };
                let p = Some((&mut v as *mut FILTERKEYS).cast());
                SystemParametersInfoW(SPI_GETFILTERKEYS, v.cbSize, p, none).is_ok() && {
                    v.dwFlags = bit(v.dwFlags);
                    SystemParametersInfoW(SPI_SETFILTERKEYS, v.cbSize, p, save).is_ok()
                }
            }
            "ToggleKeysShortcut" => {
                let mut v = TOGGLEKEYS {
                    cbSize: size_of::<TOGGLEKEYS>() as u32,
                    ..Default::default()
                };
                let p = Some((&mut v as *mut TOGGLEKEYS).cast());
                SystemParametersInfoW(SPI_GETTOGGLEKEYS, v.cbSize, p, none).is_ok() && {
                    v.dwFlags = bit(v.dwFlags);
                    SystemParametersInfoW(SPI_SETTOGGLEKEYS, v.cbSize, p, save).is_ok()
                }
            }
            _ => false,
        }
    }
}

/// Tells Explorer a colour setting changed, so transparency switches
/// without signing out.
pub(crate) fn announce_colours() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };
    let what: Vec<u16> = "ImmersiveColorSet\0".encode_utf16().collect();
    // SAFETY: a NUL-terminated string that outlives the call.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(what.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
    }
}

// ------------------------------------------------------- restore point

/// Asks Windows for a restore point. Ok(true) only when a new one really
/// exists afterwards: with System Protection off the call fails, and
/// Windows quietly makes at most one a day.
pub fn restore_point() -> Result<bool> {
    use windows::Win32::System::Restore::*;
    let before = newest_restore_point();
    let mut description = [0u16; 256];
    for (slot, c) in description
        .iter_mut()
        .zip("heatlog Optimise".encode_utf16())
    {
        *slot = c;
    }
    let mut info = RESTOREPOINTINFOW {
        dwEventType: BEGIN_SYSTEM_CHANGE,
        dwRestorePtType: MODIFY_SETTINGS,
        llSequenceNumber: 0,
        szDescription: description,
    };
    let mut status = STATEMGRSTATUS::default();
    // SAFETY: both structures are fully initialised and outlive the call.
    if !unsafe { SRSetRestorePointW(&info, &mut status) }.as_bool() {
        bail!(
            "Windows did not make a restore point (error {}). System Protection may be off.",
            { status.nStatus }.0
        );
    }
    info.dwEventType = END_SYSTEM_CHANGE;
    info.llSequenceNumber = status.llSequenceNumber;
    // SAFETY: as above.
    let _ = unsafe { SRSetRestorePointW(&info, &mut status) };
    Ok(newest_restore_point() > before)
}

/// The newest restore point's number, from WMI (administrator only).
fn newest_restore_point() -> u32 {
    #[derive(serde::Deserialize)]
    #[serde(rename = "SystemRestore", rename_all = "PascalCase")]
    struct Point {
        sequence_number: u32,
    }
    // A thread of its own: COM may already be set up differently here.
    std::thread::spawn(|| {
        let com = wmi::COMLibrary::new().ok()?;
        let wmi = wmi::WMIConnection::with_namespace_path("ROOT\\DEFAULT", com).ok()?;
        let points: Vec<Point> = wmi.query().ok()?;
        points.iter().map(|p| p.sequence_number).max()
    })
    .join()
    .ok()
    .flatten()
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Changes this PC's real settings and puts them back: run by hand,
    /// with APPDATA pointing at a scratch folder, as administrator to
    /// include the admin cards.
    #[test]
    #[ignore]
    fn every_card_turns_on_and_puts_back_what_was_there() {
        let elevated = crate::elevate::is_elevated();
        let mut failed = Vec::new();
        // What Settings' Visual effects page reads must come back too.
        let effects = || {
            [
                (r"HKCU\Control Panel\Desktop", "UserPreferencesMask"),
                (r"HKCU\Control Panel\Desktop\WindowMetrics", "MinAnimate"),
            ]
            .map(|(k, v)| tweaks::read(k, v))
        };
        let effects_before = effects();
        println!("visual effects at the start: {effects_before:?}");
        println!(
            "HAGS from the driver: {:?}, card on: {}",
            crate::sensors::wddm::hardware_scheduling(),
            find("hags").unwrap().is_on()
        );
        for t in &ALL {
            if let Some(why) = t.blocked(elevated) {
                println!("{:24} skipped: {why}", t.id);
                continue;
            }
            let (key, name) = t.slot().unwrap();
            let before = tweaks::current(key, name);
            let was_on = t.is_on();
            // Flip it away from how it is (off, for one Windows already
            // had on), then back, which must restore the exact value.
            let away = t.set(!was_on).map(|_| t.is_on());
            if t.id == "animations" {
                println!("{:24} while on: {:?}", "", effects());
            }
            let back = t.set(was_on).map(|_| t.is_on());
            let after = tweaks::current(key, name);
            let ok = matches!(away, Ok(o) if o != was_on)
                && matches!(back, Ok(o) if o == was_on)
                && after == before;
            println!(
                "{:24} {} was_on={was_on} away={away:?} back={back:?} {before:?} -> {after:?}",
                t.id,
                if ok { "ok  " } else { "FAIL" }
            );
            if !ok {
                failed.push(t.id);
            }
        }
        println!("visual effects at the end: {:?}", effects());
        assert_eq!(effects(), effects_before, "visual effects changed");
        assert!(tweaks::changes().is_empty(), "the log still has changes");
        assert!(failed.is_empty(), "{failed:?}");
    }

    #[test]
    fn every_card_is_one_change_with_its_words_filled_in() {
        let mut ids: Vec<&str> = ALL.iter().map(|t| t.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), ALL.len());
        for t in ALL.iter().chain([&DO_NOT_DISTURB]) {
            assert!(!t.name.is_empty() && !t.line.is_empty() && !t.what.is_empty());
            assert!(!t.not_if.is_empty() && !t.impact.is_empty(), "{}", t.id);
        }
        // HKLM and other users' settings need administrator rights.
        for t in &ALL {
            if let Kind::Reg { key, .. } = t.kind {
                assert_eq!(t.admin, !key.starts_with("HKCU"), "{}", t.id);
            }
        }
    }
}
