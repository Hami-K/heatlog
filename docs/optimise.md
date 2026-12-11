# Optimise

[Back to the README](../README.md)

The Optimise page lists Windows settings that can help games. Each card is
one setting, and every card is off until you turn it on. heatlog changes a
setting once, when you turn its card on. Nothing runs when a game starts,
and nothing runs in the background: Windows applies the setting itself.

## A card

- **Badge**: **Recommended** helps almost everyone. **Optional** depends on
  taste. **Situational** depends on your hardware.
- **Impact**, said honestly: Small, Noticeable, Big or Varies. Some cards
  don't change FPS at all; their impact names what they do change, such as
  "Stops interruptions" or "Desktop only".
- **Needs admin**: heatlog must run as administrator to change it. The card
  has a button that restarts heatlog that way.
- **Needs restart**: Windows applies it after a restart.
- **What exactly it does**: the same switch in Windows Settings, the exact
  value with its current and new state, and when not to use it.

**Already set** in place of a switch means Windows already has that setting.
There is nothing for heatlog to change, so nothing for it to undo either.

## The cards

| Card | Badge | Impact | What changes |
|---|---|---|---|
| Power mode: Best performance | Recommended | Noticeable | Windows' power mode while plugged in |
| Game Mode on | Recommended | Small, varies | `HKCU\Software\Microsoft\GameBar` `AutoGameModeEnabled` = 1 |
| Game Bar background recording off | Recommended | Small to noticeable | `HKCU\...\GameDVR` `HistoricalCaptureEnabled` = 0 |
| Sticky / Filter / Toggle Keys shortcut off | Recommended | Stops interruptions | the shortcut only; three separate cards |
| Optimisations for windowed games | Optional | Varies | `SwapEffectUpgradeEnable=1` in `DirectXUserGlobalSettings` |
| Hardware-accelerated GPU scheduling | Situational | Varies | `HKLM\...\GraphicsDrivers` `HwSchMode` = 2 (admin, restart) |
| Mouse acceleration off | Optional | Aim consistency, not FPS | Enhance pointer precision |
| Shortest key repeat delay | Optional | Small, held keys only | the repeat delay; the rate stays |
| Don't share updates with other PCs | Optional | Bandwidth only | Delivery Optimization `DownloadMode` = 0 (admin) |
| Animation effects off | Optional | Desktop only | Windows' animation effects |
| Transparency effects off | Optional | Desktop only | `EnableTransparency` = 0 |

**Do not disturb while gaming** has no switch: Windows doesn't document
where it keeps that setting, so the card opens Settings > Notifications.

Delivery Optimization uses the value the Settings app writes, not the
Group Policy key. A policy would make Settings say "managed by your
organization".

## Presets, Check my PC, and undo

- **Default** changes nothing. If heatlog changed anything, Default puts it
  back.
- **Recommended** turns on the Recommended cards.
- **Custom** is anything else.
- **Check my PC** shows only the cards that would change something on this
  PC right now.

Turning a card off puts back exactly what was there before. "Wasn't set"
counts too: the value is deleted again. **Changes heatlog made** lists every
change with its date, including the per-game ones from the
[Library](library.md). **Undo all** puts them all back. From a terminal,
`heatlog-cli undo --all` does the same. Uninstalling heatlog offers to do it
too.

With heatlog running as administrator, you can ask for a **restore point**
before the first change. System Protection is often off, and Windows makes
at most one restore point a day. heatlog checks afterwards and tells you
whether one was really made.

## What you can do, and Did it help?

A recording's **Across the whole session** causes link to the card that
addresses them, where there is one. For example, a power limit or an
efficiency power mode links to the power mode card. Most causes have no
card: no Windows setting cools a graphics card.

The first recording of a game after heatlog changed a setting asks
**Did it help?**, with a button that compares it with the recording just
before the change.

## Left out on purpose

These are left out: RAM cleaners, and turning off Defender, Memory
Integrity, Secure Boot or Windows Update (anti-cheat needs them). Also core
parking, timer resolution, network "throttling" hacks, the Ultimate
Performance plan, disabling services, `bcdedit` and HPET changes, the
MMCSS "Games" keys and MSI mode. Each one is placebo, risky, or able to get
an account flagged.

## Antivirus

heatlog isn't code-signed. An unsigned program that changes system
settings is exactly what some antivirus heuristics look for, so an
antivirus may flag heatlog when you use this page. heatlog changes only
what a card says, only when you turn that card on, and logs the old value
first.
