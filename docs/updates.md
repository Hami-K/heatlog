# Updates

[Back to the README](../README.md)

On start-up the app asks GitHub whether a newer release exists. If several
have come out since, it offers the newest one, not the next one in line. A
release is only offered once all of its files have been built and attached,
which takes a few minutes after it first appears on GitHub.
The version line at the bottom of the sidebar says how that went: up to
date, an update available, or that the check could not reach GitHub.
GitHub allows 60 of these requests an hour from one internet connection,
so starting heatlog many times in an hour can use them up; the check works
again once the hour has passed.

The update happens inside heatlog: a dialog downloads that release's
program files, checks each one against the SHA-256 published in the same
release, and replaces heatlog's own files in place. There is no installer,
no setup wizard and no admin prompt, because everything lives under your
own `%LOCALAPPDATA%`. A download that does not match its checksum, or that
is not listed at all, is refused with an explanation rather than installed,
and downloads only ever come from this project's own release URLs over
HTTPS. If any step fails the previous files are put back, so heatlog always
still launches. Windows cannot overwrite a running program, so the old one
is renamed aside and deleted the next time heatlog starts.

Updates never run while a recording is running, and the new files land at
exactly the same paths under the same names, so taskbar and Start menu pins
keep working. The release's `heatlog-setup.exe` is only for a first
install.

v0.6.0 renamed heatlog's files: the app is now `heatlog.exe` and the
command line `heatlog-cli.exe`. **To go from v0.5.4 or older to v0.6.0,
download v0.6.0's `heatlog-setup.exe` and run it** rather than using the
update prompt. v0.5.4's in-app update runs the same installer silently,
but on a test PC it left the old `heatlog-gui.exe` behind next to the
new one. The installer run by hand removes `heatlog-gui.exe`, points
taskbar pins and shortcuts at `heatlog.exe`, and keeps your recordings
and settings; "Start with Windows" follows on heatlog's first start. A standalone copy of the app (not installed with
`heatlog-setup.exe`) cannot update itself to v0.6.0, because v0.6.0 comes
only with the installer; the update dialog says so. From v0.6.0 on,
updates swap files by name again.

v0.6.1 removed the command line tool. Releases still carry a small
`heatlog-cli.exe`, because v0.6.0 only offers an update whose release has
one, and v0.6.0's uninstaller runs it to put back Windows settings heatlog
changed. It does nothing else. The installer from v0.6.1 on removes an
older `heatlog-cli.exe` and no longer installs one. An in-app update leaves
it in place, so the uninstaller you already have keeps working.

Besides these requests, heatlog contacts GitHub only to download PresentMon
for FPS and to check PawnIO's driver (see
[Driver safety](driver-safety.md)). Nothing else goes to the
internet, and the requests send nothing but the request itself. Turn the
update check off with the "Check GitHub for updates on start-up" checkbox in Settings, or `check_updates = false`
in the config file. Pre-releases are ignored unless you opt in.

After an update installs, the next start shows once what changed since the
version you were on, combining the notes of every release you skipped.
