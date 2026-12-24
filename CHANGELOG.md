# Changelog

## 0.6.1-beta.1 (2026-12-25)

### Added
- A Frame time chart on the session page and in Compare: the slowest frame
  in each second, so stutters show as spikes. Hover the Stutters card for the
  rule in plain words. Recordings without frame times say "not recorded".
- Frame-drop detective: click a dip on the FPS chart or a spike on the Frame
  time chart to see that second. One plain line says what was measured: how
  far FPS fell, any stutters, whether a slowdown was under way, and which
  readings or programs changed a lot in the half minute before. If nothing
  did, it says so. The numbers follow, beside the half minute before.
- Share card: a picture of one recording, styled like the Overview, with
  the game, date and length, average FPS, 1% low and stutters, peak and
  average CPU and GPU temperatures, how long the PC slowed itself down,
  peak GPU power and memory use, the verdict, and the CPU, GPU and
  memory size. Save it as a PNG or copy it. It follows the light or dark
  theme and never shows your user name, PC name or folders.
- More games in the Library have a picture. When the game's program is not
  known yet, heatlog uses its Xbox logo, the icon Steam keeps for it, or
  the icon of the largest program in its folder, in that order.

### Changed
- A stutter is now a frame at least 2.5 times as long as the usual frame time
  of the ~30 seconds around it, and at least 8 ms longer. It used to be
  compared with the whole session. Stutter counts on older recordings may
  change because the rule changed.

### Fixed
- Export report's confirmation and a game's folder in the Library no longer
  show your Windows user folder: they read %APPDATA%\… or %USERPROFILE%\…
  instead.
- A temperature source that is still starting is no longer reported as
  missing. Right after Windows starts, PawnIO's driver, LibreHardwareMonitor's
  web server or HWiNFO's shared memory can take a while. heatlog now says
  "Starting… waiting for" that source on the start-up screen, the Overview
  and in Settings, looks again every 3 seconds, and switches to it with no
  restart. The real problem is only shown if it has not answered after 45
  seconds.
- Narrow windows no longer clip or overlap anything. The Recordings table
  always fits its card and the delete button stays visible: when space runs
  out it hides the Activity column first, then CPU peak and GPU peak.
  Settings moves its side menu above the page below 760 points wide and
  stacks each control under its text. The Library search, game page buttons,
  Compare verdicts, Your games pickers and the sidebar make room the same
  way. The smallest window is still 880 × 600.
- Settings > Sensors cards stay in their column when heatlog runs as
  administrator.

### Removed
- The command line tool (`heatlog-cli.exe`) and its terminal dashboard.
  Everything it did is in the app. The installer no longer installs it and
  removes a copy left by an older version. Uninstalling now asks the app
  itself to put back the Windows settings heatlog changed.
- Releases still include a small `heatlog-cli.exe`. It is not the command
  line tool: v0.6.0 only offers an update whose release has that file, and
  v0.6.0's uninstaller runs it to put settings back. An in-app update from
  v0.6.0 leaves it in place for that reason.

## Older versions

Release notes for v0.6.0 and earlier are on
[GitHub Releases](https://github.com/Hami-K/heatlog/releases).
