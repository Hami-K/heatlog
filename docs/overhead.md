# Overhead

[Back to the README](../README.md)

heatlog's cost as of v0.5.2, measured back to back against the v0.5.1 code
on the same laptop (i7-13700HX, 24 threads, plugged in), with no CPU
temperature source running, one minute per row:

| | v0.5.1 | v0.5.2 |
|---|---|---|
| start to the first reading on screen (median of 5) | 8.4 s | 3.1 s |
| app idle, focused | 0.62% of one core | 0.62% |
| app idle, in the background | 1.90% | 0.62% |
| app idle, minimised | 1.48% | 0.57% |
| app recording, in the background | 0.49% | 0.55% |
| app hidden in the notification area | - | 0.26%, 112 MB |
| private memory | 138 MB | 142-146 MB |
| heatlog-gui.exe | 9.82 MB | 9.91 MB |

Start-up was slow because of LibreHardwareMonitor not running. On Windows a
connection to a closed local port is retried for about two seconds before
it fails, and heatlog asked three times before its first reading. The same
wait, twice over, came back every 15 seconds while heatlog looked for a
better temperature source, and froze the window for 4-5 seconds each time.
A local address now gives up after 250 ms; a local server that is running
answers in well under a millisecond.

The start-up screen costs nothing measurable: 3.11 s to the first reading
with it, 3.07 s without. It is on screen while the sensors start, which
takes that long either way.

From v0.5.4 the start-up screen also stays up for at least 3.5 seconds, so
its steps can be read, and waits up to 10 seconds for a first CPU
temperature when a source could provide one. The figures here are from
v0.5.2 and were not measured again.

Small differences in the rows above, such as 0.49% against 0.55% while
recording, are inside the variation between repeated runs.
