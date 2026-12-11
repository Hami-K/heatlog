# Configuration and storage

[Back to the README](../README.md)

Settings live in `%APPDATA%\heatlog\config.toml`, created on first run, and
can be edited from the app's Settings page, which is split into tabs
(General, Your games, Recording, Sensors, Updates, Privacy & storage).
Changes there apply once you press **Save** in the bar along the bottom of
the page; a red dot marks each changed setting, and each tab holding one,
until then, and leaving the page or closing heatlog first asks whether to
save or discard them:

- `interval_secs` - seconds between samples (default 1)
- `sessions_dir` - where sessions are stored; defaults to
  `%APPDATA%\heatlog\sessions`
- `games` - **Your games**: process names for auto-record, which also name
  every recording and tell heatlog when you have alt-tabbed out of the game
  (in Settings, **Choose a game from your library** offers the games the
  [Library](library.md) found, and **Choose a running program** the
  programs with a window open right now; or find the exact name in Task Manager's Details
  tab while the game is running)
- `lhm_url` - LibreHardwareMonitor web server endpoint
- `temp_source` - where the CPU temperature comes from: `auto`, or one of
  `pawnio`, `librehardwaremonitor`, `hwinfo` to use only that one
- `pawnio_safety_check` - check Windows, published advisories and heatlog's
  blocked-version list before reading hardware through the PawnIO driver
  (default true; off means heatlog never uses PawnIO)
- `pawnio_if_heatlog_unmaintained` - keep using PawnIO even when heatlog
  itself has had no release for over a year (default false)
- `check_updates`, `include_prereleases` - update checking (see below)
- `delete_after_days` - delete recordings older than this on start-up; 0
  keeps them forever
- `record_processes` - record which programs were busy, so reports can
  suggest what caused a slowdown (see below)
- `theme` - the app's colours: `system` follows Windows (default), or
  `light` / `dark`
- `record_fps` - read frames per second through PresentMon when heatlog
  runs as administrator (default true)
- `heat_alerts` - a notification while recording when the CPU or GPU stays
  at its heat limit (default true)
- `on_close` - what closing the app's window does: `"ask"` (default),
  `"tray"` to keep it running in the notification area (minimising goes
  there too), or `"exit"`. A config from before 0.5.4 with `tray = true`
  reads as `"tray"`
- `always_admin` - heatlog asks Windows for administrator rights each time
  it starts (default false)

Sessions are JSON Lines files (`.jsonl`), one metadata line followed by one
JSON object per sample, so a crash or kill loses at most the last sample.

## Recordings and disk space

The Settings page shows how many recordings there are and how much disk space
they use. Recordings can be deleted one at a time or all at once, both behind
a confirmation, and optionally pruned automatically after a number of days.
Deleted recordings (and any HTML report exported beside them) go to the
Recycle Bin; if Windows refuses, heatlog deletes them outright instead.

Recordings stopped within about ten seconds, or with fewer than two
samples, are discarded rather than saved: there is nothing in them to chart
or judge, and the app says so.

A one-hour session is roughly 2 MB.
