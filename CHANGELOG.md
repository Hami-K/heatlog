# Changelog

## 0.6.1-beta.1 (unreleased)

### Fixed
- A temperature source that is still starting is no longer reported as
  missing. Right after Windows starts, PawnIO's driver, LibreHardwareMonitor's
  web server or HWiNFO's shared memory can take a while. heatlog now says
  "Starting… waiting for" that source on the start-up screen, the Overview
  and in Settings, looks again every 3 seconds, and switches to it with no
  restart. The real problem is only shown if it has not answered after 45
  seconds.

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
