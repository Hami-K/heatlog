# Possible causes, and your privacy

[Back to the README](../README.md)

When a recording contains slow moments, the report suggests what might
explain them: heat, a power limit, the cooling system already at its limit,
a background program that was busy at the time, memory running out, or the
machine simply not being allowed to go fast. These are read off the
recording, so they are labelled as possibilities rather than findings.

**Battery and power mode.** heatlog records, with every sample, whether the
machine is on mains or battery and which Windows power mode is in force, so
a report can tell "it was hot" from "it was unplugged". A laptop on battery
gives its processor and graphics far less power, and a mode like *Best power
efficiency* holds the processor back on purpose - neither shows up in a
temperature. Reports name both, say when the charger came out part-way
through a session, and never blame *Balanced*, which is a normal setting.

**Background jobs, by name.** Windows Update, Microsoft Defender scans,
Search indexing, Store downloads and sync clients like OneDrive, Dropbox,
Google Drive and iCloud are recognised by their program names, so a report
says "Windows Update was installing updates" rather than "TiWorker.exe was
busy", and says what to do about it. Because a sync client stutters a game
through the disk as much as the processor, a job heatlog can name is
mentioned at a lower threshold than an unknown one.

To name a background program, heatlog records the busiest few processes
every few seconds. That means program names are written into the recording
files **on this PC**, and nothing is ever sent anywhere. If you would rather
record hardware readings only, untick **Record which programs were busy**
in Settings, or set `record_processes = false` in the config file. Reports
then skip the background-program suggestion and keep the rest.

Each sample also notes which program was in front, but only when it is one
of **Your games** or fills the whole screen; anything else in front is
recorded as nothing in particular. That is how a report leaves out the time
you were alt-tabbed out of the game, and it is recorded even with
**Record which programs were busy** off.

heatlog only ever reads the process list, and which window is in front,
both of which Windows shows to any program. It never looks inside another
process.
