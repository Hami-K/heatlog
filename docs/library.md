# Library

[Back to the README](../README.md)

The Library lists the games installed on this PC and gives each one a page
with its recordings, its pattern ("In 3 of your last 5 sessions...") and a
few Windows settings for it.

## Where the list comes from

heatlog reads the records the launchers keep on this PC. It only reads: it
never starts a launcher, asks one anything over the internet, or writes to
its files.

| Launcher | What heatlog reads |
|---|---|
| Steam | `libraryfolders.vdf` and each `appmanifest_*.acf` |
| Epic Games | the `.item` manifests in `ProgramData\Epic\EpicGamesLauncher\Data\Manifests` |
| GOG | `HKLM\SOFTWARE\WOW6432Node\GOG.com\Games` |
| Xbox | `MicrosoftGame.config` in each `XboxGames` folder |
| Ubisoft Connect, EA app, Battle.net | the games' entries in Windows' "Installed apps" |

Each game's picture is the first of these that exists: the icon of the
program it runs as, the square logo its Xbox `MicrosoftGame.config` names,
the icon Steam keeps in `appcache\librarycache`, or the icon of the largest
program in its folder. A game with none of them shows its initials.

Anything else, such as the Rockstar Games Launcher, can be added by hand
with **Add a game**: a name and the program's file name, which Task Manager
shows (Details tab, Name column) while the game runs.

The page has two parts. **Your games** are cards with each game's
recordings, when you last played it, its peak GPU temperature, the last
verdict and an **Auto-record** switch; **Remove** takes a game out of Your
games and leaves it in the Library. Every other game is under **Also on
this PC**, with **Add to Your games**. Filters (All, Your games, Needs one
play, Hidden) and a search box sit above both. **Hide** takes an entry
that isn't a game off the list; **Hidden games**, at the bottom, shows each
hidden one with an **Unhide** button. Click a game's card anywhere to open
its page.

## Which program is the game

A launcher often names a launcher or an anti-cheat bootstrapper rather than
the game: Siege's `RainbowSix_BE.exe` starts BattlEye, which starts
`RainbowSix.exe`; Fortnite's manifest names `FortniteBootstrapper.exe`. heatlog
has a short list of such games, and otherwise takes the launcher's answer
or the program Windows shows as the game's icon. When it still doesn't
know, the game says "Play it once to finish setup": record it once, and heatlog
finds the program it saw in front among the files in the game's folder. It
compares names and files on disk only; it never opens the running game.

Your games is the same list as in Settings > Your games:
auto-record starts when one of them opens, and recordings are named after
it.

## Tweaks

A game's page has Windows settings for that game alone. They are the same
settings Windows' own screens offer, saved per program, and Windows applies
them every time the game starts: heatlog runs nothing at launch, and never
changes a game's own files or in-game settings.

- **Run on the high-performance GPU.** Windows' graphics preference, as in
  Settings > System > Display > Graphics (`HKCU\Software\Microsoft\DirectX\
  UserGpuPreferences`, `GpuPreference=2;`). Shown only on PCs with two GPUs.
  It matters most on a laptop where the game was running on the integrated
  one.
- **Fullscreen optimisations off.** The switch on a program's Properties >
  Compatibility tab (`HKCU\Software\Microsoft\Windows NT\CurrentVersion\
  AppCompatFlags\Layers`, `DISABLEDXMAXIMIZEDWINDOWEDMODE`). Some games run
  smoother without it, others don't: record before and after and compare.

Both are per-user settings, so they need no administrator rights. Before
the first change heatlog keeps the previous value, or notes that there was
none, in `%APPDATA%\heatlog\tweaks.json`; turning a tweak off puts back
exactly that. Other compatibility flags on the same program, such as "Run
as administrator", are left as they were.

heatlog isn't code-signed. Antivirus can be wary of an unsigned program
that changes Windows settings, even per-user ones like these; that is why
each change is one documented value and why each can be undone.
