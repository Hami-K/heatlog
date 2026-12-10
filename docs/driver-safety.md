# Is that driver still safe?
<!-- summary: How heatlog checks the PawnIO driver before it trusts it. -->

[Back to the README](../README.md)

A kernel driver that is safe today can become a liability tomorrow: a hole
is found, Microsoft adds it to the vulnerable-driver blocklist, or the
version on your PC is simply left behind. heatlog therefore checks before it
reads anything through PawnIO, and the checks lean on sources other people
keep up to date - they have to keep working even if heatlog itself stops
being maintained:

- **Windows.** A blocklisted driver does not load, and heatlog notices that
  it cannot open the device and says so in plain words.
- **Published advisories.** heatlog searches the NVD's CVE database for
  advisories naming PawnIO. Any match disables the driver until the advisory
  is ruled out in the list below. (GitHub's advisory database cannot help
  here: it is indexed by software-package ecosystem, and a Windows driver
  belongs to none of them.)
- **PawnIO's own releases.** A newer version gets a one-click
  **Update PawnIO** button.
- **A dead man's switch.** If heatlog's own newest release is more than a
  year old, heatlog assumes nobody is looking after it, stops using PawnIO
  and says why - LibreHardwareMonitor is maintained and keeps PawnIO up to
  date. A setting takes that decision back.
- **[`driver-safety.json`](../driver-safety.json)** in this repository, read
  from a URL that will never change. It lists blocked versions with a reason
  each, the oldest version heatlog will talk to, and advisories already
  ruled out. Blocking a version needs an edit to that file, not a release.
  Its `format` number guards it: a heatlog that does not recognise the
  format stops using PawnIO rather than guessing.

Every answer fails safe. Anything blocked, unknown, unreadable or never yet
checked means heatlog falls back to LibreHardwareMonitor or HWiNFO, with the
reason on the CPU page and the setup page, and only the PawnIO source is
ever switched off - heatlog itself keeps running and recording. An offline
PC keeps using the last answer for a day. This is not the update check:
turning update checks off leaves the safety check on, and turning the safety
check off means heatlog never uses PawnIO at all.
